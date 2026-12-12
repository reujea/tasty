//! Keep RPC and Git work off the runner tick. The persisted handle is the replay ticket.
use super::{HostExecutor, dispatch_attempt};
use serde_json::{Value, json};
use std::thread::{self, JoinHandle};
use tasty_agent::{
    Task, TaskId, TaskResult, TaskStore,
    runner::{DispatchHandle, PollOutcome},
    task::workflow::run,
};
use tasty_memory::HOST_OWNER;
use tasty_workflow::native;

type Answer = Result<Value, String>;
pub(super) struct Flight {
    ticket: Value,
    last: Option<Value>,
    poll: Option<JoinHandle<Answer>>,
}

impl Flight {
    fn tick(&mut self) -> Result<Option<Value>, String> {
        match self.poll.take() {
            Some(handle) if handle.is_finished() => handle
                .join()
                .map_err(|_| "workflow poll interrupted".to_owned())?
                .map(Some),
            Some(handle) => {
                self.poll = Some(handle);
                Ok(None)
            }
            None => {
                let ticket = self.ticket.clone();
                self.poll = Some(
                    thread::Builder::new()
                        .name("workflow-placement".into())
                        .spawn(move || {
                            native::advance(&ticket, false).map_err(|e| format!("{e:#}"))
                        })
                        .map_err(|e| e.to_string())?,
                );
                Ok(None)
            }
        }
    }
    pub(super) fn cancel(self) {
        let result = thread::Builder::new()
            .name("workflow-cancel".into())
            .spawn(move || {
                if let Some(handle) = self.poll
                    && handle.join().is_err()
                {
                    tracing::warn!("workflow poll panicked during cancellation");
                }
                loop {
                    match native::advance(&self.ticket, true) {
                        Ok(v) if matches!(v["state"].as_str(), Some("running" | "unknown")) => {
                            thread::sleep(std::time::Duration::from_secs(2))
                        }
                        Ok(_) => break,
                        Err(e) => {
                            tracing::warn!("workflow cancellation: {e}");
                            break;
                        }
                    }
                }
            });
        if let Err(e) = result {
            tracing::warn!("could not start cancellation: {e}");
        }
    }
}

impl HostExecutor {
    pub(super) fn placement(
        &mut self,
        task: &Task,
        mut params: Value,
    ) -> Result<DispatchHandle, String> {
        let workflow = run::run_of(task)
            .ok_or("placement requires workflow-submit")?
            .to_owned();
        let attempt = dispatch_attempt(task).ok_or("placement requires a typed attempt")?;
        let ws = task.workspace_id;
        if let Some(src) = params.as_object_mut().and_then(|o| o.remove("source")) {
            let id = src
                .as_str()
                .ok_or("source must name an upstream task")?
                .to_owned();
            if !task.depends_on.contains(&id) {
                return Err("source must be a dependency".into());
            }
            let seq = self.ctx.agent_seq.clone();
            let source = self
                .ctx
                .with_memory(move |mem| TaskStore::new(mem, HOST_OWNER, seq.as_ref()).get(ws, &id))
                .map_err(|e| e.to_string())?
                .ok_or("missing source")?;
            if !run::same_membership(task, &source) {
                return Err("source must be in this job".into());
            }
            params["input"] = source
                .typed_result
                .and_then(|r| r.raw.execution)
                .ok_or("missing source output")?;
        }
        let ticket = json!({"attempt":[ws,workflow,attempt],"placement":params});
        Ok(DispatchHandle::PolledDispatch {
            workspace_id: ws,
            poll_method: native::POLL.into(),
            poll_params: ticket,
            state_field: "state".into(),
            terminal_states: vec!["succeeded".into()],
            failure_states: vec!["failed".into(), "cancelled".into()],
            interval_ms: 250,
            deadline_ms: None,
        })
    }

    pub(super) fn poll_placement(&mut self, id: &TaskId, ticket: &Value) -> PollOutcome {
        let flight = self.placements.entry(id.clone()).or_insert_with(|| Flight {
            ticket: ticket.clone(),
            last: None,
            poll: None,
        });
        let answer = match flight.tick() {
            Ok(Some(v)) => v,
            Ok(None) => return PollOutcome::Active,
            Err(e) => {
                self.placements.remove(id);
                return PollOutcome::Failed(e);
            }
        };
        if flight.last.as_ref() != Some(&answer) {
            let ws = ticket["attempt"][0].as_u64().unwrap_or_default() as u32;
            let seq = self.ctx.agent_seq.clone();
            let task_id = id.clone();
            let accepted = tasty_agent::task::contract::AcceptedResponse::capture(&answer);
            match self.ctx.with_memory(move |mem| {
                TaskStore::new(mem, HOST_OWNER, seq.as_ref()).set_accepted(
                    ws,
                    &task_id,
                    accepted.clone(),
                )
            }) {
                Ok(_) => flight.last = Some(answer.clone()),
                Err(e) => tracing::warn!("placement status: {e}"),
            }
        }
        let state = answer["state"].as_str();
        if !matches!(
            state,
            Some("succeeded" | "failed" | "cancelled" | "skipped")
        ) {
            return PollOutcome::Active;
        }
        self.placements.remove(id);
        if state == Some("succeeded") {
            PollOutcome::Done(TaskResult {
                exit_code: None,
                output: Some(answer),
                error: None,
            })
        } else {
            PollOutcome::Failed(format!("remote task: {answer}"))
        }
    }
}
