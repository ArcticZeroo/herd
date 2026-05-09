pub mod client;
pub mod tui;

use anyhow::Result;
use client::DaemonConfig;
use client::DaemonClient;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("herd_tui=debug")
        .with_writer(|| {
            std::io::stderr()
        })
        .init();

    let config = DaemonConfig::default();
    let client = DaemonClient::connect(config).await?;

    let mut app = tui::App::new(client);
    app.run().await?;

    Ok(())
}
