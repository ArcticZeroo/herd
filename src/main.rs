pub mod agent;
pub mod config;
pub mod error;
pub mod model;
pub mod project;
pub mod worktree;

mod daemon;
mod tui;

use anyhow::Result;
use daemon::client::DaemonConfig;
use daemon::DaemonClient;

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging (writes to file, not stdout — we own the terminal)
    tracing_subscriber::fmt()
        .with_env_filter("herd=debug")
        .with_writer(|| {
            // In production: write to $XDG_STATE_HOME/herd/herd.log
            std::io::stderr()
        })
        .init();

    let config = DaemonConfig::default();
    let client = DaemonClient::connect(config).await?;

    let mut app = tui::App::new(client);
    app.run().await?;

    Ok(())
}
