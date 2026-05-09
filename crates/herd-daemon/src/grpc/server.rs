use std::net::SocketAddr;
use std::sync::Arc;

use tokio::sync::broadcast;
use tonic::transport::Server;

use herd_proto::agent_service_server::AgentServiceServer;
use herd_proto::daemon_service_server::DaemonServiceServer;
use herd_proto::project_service_server::ProjectServiceServer;
use herd_proto::task_service_server::TaskServiceServer;

use super::agent::AgentServiceImpl;
use super::daemon::DaemonServiceImpl;
use super::project::ProjectServiceImpl;
use super::state::AppState;
use super::task::TaskServiceImpl;

/// Start the gRPC server with all four services registered.
///
/// If `shutdown` is provided, the server will stop gracefully when a signal is
/// received on the broadcast channel. Pass `None` to run until the process exits.
pub async fn run_server(
    state: Arc<AppState>,
    addr: SocketAddr,
    shutdown: Option<broadcast::Receiver<()>>,
) -> Result<(), anyhow::Error> {
    let project_svc = ProjectServiceServer::new(ProjectServiceImpl::new(Arc::clone(&state)));
    let task_svc = TaskServiceServer::new(TaskServiceImpl::new(Arc::clone(&state)));
    let agent_svc = AgentServiceServer::new(AgentServiceImpl::new(Arc::clone(&state)));
    let daemon_svc = DaemonServiceServer::new(DaemonServiceImpl::new(Arc::clone(&state)));

    tracing::info!(%addr, "gRPC server listening");

    let server = Server::builder()
        .add_service(project_svc)
        .add_service(task_svc)
        .add_service(agent_svc)
        .add_service(daemon_svc);

    if let Some(mut shutdown_rx) = shutdown {
        server
            .serve_with_shutdown(addr, async move {
                let _ = shutdown_rx.recv().await;
            })
            .await?;
    } else {
        server.serve(addr).await?;
    }

    Ok(())
}
