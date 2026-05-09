pub mod attach;
pub mod client;
pub mod list;
pub mod terminal;
pub mod tui;

use anyhow::Result;
use clap::{Parser, Subcommand};

use client::DaemonConfig;
use client::DaemonClient;

#[derive(Parser)]
#[command(name = "herd")]
#[command(about = "Herd — multi-agent task manager")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Daemon gRPC endpoint
    #[arg(short, long, default_value = "http://[::1]:50051")]
    endpoint: String,
}

#[derive(Subcommand)]
enum Commands {
    /// Attach to an agent's PTY (raw relay mode)
    Attach {
        /// Task ID to attach to
        task_id: String,
    },
    /// Open task in Windows Terminal split pane
    Open {
        /// Task ID to open
        task_id: String,
        /// Worktree path override
        #[arg(long)]
        worktree: Option<String>,
    },
    /// List all tasks
    List {
        /// Filter by project
        #[arg(short, long)]
        project: Option<String>,
        /// Show only active tasks
        #[arg(short, long)]
        active: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    tracing_subscriber::fmt()
        .with_env_filter("herd_tui=debug")
        .with_writer(|| std::io::stderr())
        .init();

    match cli.command {
        Some(Commands::Attach { task_id }) => {
            attach::run_attach(&cli.endpoint, &task_id).await?;
        }
        Some(Commands::Open { task_id, worktree }) => {
            let worktree_path = worktree.unwrap_or_else(|| ".".to_string());
            let herd_exe = terminal::herd_exe_path()?;
            let herd_exe_str = herd_exe.to_string_lossy();
            terminal::open_in_wt(
                &task_id,
                &worktree_path,
                &task_id,
                &herd_exe_str,
                &cli.endpoint,
            )?;
        }
        Some(Commands::List { project, active }) => {
            list::run_list(&cli.endpoint, project.as_deref(), active).await?;
        }
        None => {
            // Default: launch TUI dashboard
            let config = DaemonConfig {
                endpoint: cli.endpoint,
            };
            let client = DaemonClient::connect(config).await?;
            let mut app = tui::App::new(client);
            app.run().await?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::Cli;

    #[test]
    fn test_cli_parsing_no_args() {
        let cli = Cli::parse_from(["herd"]);
        assert!(cli.command.is_none());
        assert_eq!(cli.endpoint, "http://[::1]:50051");
    }

    #[test]
    fn test_cli_parsing_attach() {
        let cli = Cli::parse_from(["herd", "attach", "task-abc"]);
        match cli.command {
            Some(super::Commands::Attach { task_id }) => {
                assert_eq!(task_id, "task-abc");
            }
            _ => panic!("expected Attach command"),
        }
    }

    #[test]
    fn test_cli_parsing_open() {
        let cli = Cli::parse_from(["herd", "open", "task-xyz", "--worktree", "/some/path"]);
        match cli.command {
            Some(super::Commands::Open { task_id, worktree }) => {
                assert_eq!(task_id, "task-xyz");
                assert_eq!(worktree.as_deref(), Some("/some/path"));
            }
            _ => panic!("expected Open command"),
        }
    }

    #[test]
    fn test_cli_parsing_list_active() {
        let cli = Cli::parse_from(["herd", "list", "--active", "-p", "proj-1"]);
        match cli.command {
            Some(super::Commands::List { project, active }) => {
                assert_eq!(project.as_deref(), Some("proj-1"));
                assert!(active);
            }
            _ => panic!("expected List command"),
        }
    }

    #[test]
    fn test_cli_parsing_custom_endpoint() {
        let cli = Cli::parse_from(["herd", "--endpoint", "http://localhost:9090", "list"]);
        assert_eq!(cli.endpoint, "http://localhost:9090");
    }
}
