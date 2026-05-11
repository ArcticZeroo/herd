use std::sync::Arc;
use std::sync::atomic::Ordering;

use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use herd_proto::daemon_service_server::DaemonService;
use herd_proto::{DaemonInfo, LogEntry, ShutdownRequest, StreamLogsRequest};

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
    type StreamLogsStream = ReceiverStream<Result<LogEntry, Status>>;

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

    async fn stream_logs(
        &self,
        request: Request<StreamLogsRequest>,
    ) -> Result<Response<Self::StreamLogsStream>, Status> {
        let min_level = request.into_inner().min_level.to_uppercase();
        let min_level = if min_level.is_empty() {
            "DEBUG".to_string()
        } else {
            min_level
        };

        let mut broadcast_rx = self.state.log_broadcast.subscribe();
        let (tx, rx) = tokio::sync::mpsc::channel(256);

        tokio::spawn(async move {
            loop {
                match broadcast_rx.recv().await {
                    Ok(line) => {
                        if !passes_level_filter(&line.level, &min_level) {
                            continue;
                        }
                        let entry = LogEntry {
                            timestamp: line.timestamp,
                            level: line.level,
                            target: line.target,
                            message: line.message,
                        };
                        if tx.send(Ok(entry)).await.is_err() {
                            break; // client disconnected
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!(dropped = n, "log stream client lagged, dropped messages");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        Ok(Response::new(ReceiverStream::new(rx)))
    }
}

fn passes_level_filter(level: &str, min: &str) -> bool {
    let level_ord = level_to_ord(level);
    let min_ord = level_to_ord(min);
    level_ord >= min_ord
}

fn level_to_ord(level: &str) -> u8 {
    match level {
        "TRACE" => 0,
        "DEBUG" => 1,
        "INFO" => 2,
        "WARN" => 3,
        "ERROR" => 4,
        _ => 1,
    }
}
