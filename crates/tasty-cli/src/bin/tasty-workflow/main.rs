use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use tasty_cli::out;
use tasty_workflow::{conductor_plan, nodes, run, status, stdio};
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Answer the specified input wait on a pinned placement.
    Answer {
        #[arg(long)]
        node: String,
        #[arg(long)]
        request: String,
        #[arg(long)]
        wait_id: String,
        #[arg(long, conflicts_with = "choice", required_unless_present = "choice")]
        answer: Option<String>,
        #[arg(long)]
        choice: Option<String>,
    },
    /// Generate a v2 workflow for agent workflow-submit.
    Native { lane: PathBuf },
    /// Print the device ID for this Tasty home.
    Device,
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

fn main() -> Result<()> {
    out::quiet_if_stdout_closed(execute(Cli::parse().action))
}

fn execute(action: Action) -> Result<()> {
    match action {
        Action::Native { lane } => out::line(format_args!(
            "{}",
            serde_json::to_string_pretty(&tasty_workflow::lane::compile(serde_json::from_slice(
                &std::fs::read(lane)?
            )?)?)?
        ))?,
        Action::Answer {
            node,
            request,
            wait_id,
            answer,
            choice,
        } => {
            let value = answer
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?
                .unwrap_or_default();
            out::line(format_args!(
                "{}",
                tasty_workflow::native::answer(node, request, wait_id, value, choice)?
            ))?;
        }
        Action::Device => out::line(format_args!(
            "{}",
            tasty_ipc::remote_link::device_key()?.id()
        ))?,
        Action::Conductor { lane } => out::line(format_args!(
            "{}",
            serde_json::to_string_pretty(&conductor_plan(&lane)?)?
        ))?,
        Action::Worker { config } => {
            let msg = serde_json::from_reader(std::io::stdin().lock())?;
            out::line(format_args!(
                "{}",
                serde_json::to_string(&stdio(&config, msg)?)?
            ))?;
        }
        Action::Run { plan, wait } => run(&plan, wait, false, std::io::stdout())?,
        Action::Cancel { plan } => run(&plan, false, true, std::io::stdout())?,
        Action::Status { plan } => status(&plan, std::io::stdout())?,
        Action::Nodes { plan } => nodes(&plan, std::io::stdout())?,
    }
    Ok(())
}
