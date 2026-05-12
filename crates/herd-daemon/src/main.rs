use std::path::Path;

use anyhow::{bail, Context, Result};
use clap::Parser;

use herd_core::config::HerdConfig;
use herd_daemon::cli::{Cli, Commands};
use herd_daemon::daemon::{data_dir, Daemon};
use herd_daemon::log_broadcast::{BroadcastLogLayer, LogBroadcast};
use herd_daemon::pid;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let command = cli.command.unwrap_or(Commands::Start {
        port: 50051,
        config: None,
        foreground: true,
    });

    match command {
        Commands::Start {
            port,
            config,
            foreground: _,
        } => {
            // Initialize logging with broadcast layer for gRPC log streaming
            use tracing_subscriber::layer::SubscriberExt;
            use tracing_subscriber::util::SubscriberInitExt;

            let log_broadcast = LogBroadcast::new(1024);
            let broadcast_layer = BroadcastLogLayer::new(&log_broadcast);

            // Log to file in data dir
            let log_dir = data_dir();
            std::fs::create_dir_all(&log_dir).ok();
            let log_file = std::fs::File::create(log_dir.join("daemon.log"))
                .context("failed to create daemon.log")?;

            tracing_subscriber::registry()
                .with(tracing_subscriber::EnvFilter::new("herd_daemon=debug"))
                .with(tracing_subscriber::fmt::layer().with_writer(std::sync::Mutex::new(log_file)))
                .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
                .with(broadcast_layer)
                .init();

            tracing::info!("herd daemon starting...");

            // Check if another daemon is already running
            let pid_path = data_dir().join("herd.pid");
            if pid::is_daemon_running(&pid_path) {
                bail!("another daemon is already running (PID file: {})", pid_path.display());
            }

            // Load config
            let herd_config = if let Some(ref path) = config {
                HerdConfig::load(path)
                    .map_err(|e| anyhow::anyhow!("{e}"))
                    .context("loading config")?
            } else {
                let default_path = HerdConfig::default_path();
                if !default_path.exists() {
                    tracing::warn!(
                        "no config file found at {}; using built-in defaults. \
                         Run `herd init` to create one.",
                        default_path.display()
                    );
                }
                HerdConfig::load_or_default()
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            };

            // Create and run daemon
            let daemon = Daemon::new(herd_config).await?;
            daemon.run(port, log_broadcast).await?;

            tracing::info!("herd daemon shut down cleanly");
        }
        Commands::Stop => {
            let pid_path = data_dir().join("herd.pid");
            if let Some(pid) = pid::read_pid_file(&pid_path)? {
                if pid::is_daemon_running(&pid_path) {
                    eprintln!("Daemon is running (PID {pid}). Sending shutdown request...");
                    let addr = format!("http://127.0.0.1:50051");
                    match herd_proto::daemon_service_client::DaemonServiceClient::connect(addr).await {
                        Ok(mut client) => {
                            match client.shutdown(herd_proto::ShutdownRequest { force: false }).await {
                                Ok(_) => eprintln!("Shutdown signal sent. Daemon will stop shortly."),
                                Err(e) => eprintln!("Failed to send shutdown: {e}. Kill PID {pid} manually."),
                            }
                        }
                        Err(e) => {
                            eprintln!("Could not connect to daemon: {e}. Kill PID {pid} manually.");
                        }
                    }
                } else {
                    eprintln!("Stale PID file found. Cleaning up.");
                    pid::remove_pid_file(&pid_path)?;
                }
            } else {
                eprintln!("No daemon is running.");
            }
        }
        Commands::Status => {
            let pid_path = data_dir().join("herd.pid");
            if pid::is_daemon_running(&pid_path) {
                let pid = pid::read_pid_file(&pid_path)?.unwrap_or(0);
                println!("Daemon is running (PID {pid})");
            } else {
                println!("Daemon is not running");
                // Clean up stale PID file if present
                if Path::new(&pid_path).exists() {
                    pid::remove_pid_file(&pid_path)?;
                }
            }
        }
    }

    Ok(())
}
