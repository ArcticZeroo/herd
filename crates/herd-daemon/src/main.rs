use std::path::Path;

use anyhow::{bail, Context, Result};
use clap::Parser;

use herd_core::config::HerdConfig;
use herd_daemon::cli::{Cli, Commands};
use herd_daemon::daemon::{data_dir, Daemon};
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
            // Initialize logging
            tracing_subscriber::fmt()
                .with_env_filter("herd_daemon=debug")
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
            daemon.run(port).await?;

            tracing::info!("herd daemon shut down cleanly");
        }
        Commands::Stop => {
            let pid_path = data_dir().join("herd.pid");
            if let Some(pid) = pid::read_pid_file(&pid_path)? {
                if pid::is_daemon_running(&pid_path) {
                    eprintln!("Daemon is running (PID {pid}). Sending stop signal...");
                    // In the future this will connect via gRPC to request shutdown.
                    // For now, just report the PID.
                    eprintln!("gRPC shutdown not yet implemented. Kill PID {pid} manually.");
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
