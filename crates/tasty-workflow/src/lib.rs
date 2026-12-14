//! Placement and handoff shared by the Tasty host and command line.
#[cfg(test)]
mod fixture;
mod manager;
pub mod native;
mod transfer;
mod worker;
pub use transfer::Transfer;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Seek,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use tasty_agent::budget::{Amount, Budget, units::parse_request};
use tasty_git_core::workflow::{Repo, oid};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    #[serde(default)]
    host: String,
    #[serde(default)]
    binary: String,
    #[serde(default)]
    config: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<native::Link>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    key: String,
    repo: PathBuf,
    base: String,
    nodes: BTreeMap<String, Endpoint>,
    jobs: Vec<Job>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    id: String,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default)]
    labels: Vec<String>,
    recipe: Option<String>,
    #[serde(default = "empty")]
    resources: Value,
    source: Option<String>,
    publish: Option<String>,
    session_from: Option<String>,
}
fn empty() -> Value {
    json!({})
}
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "snake_case")]
enum State {
    #[default]
    Pending,
    NoCandidate,
    Busy,
    Unreachable,
    Unknown,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Skipped,
}
impl State {
    fn done(&self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Skipped | Self::Cancelled
        )
    }
}
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    awaiting_input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<Value>,
    #[serde(default)]
    proposal: u64,
    #[serde(default)]
    queue: bool,
    #[serde(default)]
    declined: Option<String>,
    state: State,
    node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<String>,
    run: Option<String>,
    error: Option<String>,
    sha: Option<String>,
    result: Value,
    session: Option<Session>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Session {
    #[serde(default)]
    generation: String,
    node: String,
    provider: String,
    surface_id: u32,
    origin: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Probe,
    Place {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<Box<Value>>,
        recipe: String,
        resources: Value,
        base: String,
        sha: String,
        pack: String,
        session: Option<Box<Session>>,
        publish: bool,
        #[serde(default)]
        queue: bool,
    },
    Poll,
    Answer {
        wait_id: String,
        answer: Value,
        choice: Option<String>,
    },
    Cancel,
}
#[derive(Serialize, Deserialize)]
struct Message {
    node: String,
    key: String,
    request: Request,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Reply {
    Answered {
        result: Value,
    },
    Capabilities {
        labels: Vec<String>,
        recipes: Vec<String>,
        budget: Budget,
        used: Amount,
    },
    Busy,
    NoCandidate,
    Missing,
    Rejected {
        reason: String,
    },
    Report {
        record: Box<Record>,
        pack: Option<String>,
    },
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(
        &fs::read(path).with_context(|| path.display().to_string())?,
    )?)
}
struct Guard(File);

impl Drop for Guard {
    fn drop(&mut self) {
        // A concurrently forked child can retain the file description until
        // exec. Release the advisory lock explicitly before closing our copy.
        if let Err(e) = self.0.unlock() {
            tracing::warn!("workflow unlock: {e}");
        }
    }
}

fn lock(path: &Path) -> Result<Guard> {
    acquire(path, false)
}
fn acquire(path: &Path, wait: bool) -> Result<Guard> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    if wait {
        file.lock()?;
    } else {
        file.try_lock().context("workflow is being reconciled")?;
    }
    Ok(Guard(file))
}
fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let dir = path.parent().context("state directory")?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, value)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

// File-backed pipes keep large packs from blocking either side of the deadline.
fn invoke(mut cmd: Command, input: &Value) -> Result<Value> {
    let mut stdin = tempfile::tempfile()?;
    serde_json::to_writer(&mut stdin, input)?;
    stdin.rewind()?;
    let mut stdout = tempfile::tempfile()?;
    let mut child = cmd.stdin(stdin).stdout(stdout.try_clone()?).spawn()?;
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(exit) = child.try_wait()? {
            ensure!(exit.success(), "command exited with {exit}");
            break;
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            bail!("request timed out")
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    stdout.rewind()?;
    Ok(serde_json::from_reader(stdout)?)
}
fn send(endpoint: &Endpoint, message: &Message) -> Result<Reply> {
    if let Some(route) = &endpoint.link {
        return route.call(message);
    }
    if endpoint.host == "local" {
        return worker::handle(
            load(Path::new(&endpoint.config))?,
            serde_json::from_value(serde_json::to_value(message)?)?,
        );
    }
    for word in [&endpoint.host, &endpoint.binary, &endpoint.config] {
        ensure!(
            !word.is_empty()
                && !word.starts_with('-')
                && word
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c)),
            "invalid SSH alias or path"
        );
    }
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-T",
        "-oBatchMode=yes",
        "-oConnectTimeout=8",
        "--",
        &endpoint.host,
        &endpoint.binary,
        "worker",
        &endpoint.config,
    ]);
    Ok(serde_json::from_value(invoke(
        cmd,
        &serde_json::to_value(message)?,
    )?)?)
}
fn capacity(budget: Budget, used: Amount, amount: Amount) -> Option<Reply> {
    if budget.exceeded_by(amount) {
        return Some(Reply::NoCandidate);
    }
    let remaining = Budget {
        cpu_millis: budget.cpu_millis.map(|v| v.saturating_sub(used.cpu_millis)),
        memory_mib: budget.memory_mib.map(|v| v.saturating_sub(used.memory_mib)),
    };
    remaining.exceeded_by(amount).then_some(Reply::Busy)
}

/// The smallest share of any budgeted resource left after `amount`, in millionths.
/// A node without a budget for either resource counts as fully free.
fn free_share(budget: Budget, used: Amount, amount: Amount) -> u64 {
    let left = |total: Option<u32>, used: u32, want: u32| {
        total.filter(|t| *t > 0).map(|t| {
            let rest = u64::from(t).saturating_sub(u64::from(used) + u64::from(want));
            rest * 1_000_000 / u64::from(t)
        })
    };
    [
        left(budget.cpu_millis, used.cpu_millis, amount.cpu_millis),
        left(budget.memory_mib, used.memory_mib, amount.memory_mib),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(1_000_000)
}

pub use manager::{run, status};
pub fn nodes(path: &Path, output: impl std::io::Write) -> Result<()> {
    manager::nodes(load(path)?, output)
}
pub fn stdio(config: &Path, msg: Value) -> Result<Value> {
    Ok(serde_json::to_value(worker::handle(
        load(config)?,
        serde_json::from_value(msg)?,
    )?)?)
}
