pub mod attach;
pub mod client;
pub mod commands;
pub mod doctor;
pub mod init;
pub mod list;
pub mod register;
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
    #[arg(short, long, default_value = "http://127.0.0.1:50051")]
    endpoint: String,
}

#[derive(Subcommand)]
enum Commands {
    /// Attach to an agent's PTY (raw relay mode)
    Attach {
        /// Task ID to attach to
        task_id: String,

        /// Daemon gRPC endpoint
        #[arg(long, default_value = "http://127.0.0.1:50051")]
        endpoint: String,
    },
    /// Open task in Windows Terminal split pane
    Open {
        /// Task ID to open
        task_id: String,
        /// Worktree path override
        #[arg(long)]
        worktree: Option<String>,

        /// Daemon gRPC endpoint
        #[arg(long, default_value = "http://127.0.0.1:50051")]
        endpoint: String,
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
    /// Show daemon status and task summary
    Status,
    /// Create a new task
    New {
        /// Project name / task title
        project_name: String,
        /// Git branch (defaults to "main")
        #[arg(short, long)]
        branch: Option<String>,
        /// Initial prompt for the agent
        #[arg(long)]
        prompt: Option<String>,
    },
    /// Resume a paused task's agent
    Resume {
        /// Task ID to resume
        task_id: String,
    },
    /// Stop a task's agent
    Stop {
        /// Task ID to stop
        task_id: String,
    },
    /// Delete a task
    Delete {
        /// Task ID to delete
        task_id: String,
    },
    /// Search tasks
    Search {
        /// Search query
        query: String,
    },
    /// Run diagnostic checks on config, daemon, agents, and projects
    Doctor,
    /// Initialize herd configuration
    Init {
        /// Force overwrite existing config
        #[arg(long)]
        force: bool,
    },
    /// Register a project from an existing git root
    Register {
        /// Project name (auto-detected from git if omitted)
        name: Option<String>,
        /// Path to git root (defaults to current directory)
        path: Option<String>,
    },
    /// Manage the herd daemon
    Daemon {
        #[command(subcommand)]
        action: DaemonCommand,
    },
}

#[derive(Subcommand)]
enum DaemonCommand {
    /// Stop the running daemon
    Stop,
    /// Restart the daemon (stop + start)
    Restart,
    /// Show daemon status
    Status,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let log_buffer = tui::log_layer::LogBuffer::new();
    let in_memory_layer = tui::log_layer::InMemoryLogLayer::new(log_buffer.clone());

    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("herd_tui=debug"))
        .with(tracing_subscriber::fmt::layer().with_writer(|| std::io::stderr()))
        .with(in_memory_layer)
        .init();

    match cli.command {
        Some(Commands::Attach { task_id, endpoint }) => {
            attach::run_attach(&endpoint, &task_id).await?;
        }
        Some(Commands::Open { task_id, worktree, endpoint }) => {
            let worktree_path = worktree.unwrap_or_else(|| ".".to_string());
            let herd_exe = terminal::herd_exe_path()?;
            let herd_exe_str = herd_exe.to_string_lossy();
            terminal::open_in_wt(
                &task_id,
                &worktree_path,
                &task_id,
                &herd_exe_str,
                &endpoint,
            )?;
        }
        Some(Commands::List { project, active }) => {
            list::run_list(&cli.endpoint, project.as_deref(), active).await?;
        }
        Some(Commands::Status) => {
            commands::run_status(&cli.endpoint).await?;
        }
        Some(Commands::New {
            project_name,
            branch,
            prompt,
        }) => {
            commands::run_new(
                &cli.endpoint,
                &project_name,
                branch.as_deref(),
                prompt.as_deref(),
            )
            .await?;
        }
        Some(Commands::Resume { task_id }) => {
            commands::run_resume(&cli.endpoint, &task_id).await?;
        }
        Some(Commands::Stop { task_id }) => {
            commands::run_stop(&cli.endpoint, &task_id).await?;
        }
        Some(Commands::Delete { task_id }) => {
            commands::run_delete(&cli.endpoint, &task_id).await?;
        }
        Some(Commands::Search { query }) => {
            commands::run_search(&cli.endpoint, &query).await?;
        }
        Some(Commands::Doctor) => {
            doctor::run_doctor(&cli.endpoint).await?;
        }
        Some(Commands::Init { force }) => {
            init::run_init(force).await?;
        }
        Some(Commands::Register { name, path }) => {
            register::run_register(name.as_deref(), path.as_deref()).await?;
        }
        Some(Commands::Daemon { action }) => {
            use herd_tui::daemon_lifecycle;
            match action {
                DaemonCommand::Stop => {
                    match daemon_lifecycle::probe_daemon(&cli.endpoint).await {
                        Ok(_) => {
                            let channel = tonic::transport::Channel::from_shared(cli.endpoint.clone())?
                                .connect_timeout(std::time::Duration::from_secs(2))
                                .connect()
                                .await?;
                            let mut client = herd_proto::daemon_service_client::DaemonServiceClient::new(channel);
                            let _ = client.shutdown(herd_proto::ShutdownRequest { force: false }).await;
                            // Wait for it to go down
                            for _ in 0..20 {
                                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                                if daemon_lifecycle::probe_daemon(&cli.endpoint).await.is_err() {
                                    break;
                                }
                            }
                            eprintln!("Daemon stopped.");
                        }
                        Err(_) => {
                            eprintln!("Daemon is not running.");
                        }
                    }
                }
                DaemonCommand::Restart => {
                    match daemon_lifecycle::probe_daemon(&cli.endpoint).await {
                        Ok(info) => {
                            eprintln!("Stopping daemon v{}...", info.version);
                            let channel = tonic::transport::Channel::from_shared(cli.endpoint.clone())?
                                .connect_timeout(std::time::Duration::from_secs(2))
                                .connect()
                                .await?;
                            let mut client = herd_proto::daemon_service_client::DaemonServiceClient::new(channel);
                            let _ = client.shutdown(herd_proto::ShutdownRequest { force: false }).await;
                            for _ in 0..20 {
                                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                                if daemon_lifecycle::probe_daemon(&cli.endpoint).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            eprintln!("Daemon was not running.");
                        }
                    }
                    daemon_lifecycle::spawn_daemon(&cli.endpoint)?;
                    daemon_lifecycle::wait_for_daemon(&cli.endpoint, std::time::Duration::from_secs(5)).await?;
                    eprintln!("Daemon started (v{}).", env!("CARGO_PKG_VERSION"));
                }
                DaemonCommand::Status => {
                    match daemon_lifecycle::probe_daemon(&cli.endpoint).await {
                        Ok(info) => {
                            eprintln!("Daemon is running (v{}, {} active agents).", info.version, info.active_agents);
                        }
                        Err(_) => {
                            eprintln!("Daemon is not running.");
                        }
                    }
                }
            }
        }
        None => {
            // Ensure daemon is running (auto-start/restart as needed)
            use herd_tui::daemon_lifecycle::{ensure_daemon, DaemonStatus};
            match ensure_daemon(&cli.endpoint).await {
                Ok(DaemonStatus::Ready) => {}
                Ok(DaemonStatus::Started) => {
                    eprintln!("Started herd daemon.");
                }
                Ok(DaemonStatus::Restarted) => {
                    eprintln!("Restarted daemon (updated to v{}).", env!("CARGO_PKG_VERSION"));
                }
                Ok(DaemonStatus::VersionMismatch { daemon_version, our_version, active_agents }) => {
                    eprintln!(
                        "⚠  Daemon v{} is outdated (you have v{}), but {} active agent(s) prevent restart.",
                        daemon_version, our_version, active_agents
                    );
                    eprintln!("  The daemon will be restarted when agents finish.");
                }
                Ok(DaemonStatus::ClientOutdated { daemon_version, our_version }) => {
                    eprintln!(
                        "⚠  Your CLI (v{}) is older than the daemon (v{}). Consider updating.",
                        our_version, daemon_version
                    );
                }
                Err(e) => {
                    eprintln!("⚠  Could not start daemon: {e}");
                    eprintln!("  The TUI will run but won't be able to manage tasks.");
                }
            }

            // Launch TUI dashboard
            let config = DaemonConfig {
                endpoint: cli.endpoint,
            };
            let client = DaemonClient::connect(config).await?;
            let mut app = tui::App::new(client, log_buffer);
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
        assert_eq!(cli.endpoint, "http://127.0.0.1:50051");
    }

    #[test]
    fn test_cli_parsing_attach() {
        let cli = Cli::parse_from(["herd", "attach", "task-abc"]);
        match cli.command {
            Some(super::Commands::Attach { task_id, endpoint: _ }) => {
                assert_eq!(task_id, "task-abc");
            }
            _ => panic!("expected Attach command"),
        }
    }

    #[test]
    fn test_cli_parsing_open() {
        let cli = Cli::parse_from(["herd", "open", "task-xyz", "--worktree", "/some/path"]);
        match cli.command {
            Some(super::Commands::Open { task_id, worktree, endpoint: _ }) => {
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

    #[test]
    fn test_cli_parsing_status() {
        let cli = Cli::parse_from(["herd", "status"]);
        assert!(matches!(cli.command, Some(super::Commands::Status)));
    }

    #[test]
    fn test_cli_parsing_new_minimal() {
        let cli = Cli::parse_from(["herd", "new", "my-project"]);
        match cli.command {
            Some(super::Commands::New {
                project_name,
                branch,
                prompt,
            }) => {
                assert_eq!(project_name, "my-project");
                assert!(branch.is_none());
                assert!(prompt.is_none());
            }
            _ => panic!("expected New command"),
        }
    }

    #[test]
    fn test_cli_parsing_new_full() {
        let cli = Cli::parse_from([
            "herd",
            "new",
            "my-project",
            "--branch",
            "feature/foo",
            "--prompt",
            "Fix the login bug",
        ]);
        match cli.command {
            Some(super::Commands::New {
                project_name,
                branch,
                prompt,
            }) => {
                assert_eq!(project_name, "my-project");
                assert_eq!(branch.as_deref(), Some("feature/foo"));
                assert_eq!(prompt.as_deref(), Some("Fix the login bug"));
            }
            _ => panic!("expected New command"),
        }
    }

    #[test]
    fn test_cli_parsing_resume() {
        let cli = Cli::parse_from(["herd", "resume", "abc-123"]);
        match cli.command {
            Some(super::Commands::Resume { task_id }) => {
                assert_eq!(task_id, "abc-123");
            }
            _ => panic!("expected Resume command"),
        }
    }

    #[test]
    fn test_cli_parsing_stop() {
        let cli = Cli::parse_from(["herd", "stop", "abc-123"]);
        match cli.command {
            Some(super::Commands::Stop { task_id }) => {
                assert_eq!(task_id, "abc-123");
            }
            _ => panic!("expected Stop command"),
        }
    }

    #[test]
    fn test_cli_parsing_search() {
        let cli = Cli::parse_from(["herd", "search", "login bug"]);
        match cli.command {
            Some(super::Commands::Search { query }) => {
                assert_eq!(query, "login bug");
            }
            _ => panic!("expected Search command"),
        }
    }

    #[test]
    fn test_cli_parsing_doctor() {
        let cli = Cli::parse_from(["herd", "doctor"]);
        assert!(matches!(cli.command, Some(super::Commands::Doctor)));
    }

    #[test]
    fn test_cli_parsing_init() {
        let cli = Cli::parse_from(["herd", "init"]);
        match cli.command {
            Some(super::Commands::Init { force }) => {
                assert!(!force);
            }
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn test_cli_parsing_init_force() {
        let cli = Cli::parse_from(["herd", "init", "--force"]);
        match cli.command {
            Some(super::Commands::Init { force }) => {
                assert!(force);
            }
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn test_cli_parsing_register_no_args() {
        let cli = Cli::parse_from(["herd", "register"]);
        match cli.command {
            Some(super::Commands::Register { name, path }) => {
                assert!(name.is_none());
                assert!(path.is_none());
            }
            _ => panic!("expected Register command"),
        }
    }

    #[test]
    fn test_cli_parsing_register_name_only() {
        let cli = Cli::parse_from(["herd", "register", "my-proj"]);
        match cli.command {
            Some(super::Commands::Register { name, path }) => {
                assert_eq!(name.as_deref(), Some("my-proj"));
                assert!(path.is_none());
            }
            _ => panic!("expected Register command"),
        }
    }

    #[test]
    fn test_cli_parsing_register_name_and_path() {
        let cli = Cli::parse_from(["herd", "register", "my-proj", "./path"]);
        match cli.command {
            Some(super::Commands::Register { name, path }) => {
                assert_eq!(name.as_deref(), Some("my-proj"));
                assert_eq!(path.as_deref(), Some("./path"));
            }
            _ => panic!("expected Register command"),
        }
    }
}
