use std::sync::Arc;

use futures::StreamExt;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status, Streaming};
use tracing::warn;

use herd_proto::agent_service_server::AgentService;
use herd_proto::{
    AgentInput, AgentOutput, AgentStatus, GetAgentStatusRequest, RestartAgentRequest,
    StopAgentRequest, WatchAgentStatusRequest,
    agent_input, agent_output,
};

use super::convert::{managed_process_to_agent_status, process_status_to_proto};
use super::state::AppState;

pub struct AgentServiceImpl {
    state: Arc<AppState>,
}

impl AgentServiceImpl {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

#[tonic::async_trait]
impl AgentService for AgentServiceImpl {
    type AttachToAgentStream = ReceiverStream<Result<AgentOutput, Status>>;

    async fn attach_to_agent(
        &self,
        request: Request<Streaming<AgentInput>>,
    ) -> Result<Response<Self::AttachToAgentStream>, Status> {
        let mut stream = request.into_inner();
        let (tx, rx) = mpsc::channel(64);
        let state = Arc::clone(&self.state);

        tracing::info!("attach_to_agent: RPC called");

        tokio::spawn(async move {
            // First message must be an attach request.
            let first = match stream.next().await {
                Some(Ok(msg)) => msg,
                Some(Err(e)) => {
                    warn!("attach stream error on first message: {e}");
                    return;
                }
                None => {
                    warn!("attach stream closed before first message");
                    return;
                }
            };

            let attach_req = match first.payload {
                Some(agent_input::Payload::Attach(req)) => req,
                _ => {
                    let _ = tx
                        .send(Err(Status::invalid_argument(
                            "first message must be AttachRequest",
                        )))
                        .await;
                    return;
                }
            };

            let agent_id = attach_req.agent_id.clone();
            let client_id = uuid::Uuid::new_v4().to_string();
            let attach_cols = attach_req.cols;
            let attach_rows = attach_req.rows;
            tracing::info!(agent_id = %agent_id, client_id = %client_id, cols = attach_cols, rows = attach_rows, "attaching to PTY session");

            // Resize the ConPTY to match the client's terminal size before
            // subscribing, so the agent renders for the correct dimensions.
            if attach_cols > 0 && attach_rows > 0 {
                if let Err(e) = state.pty_registry.resize_session(
                    &agent_id,
                    attach_cols as u16,
                    attach_rows as u16,
                ) {
                    tracing::warn!(agent_id = %agent_id, error = %e, "failed to resize PTY on attach");
                } else {
                    tracing::info!(agent_id = %agent_id, cols = attach_cols, rows = attach_rows, "resized PTY to client size");
                }
            }

            // Attach to PtyRegistry.
            let handle = match state.pty_registry.attach(&agent_id, client_id.clone()) {
                Ok(h) => {
                    tracing::info!(agent_id = %agent_id, scrollback_len = h.scrollback.len(), "attached successfully");
                    h
                }
                Err(e) => {
                    warn!(agent_id = %agent_id, error = %e, "attach failed");
                    let _ = tx
                        .send(Err(Status::not_found(format!(
                            "cannot attach to agent {agent_id}: {e}"
                        ))))
                        .await;
                    return;
                }
            };

            // Send scrollback as AttachResponse.
            let scrollback: Vec<u8> = handle
                .scrollback
                .iter()
                .flat_map(|b| b.to_vec())
                .collect();

            let attach_response = AgentOutput {
                payload: Some(agent_output::Payload::Attached(
                    herd_proto::AttachResponse {
                        scrollback: scrollback.into(),
                        cols: attach_req.cols,
                        rows: attach_req.rows,
                    },
                )),
            };

            if tx.send(Ok(attach_response)).await.is_err() {
                state.pty_registry.detach(&agent_id, &client_id);
                return;
            }

            // Forward live PTY output to client.
            let mut live = handle.live_stream;
            let tx_live = tx.clone();
            let agent_id_live = agent_id.clone();
            let state_detach = Arc::clone(&state);
            let client_id_detach = client_id.clone();

            tracing::info!(agent_id = %agent_id, "starting live output forwarding task");
            let forward_task = tokio::spawn(async move {
                let mut fwd_count = 0usize;
                let mut fwd_bytes = 0usize;
                tracing::info!(agent_id = %agent_id_live, "forward task: waiting for first broadcast message");
                loop {
                    match live.recv().await {
                        Ok(data) => {
                            fwd_count += 1;
                            fwd_bytes += data.len();
                            if fwd_count <= 5 || fwd_count % 50 == 0 {
                                tracing::info!(
                                    agent_id = %agent_id_live,
                                    fwd_count,
                                    bytes = data.len(),
                                    total_fwd_bytes = fwd_bytes,
                                    "forwarding PTY output to client"
                                );
                            }
                            let msg = AgentOutput {
                                payload: Some(agent_output::Payload::StdoutData(data.to_vec())),
                            };
                            if tx_live.send(Ok(msg)).await.is_err() {
                                tracing::info!(agent_id = %agent_id_live, "client channel closed, stopping forward");
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            warn!(agent_id = %agent_id_live, lagged = n, "broadcast lagged");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            tracing::info!(agent_id = %agent_id_live, fwd_count, fwd_bytes, "broadcast channel closed");
                            break;
                        }
                    }
                }
                tracing::info!(agent_id = %agent_id_live, fwd_count, fwd_bytes, "forward task exiting, detaching");
                state_detach
                    .pty_registry
                    .detach(&agent_id_live, &client_id_detach);
            });

            // Process incoming client messages (stdin data, resize).
            while let Some(msg) = stream.next().await {
                match msg {
                    Ok(input) => match input.payload {
                        Some(agent_input::Payload::StdinData(data)) => {
                            tracing::debug!(agent_id = %agent_id, bytes = data.len(), "stdin data received");
                            if let Err(e) = state.pty_registry.write_to_session(&agent_id, &data) {
                                warn!(agent_id = %agent_id, error = %e, "failed to write stdin to PTY");
                            }
                        }
                        Some(agent_input::Payload::Resize(resize)) => {
                            tracing::debug!(agent_id = %agent_id, cols = resize.cols, rows = resize.rows, "resize received");
                            if let Err(e) = state.pty_registry.resize_session(
                                &agent_id,
                                resize.cols as u16,
                                resize.rows as u16,
                            ) {
                                warn!(agent_id = %agent_id, error = %e, "failed to resize PTY");
                            }
                        }
                        _ => {}
                    },
                    Err(e) => {
                        warn!(agent_id = %agent_id, "client stream error: {e}");
                        break;
                    }
                }
            }

            tracing::info!(agent_id = %agent_id, "client detached");
            forward_task.abort();
            state.pty_registry.detach(&agent_id, &client_id);
        });

        Ok(Response::new(ReceiverStream::new(rx)))
    }

    async fn get_agent_status(
        &self,
        request: Request<GetAgentStatusRequest>,
    ) -> Result<Response<AgentStatus>, Status> {
        let agent_id = &request.get_ref().agent_id;
        if agent_id.is_empty() {
            return Err(Status::invalid_argument("agent_id is required"));
        }

        // Find the process in the process manager.
        let processes = self.state.process_manager.list_processes();
        let _found = processes
            .iter()
            .find(|(tid, _)| tid == agent_id)
            .ok_or_else(|| Status::not_found(format!("agent {agent_id} not found")))?;

        // Get full status. We construct from what we have.
        let status = self
            .state
            .process_manager
            .get_status(agent_id)
            .ok_or_else(|| Status::not_found(format!("agent {agent_id} not found")))?;

        let attached = self.state.pty_registry.is_attached(agent_id);

        Ok(Response::new(AgentStatus {
            agent_id: agent_id.clone(),
            task_id: agent_id.clone(),
            process_status: process_status_to_proto(status),
            pid: 0,
            restart_count: 0,
            started_at: None,
            exit_code: None,
            client_attached: attached,
        }))
    }

    async fn restart_agent(
        &self,
        request: Request<RestartAgentRequest>,
    ) -> Result<Response<AgentStatus>, Status> {
        let agent_id = &request.get_ref().agent_id;
        if agent_id.is_empty() {
            return Err(Status::invalid_argument("agent_id is required"));
        }

        let managed = self
            .state
            .process_manager
            .restart_agent(agent_id)
            .await
            .map_err(|e| Status::internal(format!("restart failed: {e}")))?;

        Ok(Response::new(managed_process_to_agent_status(&managed)))
    }

    async fn stop_agent(
        &self,
        request: Request<StopAgentRequest>,
    ) -> Result<Response<()>, Status> {
        let req = request.into_inner();
        if req.agent_id.is_empty() {
            return Err(Status::invalid_argument("agent_id is required"));
        }

        self.state
            .process_manager
            .stop_agent(&req.agent_id, req.force)
            .await
            .map_err(|e| Status::internal(format!("stop failed: {e}")))?;

        Ok(Response::new(()))
    }

    type WatchAgentStatusStream = ReceiverStream<Result<AgentStatus, Status>>;

    async fn watch_agent_status(
        &self,
        request: Request<WatchAgentStatusRequest>,
    ) -> Result<Response<Self::WatchAgentStatusStream>, Status> {
        let agent_id = request.into_inner().agent_id;
        if agent_id.is_empty() {
            return Err(Status::invalid_argument("agent_id is required"));
        }

        let (tx, rx) = mpsc::channel(16);
        let mut status_rx = self.state.process_manager.subscribe_status();

        tokio::spawn(async move {
            while status_rx.changed().await.is_ok() {
                let (task_id, status) = status_rx.borrow_and_update().clone();
                if task_id == agent_id {
                    let msg = AgentStatus {
                        agent_id: agent_id.clone(),
                        task_id: task_id.clone(),
                        process_status: process_status_to_proto(status),
                        pid: 0,
                        restart_count: 0,
                        started_at: None,
                        exit_code: None,
                        client_attached: false,
                    };
                    if tx.send(Ok(msg)).await.is_err() {
                        break;
                    }
                }
            }
        });

        Ok(Response::new(ReceiverStream::new(rx)))
    }
}
