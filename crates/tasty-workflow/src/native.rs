//! Device-bound RPC. Only the worker's local configuration selects programs and paths.
use super::*;
use tasty_remote::transport::AttachEndpoint;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    pub(super) device: String,
    profile: Option<String>,
    record: Option<PathBuf>,
    ssh: Option<String>,
}

impl Link {
    pub(super) fn call(&self, message: &Message) -> Result<Reply> {
        let mut endpoint = match (&self.profile, &self.record, &self.ssh) {
            (Some(name), None, None) => AttachEndpoint::profile(name.clone()),
            (None, record, Some(alias)) => {
                let (target, binary, mode, _) = tasty_remote::browse::resolve_connection_spec(
                    None,
                    Some(alias),
                    "tasty",
                    "auto",
                )?;
                let remote = record
                    .as_ref()
                    .map(|s| s.to_str().context("invalid record path").map(str::to_owned))
                    .transpose()?;
                tasty_remote::transport::AttachWay::resolve(target, &binary, &mode, remote)?
                    .deferred()
            }
            (None, Some(path), None) => {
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
        let response = transfer::exchange(serde_json::to_value(message)?, |frame| {
            Ok(client.call("workflow.node", frame, timeout)?)
        })?;
        Ok(serde_json::from_value(response)?)
    }
}

/// Runs on the authenticated connection thread, outside the UI and IPC queue.
pub fn serve(
    device: &str,
    mut params: Value,
    transfer: &std::sync::Mutex<Transfer>,
) -> Result<Value> {
    let home = tasty_utils::path::tasty_home().context("data home unavailable")?;
    let mut cfg: Value =
        load(&home.join("workflow-node.json")).context("workflow node unavailable")?;
    let controller = cfg.as_object_mut().and_then(|c| c.remove("controller"));
    ensure!(
        controller.as_ref().and_then(Value::as_str) == Some(device),
        "unregistered workflow controller"
    );
    let mut transfer = transfer
        .lock()
        .map_err(|_| anyhow::anyhow!("transfer interrupted"))?;
    if let Some(response) = transfer.receive(&mut params)? {
        return Ok(response);
    }
    cfg["home"] = json!(home);
    cfg["tasty"] = json!(std::env::current_exe()?);
    let msg: Message = serde_json::from_value(params)?;
    let reply =
        worker::handle(serde_json::from_value(cfg)?, msg).context("workflow request failed")?;
    transfer.respond(serde_json::to_value(reply)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pool {
    integration: Option<crate::integration::Policy>,
    repo: PathBuf,
    nodes: BTreeMap<String, Endpoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    base: String,
    recipe: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default = "empty")]
    resources: Value,
    publish: Option<String>,
    input: Option<Record>,
    #[serde(default)]
    resume: bool,
}

pub const PLACE: &str = "workflow.place";
pub const POLL: &str = "workflow.node.poll";

/// Only the local operator can choose repositories and authenticated routes.
pub fn advance(ticket: &Value, cancel: bool) -> Result<Value> {
    if let Some(params) = ticket.get("integration") {
        if cancel {
            return Ok(json!({"state":"cancelled"}));
        }
        let home = tasty_utils::path::tasty_home().context("data home")?;
        let pool: Pool = load(&home.join("workflow-pool.json"))?;
        let policy = pool.integration.context("integration disabled")?;
        return crate::integration::merge(
            &pool.repo,
            &policy,
            params,
            &ticket["results"],
            &digest(&serde_json::to_vec(&ticket["attempt"])?),
        );
    }
    let spec: Placement = serde_json::from_value(ticket["placement"].clone())?;
    oid(&spec.base)?;
    parse_request(&spec.resources).map_err(anyhow::Error::msg)?;
    let home = tasty_utils::path::tasty_home().context("no Tasty home")?;
    let pool: Pool = load(&home.join("workflow-pool.json"))?;
    ensure!(
        pool.repo.is_absolute() && pool.nodes.values().all(|n| n.link.is_some()),
        "native workflows require authenticated routes"
    );
    let source = spec.input.as_ref().map(|_| "input".to_string());
    if spec.resume {
        ensure!(
            spec.input
                .as_ref()
                .and_then(|r| r.session.as_ref())
                .is_some(),
            "session unavailable"
        );
    }
    if let Some(input) = &spec.input {
        ensure!(
            matches!(input.state, State::Succeeded) && input.sha.is_some(),
            "unaccepted input"
        );
    }
    let job = Job {
        id: "execute".into(),
        needs: source.iter().cloned().collect(),
        labels: spec.labels,
        recipe: Some(spec.recipe),
        resources: spec.resources,
        session_from: source.clone().filter(|_| spec.resume),
        source,
        publish: spec.publish,
        merge: None,
    };
    let key = digest(&serde_json::to_vec(&ticket["attempt"])?);
    let plan = Plan {
        key,
        repo: pool.repo,
        base: spec.base,
        nodes: pool.nodes,
        jobs: vec![job],
    };
    Ok(serde_json::to_value(manager::advance(
        &plan, spec.input, cancel,
    )?)?)
}

/// Address an existing receipt, never a workspace or task selected by the caller.
pub fn answer(
    node: String,
    key: String,
    wait_id: String,
    answer: Value,
    choice: Option<String>,
) -> Result<Value> {
    let home = tasty_utils::path::tasty_home().context("data home")?;
    let pool: Pool = load(&home.join("workflow-pool.json"))?;
    let link = pool
        .nodes
        .get(&node)
        .and_then(|e| e.link.as_ref())
        .context("unknown workflow node")?;
    let reply = link.call(&Message {
        node,
        key,
        request: Request::Answer {
            wait_id,
            answer,
            choice,
        },
    })?;
    match reply {
        Reply::Answered { result } => Ok(result),
        _ => bail!("no open input wait on this placement"),
    }
}
