use super::{Task, TaskCommand, TaskState};
use serde_json::{Value, json};

impl Task {
    /// Display only the placement fields shared by live and completed attempts.
    pub fn workflow_placement(&self) -> Option<Value> {
        if !matches!(&self.command, TaskCommand::Custom { ipc_method, .. } if ipc_method == "workflow.place")
        {
            return None;
        }
        let terminal = self.state.is_terminal();
        let raw = self.typed_result.as_ref().map(|result| &result.raw);
        let reply = raw
            .and_then(|v| v.execution.as_ref())
            .filter(|v| v.is_object())
            .or_else(|| {
                raw.and_then(|v| v.accepted.as_ref())
                    .and_then(|a| a.response.as_ref())
            })
            .or_else(|| self.accepted.as_ref()?.response.as_ref())?;
        let state = if terminal {
            self.state.name()
        } else {
            reply["state"].as_str()?
        };
        let error = match &self.state {
            TaskState::Failed { error } => reply["error"].as_str().or(Some(error.as_str())),
            _ if terminal => None,
            _ => reply["error"].as_str(),
        };
        Some(json!({
            "node":reply["node"], "state":state, "run":reply["run"], "sha":reply["sha"],
            "error":error, "awaiting_input": (!terminal).then(|| &reply["awaiting_input"])
        }))
    }
}
