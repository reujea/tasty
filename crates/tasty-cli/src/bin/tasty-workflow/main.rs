//! Explicitly opted-in, direct SSH workflow nodes. No network listener.
mod conductor;
#[cfg(test)]
mod fixture;
mod manager;
mod worker;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::{Parser, Subcommand};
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

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Pin the target SHA and print an issue, review and merge plan.
    Conductor { lane: PathBuf },
    /// Reconcile ready jobs once, or keep polling until completion.
    Run {
        plan: PathBuf,
        #[arg(long)]
        wait: bool,
    },
    /// Cancel pending jobs and request cancellation of accepted tasks.
    Cancel { plan: PathBuf },
    /// Print the last durable snapshot without contacting workers.
    Status { plan: PathBuf },
    /// Display live node capabilities and budgets.
    Nodes { plan: PathBuf },
    /// Handle one authenticated SSH stdio request.
    Worker { config: PathBuf },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    host: String,
    binary: String,
    config: String,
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
    merge: Option<Merge>,
}
fn empty() -> Value {
    json!({})
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    target: String,
    reviews: Vec<String>,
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
    state: State,
    node: Option<String>,
    run: Option<String>,
    error: Option<String>,
    sha: Option<String>,
    result: Value,
    session: Option<Session>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Session {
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
        recipe: String,
        resources: Value,
        base: String,
        sha: String,
        pack: String,
        session: Option<Box<Session>>,
        publish: bool,
    },
    Poll,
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
        record: Record,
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
fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    file.try_lock().context("workflow is being reconciled")?;
    Ok(file)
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
    if endpoint.host == "local" {
        return worker::handle(
            load(Path::new(&endpoint.config))?,
            serde_json::from_value(serde_json::to_value(message)?)?,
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
fn main() -> Result<()> {
    match Cli::parse().action {
        Action::Conductor { lane } => println!(
            "{}",
            serde_json::to_string_pretty(&conductor::compile(load(&lane)?)?)?
        ),
        Action::Worker { config } => {
            let msg = serde_json::from_reader(std::io::stdin().lock())?;
            println!(
                "{}",
                serde_json::to_string(&worker::handle(load(&config)?, msg)?)?
            );
        }
        Action::Run { plan, wait } => manager::run(&plan, wait, false)?,
        Action::Cancel { plan } => manager::run(&plan, false, true)?,
        Action::Status { plan } => manager::status(&plan)?,
        Action::Nodes { plan } => manager::nodes(load(&plan)?)?,
    }
    Ok(())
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
