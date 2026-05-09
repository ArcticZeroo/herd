use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("herd_daemon=debug")
        .init();

    tracing::info!("herd daemon starting...");

    // TODO: Load config, init DB, start gRPC server, process manager

    tracing::info!("herd daemon shutting down");
    Ok(())
}
