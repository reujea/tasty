//! Device-bound RPC. Only the worker's local configuration selects programs and paths.
use super::*;
use tasty_remote::transport::AttachEndpoint;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    device: String,
    profile: Option<String>,
    record: Option<PathBuf>,
}

impl Link {
    pub(super) fn call(&self, message: &Message) -> Result<Reply> {
        let mut endpoint = match (&self.profile, &self.record) {
            (Some(name), None) => AttachEndpoint::profile(name.clone()),
            (None, Some(path)) => {
                let record = tasty_ipc::connection_record::read_record(path)?;
                AttachEndpoint::with_token(record.port, record.token)
            }
            _ => bail!("select exactly one profile or local connection record"),
        };
        let timeout = Duration::from_secs(30);
        let client = endpoint.request_client(timeout)?;
        ensure!(
            client.peer().device_id().to_string() == self.device,
            "workflow peer changed"
        );
        let response = client.call("workflow.node", serde_json::to_value(message)?, timeout)?;
        Ok(serde_json::from_value(response)?)
    }
}

/// Runs on the authenticated connection thread, outside the UI and IPC queue.
pub fn serve(device: &str, params: Value) -> Result<Value> {
    let home = tasty_utils::path::tasty_home().context("data home unavailable")?;
    let mut cfg: Value =
        load(&home.join("workflow-node.json")).context("workflow node unavailable")?;
    let controller = cfg.as_object_mut().and_then(|c| c.remove("controller"));
    ensure!(
        controller.as_ref().and_then(Value::as_str) == Some(device),
        "unregistered workflow controller"
    );
    cfg["home"] = json!(home);
    cfg["tasty"] = json!(std::env::current_exe()?);
    let msg: Message = serde_json::from_value(params)?;
    let reply =
        worker::handle(serde_json::from_value(cfg)?, msg).context("workflow request failed")?;
    Ok(serde_json::to_value(reply)?)
}
