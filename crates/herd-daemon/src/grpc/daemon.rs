use std::sync::Arc;
use std::sync::atomic::Ordering;

use tonic::{Request, Response, Status};

use herd_proto::daemon_service_server::DaemonService;
use herd_proto::{DaemonInfo, ShutdownRequest};

use super::state::AppState;

pub struct DaemonServiceImpl {
    state: Arc<AppState>,
}

impl DaemonServiceImpl {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

#[tonic::async_trait]
impl DaemonService for DaemonServiceImpl {
    async fn get_daemon_info(
        &self,
        _request: Request<()>,
    ) -> Result<Response<DaemonInfo>, Status> {
        let uptime = self.state.start_time.elapsed().as_secs() as u32;
        let active_agents = self
            .state
            .process_manager
            .list_processes()
            .iter()
            .filter(|(_, s)| {
                *s == crate::agent::ProcessStatus::Running
                    || *s == crate::agent::ProcessStatus::Starting
            })
            .count() as u32;

        Ok(Response::new(DaemonInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            uptime_secs: uptime,
            active_agents,
            connected_clients: 0,
            socket_path: String::new(),
        }))
    }

    async fn shutdown(
        &self,
        _request: Request<ShutdownRequest>,
    ) -> Result<Response<()>, Status> {
        tracing::info!("shutdown requested via gRPC");
        self.state.shutdown_flag.store(true, Ordering::SeqCst);
        let _ = self.state.shutdown_tx.send(());
        Ok(Response::new(()))
    }

    async fn ping(&self, _request: Request<()>) -> Result<Response<()>, Status> {
        Ok(Response::new(()))
    }
}
