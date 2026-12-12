use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use tasty_workflow::{conductor_plan, nodes, run, status, stdio};
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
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
    match Cli::parse().action {
        Action::Native { lane } => println!(
            "{}",
            serde_json::to_string_pretty(&tasty_workflow::lane::compile(serde_json::from_slice(
                &std::fs::read(lane)?
            )?)?)?
        ),
        Action::Device => println!("{}", tasty_ipc::remote_link::device_key()?.id()),
        Action::Conductor { lane } => {
            println!("{}", serde_json::to_string_pretty(&conductor_plan(&lane)?)?)
        }
        Action::Worker { config } => {
            let msg = serde_json::from_reader(std::io::stdin().lock())?;
            println!("{}", serde_json::to_string(&stdio(&config, msg)?)?);
        }
        Action::Run { plan, wait } => run(&plan, wait, false, std::io::stdout())?,
        Action::Cancel { plan } => run(&plan, false, true, std::io::stdout())?,
        Action::Status { plan } => status(&plan, std::io::stdout())?,
        Action::Nodes { plan } => nodes(&plan, std::io::stdout())?,
    }
    Ok(())
}
