//! CLI argument parsing for the daemon binary.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(name = "herd-daemon", about = "Herd daemon process")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Commands {
    /// Start the daemon (default)
    Start {
        /// Port to listen on
        #[arg(short, long, default_value = "50051")]
        port: u16,
        /// Config file path
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Run in foreground (don't daemonize)
        #[arg(long)]
        foreground: bool,
    },
    /// Stop a running daemon
    Stop,
    /// Check daemon status
    Status,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_parsing() {
        // Default (no args) -> None command
        let cli = Cli::try_parse_from(["herd-daemon"]).unwrap();
        assert!(cli.command.is_none());

        // Start with port
        let cli = Cli::try_parse_from(["herd-daemon", "start", "--port", "8080"]).unwrap();
        match cli.command.unwrap() {
            Commands::Start { port, config, foreground } => {
                assert_eq!(port, 8080);
                assert!(config.is_none());
                assert!(!foreground);
            }
            _ => panic!("expected Start"),
        }

        // Start with foreground
        let cli = Cli::try_parse_from(["herd-daemon", "start", "--foreground"]).unwrap();
        match cli.command.unwrap() {
            Commands::Start { foreground, .. } => assert!(foreground),
            _ => panic!("expected Start"),
        }

        // Status
        let cli = Cli::try_parse_from(["herd-daemon", "status"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Status)));

        // Stop
        let cli = Cli::try_parse_from(["herd-daemon", "stop"]).unwrap();
        assert!(matches!(cli.command, Some(Commands::Stop)));
    }
}
