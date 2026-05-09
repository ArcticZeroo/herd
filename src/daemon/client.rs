//! gRPC client wrapper for communicating with the herd daemon.
//!
//! All methods return domain types. The client translates between protobuf
//! wire types and the `model` crate. Every call is async and cancellation-safe.

use anyhow::Result;
use uuid::Uuid;

use crate::model::{Project, ProjectId, Task, TaskId, TaskStatus};

/// Configuration for connecting to the daemon.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub endpoint: String,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            endpoint: "http://[::1]:50051".to_string(),
        }
    }
}

/// Client handle to the herd daemon. Cheaply cloneable (wraps an Arc'd channel).
#[derive(Debug, Clone)]
pub struct DaemonClient {
    _config: DaemonConfig,
    // In a real build this holds a `tonic::transport::Channel` and generated
    // client stubs. Stubbed here so the TUI compiles standalone.
}

impl DaemonClient {
    pub async fn connect(config: DaemonConfig) -> Result<Self> {
        // TODO: establish tonic channel
        Ok(Self { _config: config })
    }

    // ── Queries ──────────────────────────────────────────────────────

    pub async fn list_projects(&self) -> Result<Vec<Project>> {
        // TODO: gRPC call
        Ok(vec![])
    }

    pub async fn list_tasks(&self, _project_id: Option<ProjectId>) -> Result<Vec<Task>> {
        Ok(vec![])
    }

    pub async fn get_task(&self, _id: TaskId) -> Result<Option<Task>> {
        Ok(None)
    }

    pub async fn search_tasks(&self, _query: &str) -> Result<Vec<Task>> {
        Ok(vec![])
    }

    pub async fn get_agent_output(&self, _task_id: TaskId, _tail: usize) -> Result<Vec<String>> {
        Ok(vec![])
    }

    // ── Mutations ────────────────────────────────────────────────────

    pub async fn create_task(&self, _req: CreateTaskRequest) -> Result<Task> {
        anyhow::bail!("not connected to daemon")
    }

    pub async fn set_task_status(&self, _id: TaskId, _status: TaskStatus) -> Result<()> {
        Ok(())
    }

    pub async fn register_project(&self, _name: String, _path: String) -> Result<Project> {
        anyhow::bail!("not connected to daemon")
    }

    pub async fn open_agent_terminal(&self, _task_id: TaskId) -> Result<()> {
        // Launches a new Windows Terminal tab / pane connected to agent PTY
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct CreateTaskRequest {
    pub project_id: ProjectId,
    pub name: String,
    pub description: Option<String>,
    pub branch: String,
    pub agent_command: Option<String>,
}

/// Events streamed from the daemon to keep the TUI in sync.
#[derive(Debug, Clone)]
pub enum DaemonEvent {
    TaskUpdated(Task),
    TaskCreated(Task),
    TaskRemoved(TaskId),
    AgentOutput { task_id: TaskId, line: String },
    Connected,
    Disconnected,
}

// Placeholder for the subscription stream type.
pub type EventStream = tokio::sync::mpsc::UnboundedReceiver<DaemonEvent>;

impl DaemonClient {
    /// Subscribe to real-time daemon events. The TUI feeds these into
    /// its async action channel.
    pub async fn subscribe_events(&self) -> Result<EventStream> {
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        // TODO: wire to gRPC streaming RPC
        Ok(rx)
    }
}
