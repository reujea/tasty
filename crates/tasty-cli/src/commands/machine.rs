//! `tasty tool machine ...` — 머신 목록의 **clap 선언**.
//!
//! 실행은 [`crate::local::machine`] 이 한다(로컬 파일과 그 머신으로의 접속, 이 Tasty 의 IPC 미경유).

use clap::Subcommand;

#[derive(Subcommand)]
pub enum MachineCommands {
    /// Register a machine under a name. It is reached through a saved tasty-attach profile
    Add {
        /// Name for the machine: 1-64 characters of lowercase letters, digits, '_' and '-'
        name: String,
        /// Name of the tasty-attach profile used to reach the machine
        #[arg(long)]
        profile: String,
        /// Label for choosing this machine (repeatable): lowercase letters, digits, '_', '-' and '.'
        #[arg(long = "label")]
        labels: Vec<String>,
    },
    /// Print the registered machines as JSON
    List,
    /// Remove a machine from the list. The profile is kept
    Remove {
        /// Name of the machine to remove
        name: String,
    },
    /// Connect to each machine and print its budget limit and current use as JSON
    Status {
        /// Name of one machine to ask (default: every registered machine)
        name: Option<String>,
    },
}
