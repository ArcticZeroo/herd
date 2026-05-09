//! gRPC client wrapper for communicating with the herd daemon.

use anyhow::Result;

use herd_core::model::{Project, ProjectId, Task, TaskId, TaskStatus};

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

/// Client handle to the herd daemon.
#[derive(Debug, Clone)]
pub struct DaemonClient {
    _config: DaemonConfig,
}

impl DaemonClient {
    pub async fn connect(config: DaemonConfig) -> Result<Self> {
        Ok(Self { _config: config })
    }

    pub async fn list_projects(&self) -> Result<Vec<Project>> {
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

pub type EventStream = tokio::sync::mpsc::UnboundedReceiver<DaemonEvent>;

impl DaemonClient {
    pub async fn subscribe_events(&self) -> Result<EventStream> {
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        Ok(rx)
    }
}
