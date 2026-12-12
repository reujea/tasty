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
    fn dependency_output(&self, task: &Task, id: &str) -> Result<Value, String> {
        let id = id.to_owned();
        if !task.depends_on.contains(&id) {
            return Err("source must be a dependency".into());
        }
        let ws = task.workspace_id;
        let seq = self.ctx.agent_seq.clone();
        let source = self
            .ctx
            .with_memory(move |mem| TaskStore::new(mem, HOST_OWNER, seq.as_ref()).get(ws, &id))
            .map_err(|e| e.to_string())?
            .ok_or("missing source")?;
        if !run::same_membership(task, &source) {
            return Err("source must be in this job".into());
        }
        source
            .typed_result
            .and_then(|r| r.raw.execution)
            .ok_or_else(|| "missing source output".into())
    }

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
        for (param, dest) in [("source", "input"), ("feedback", "feedback")] {
            if let Some(id) = params.as_object_mut().and_then(|o| o.remove(param)) {
                let result =
                    self.dependency_output(task, id.as_str().ok_or("invalid upstream id")?)?;
                if dest == "input" {
                    params["input"] = result;
                } else {
                    if !params["input"].is_object() {
                        return Err("feedback requires source".into());
                    }
                    params["input"]["feedback"] = result;
                }
            }
        }
        let ticket = if matches!(&task.command,tasty_agent::TaskCommand::Custom{ipc_method,..} if ipc_method==tasty_workflow::lane::MERGE)
        {
            let results = self.merge_inputs(ws, workflow.clone(), &params)?;
            json!({"attempt":[ws,workflow,attempt],"integration":params,"results":results})
        } else {
            json!({"attempt":[ws,workflow,attempt],"placement":params})
        };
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
            let node = answer["node"].as_str().unwrap_or("unassigned");
            let reason = answer["error"].as_str().or(state).unwrap_or("failed");
            PollOutcome::Failed(format!("remote task on {node}: {reason}"))
        }
    }
}

impl HostExecutor {
    pub(super) fn review(&self, task: &Task, params: &Value) -> Result<DispatchHandle, String> {
        let ws = task.workspace_id;
        let run = run::run_of(task)
            .ok_or("review requires workflow-submit")?
            .to_owned();
        let job = run::job_of(task).ok_or("missing job")?.to_owned();
        let ids = task.depends_on.clone();
        let seq = self.ctx.agent_seq.clone();
        let outputs: Result<Vec<Value>, String> = self.ctx.with_memory(move |mem| {
            let store = TaskStore::new(mem, HOST_OWNER, seq.as_ref());
            ids.iter()
                .map(|id| {
                    let t = store
                        .get(ws, id)
                        .map_err(|e| e.to_string())?
                        .ok_or("review source missing")?;
                    if run::run_of(&t) != Some(&run) || run::job_of(&t) != Some(&job) {
                        return Err("wrong review origin".into());
                    }
                    t.typed_result
                        .and_then(|r| r.raw.execution)
                        .ok_or_else(|| "missing review output".to_string())
                })
                .collect()
        });
        let result =
            tasty_workflow::lane::decide(&outputs?, params["last"].as_bool().unwrap_or(true))
                .map_err(|e| e.to_string())?;
        Ok(DispatchHandle::CustomImmediate(TaskResult {
            exit_code: None,
            output: Some(result),
            error: None,
        }))
    }

    fn merge_inputs(&self, ws: u32, workflow: String, params: &Value) -> Result<Value, String> {
        let ids: Vec<String> =
            serde_json::from_value(params["issues"].clone()).map_err(|e| e.to_string())?;
        let seq = self.ctx.agent_seq.clone();
        self.ctx.with_memory(move |mem| {
            let store = TaskStore::new(mem, HOST_OWNER, seq.as_ref());
            let mut results = json!({});
            for id in &ids {
                let result = store
                    .workflow_job_result(ws, &workflow, id)
                    .ok_or_else(|| format!("missing issue job {id}"))?;
                results[id] = result;
            }
            Ok(results)
        })
    }
}

impl HostExecutor {
    /// Reconcile pending close/open notifications immediately before a resumed turn.
    pub(super) fn verify_generation(
        &self,
        ws: u32,
        id: &TaskId,
        surface: u32,
    ) -> Result<(), String> {
        let seq = self.ctx.agent_seq.clone();
        let runtime = self.ctx.budget.clone();
        let id = id.clone();
        self.ctx.with_memory(move |mem|{
            let task=TaskStore::new(mem,HOST_OWNER,seq.as_ref()).get(ws,&id)
                .map_err(|e|e.to_string())?.ok_or("missing agent task")?;
            let Some(expected)=task.metadata.get("workflow_generation") else{return Ok(())};
            let mut ledger=tasty_agent::budget::LedgerStore::new(mem,HOST_OWNER).load().map_err(|e|e.to_string())?;
            runtime.apply_sessions(&mut ledger,&runtime.snapshot(super::now_ms()).context());
            if ledger.entries.iter().any(|e|matches!(&e.origin,tasty_agent::budget::EntryOrigin::Direct{surface_id,generation,..}
                if *surface_id==surface && expected.as_str()==Some(generation.as_str()))) {
                Ok(())
            }else{Err("workflow session closed or replaced".into())}
        })
    }
}
