//! `nexus`: one program for the controller, the agent and maintenance.

mod serve;
mod tls;

use std::{path::PathBuf, sync::Arc};

use clap::{Parser, Subcommand};
use nexus_agent::actions::Standalone;
use nexus_core::{
    config::{create_private_dir, default_data_dir, Config},
    db::{Db, MigrationPolicy},
    logging, Error, Result,
};

#[derive(Parser)]
#[command(name = "nexus", version, about = "NEXUS OS: manage isolated browser environments and your own proxies")]
struct Cli {
    /// Folder for the database, profiles, keys and logs.
    #[arg(long, global = true, env = "NEXUS_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the controller and open the dashboard (the default).
    Serve {
        /// Do not open a browser window.
        #[arg(long)]
        no_open: bool,
    },
    /// Connect this computer to a controller as a node.
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
    /// Update the database after installing a new version.
    Migrate {
        /// Confirm the change. A backup is written first.
        #[arg(long)]
        approve: bool,
    },
    /// Show a read-only report of this computer and its network.
    Doctor,
    /// Create a private certificate authority and a server certificate.
    TlsInit {
        /// Host names and IP addresses under which the controller is reached.
        #[arg(long = "host", required = true)]
        hosts: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AgentCommand {
    /// Register this computer with a one-time token from the dashboard.
    Enroll {
        #[arg(long)]
        controller: String,
        /// Prefer the environment variable: arguments are visible to other users.
        #[arg(long, env = "NEXUS_ENROLL_TOKEN", hide_env_values = true)]
        token: String,
        #[arg(long)]
        name: String,
        /// CA certificate of the controller, as written by `nexus tls-init`.
        #[arg(long)]
        ca_file: Option<PathBuf>,
    },
    /// Report to the controller until stopped.
    Run,
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let double_clicked = cli.command.is_none();
    match run(cli) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            if double_clicked && cfg!(windows) {
                // Keep the window open, so that the message can be read.
                eprintln!("Press Enter to close.");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let data_dir = cli.data_dir.map_or_else(default_data_dir, Ok)?;
    let data_dir = std::path::absolute(data_dir)?;
    nexus_controller::startup::install_crypto()?;
    let runtime = tokio::runtime::Runtime::new()?;
    match cli.command.unwrap_or(Command::Serve { no_open: false }) {
        Command::Serve { no_open } => runtime.block_on(serve::run(&data_dir, !no_open)),
        Command::Agent { command } => {
            create_private_dir(&data_dir)?;
            let config = Config::load(&data_dir)?;
            logging::init(&data_dir, &config.logging.level)?;
            runtime.block_on(agent(&data_dir, command))
        }
        Command::Migrate { approve } => {
            let policy = if approve { MigrationPolicy::Approved } else { MigrationPolicy::RequireApproval };
            let db = Db::open(&data_dir.join("nexus.db"), policy)?;
            println!("The database is up to date (version {}).", db.schema_version()?);
            Ok(())
        }
        Command::Doctor => doctor(),
        Command::TlsInit { hosts } => tls::init(&data_dir, hosts),
    }
}

async fn agent(data_dir: &std::path::Path, command: AgentCommand) -> Result<()> {
    match command {
        AgentCommand::Enroll { controller, token, name, ca_file } => {
            let id = nexus_agent::client::enroll(data_dir, &controller, &token, &name, ca_file).await?;
            println!("Enrolled as node {id}. Start reporting with: nexus agent run");
            Ok(())
        }
        AgentCommand::Run => {
            // A running NEXUS reports by itself, and two reporters would share the commands.
            let lock = std::fs::File::create(data_dir.join("nexus.lock"))?;
            if lock.try_lock().is_err() {
                return Err(Error::conflict("NEXUS is running here and already reports to the controller"));
            }
            tokio::select! {
                result = nexus_agent::client::run(data_dir, Arc::new(Standalone)) => result,
                _ = tokio::signal::ctrl_c() => Ok(()),
            }
        }
    }
}

fn doctor() -> Result<()> {
    let browsers = nexus_browser::detect::installed("");
    let report = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": nexus_agent::client::os_name(),
        "capabilities": nexus_agent::capabilities::collect(&browsers),
        "browsers": browsers,
        "network": nexus_net::discovery::inspect(),
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
