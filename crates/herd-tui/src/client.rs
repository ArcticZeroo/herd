//! gRPC client wrapper for communicating with the herd daemon.

use anyhow::Result;
use chrono::{DateTime, TimeZone, Utc};
use uuid::Uuid;

use herd_core::model::{AgentStatus, Project, ProjectId, Task, TaskId, TaskStatus};
use herd_proto::{
    project_service_client::ProjectServiceClient,
    task_service_client::TaskServiceClient,
    agent_service_client::AgentServiceClient,
    daemon_service_client::DaemonServiceClient,
};

/// Configuration for connecting to the daemon.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub endpoint: String,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:50051".to_string(),
        }
    }
}

/// Client handle to the herd daemon.
#[derive(Debug, Clone)]
pub struct DaemonClient {
    _config: DaemonConfig,
    project_client: Option<ProjectServiceClient<tonic::transport::Channel>>,
    task_client: Option<TaskServiceClient<tonic::transport::Channel>>,
    agent_client: Option<AgentServiceClient<tonic::transport::Channel>>,
    daemon_client: Option<DaemonServiceClient<tonic::transport::Channel>>,
}

impl DaemonClient {
    /// Create a stub client for testing (no real connection).
    #[cfg(test)]
    pub fn stub(config: DaemonConfig) -> Self {
        Self {
            _config: config,
            project_client: None,
            task_client: None,
            agent_client: None,
            daemon_client: None,
        }
    }

    pub async fn connect(config: DaemonConfig) -> Result<Self> {
        let channel = tonic::transport::Channel::from_shared(config.endpoint.clone())?
            .connect_timeout(std::time::Duration::from_secs(2))
            .timeout(std::time::Duration::from_secs(5))
            .connect_lazy();

        let project_client = ProjectServiceClient::new(channel.clone());
        let task_client = TaskServiceClient::new(channel.clone());
        let agent_client = AgentServiceClient::new(channel.clone());
        let daemon_client = DaemonServiceClient::new(channel);

        Ok(Self {
            _config: config,
            project_client: Some(project_client),
            task_client: Some(task_client),
            agent_client: Some(agent_client),
            daemon_client: Some(daemon_client),
        })
    }

    /// Get the daemon endpoint URL.
    pub fn endpoint(&self) -> &str {
        &self._config.endpoint
    }

    pub async fn list_projects(&self) -> Result<Vec<Project>> {
        let mut client = self
            .project_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let resp = client
            .list_projects(herd_proto::ListProjectsRequest {})
            .await?;

        Ok(resp
            .into_inner()
            .projects
            .into_iter()
            .map(proto_project_to_core)
            .collect())
    }

    pub async fn list_tasks(&self, project_id: Option<ProjectId>) -> Result<Vec<Task>> {
        let mut client = self
            .task_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let resp = client
            .list_tasks(herd_proto::ListTasksRequest {
                project_id: project_id.map(|id| id.to_string()),
                statuses: vec![],
            })
            .await?;

        Ok(resp
            .into_inner()
            .tasks
            .into_iter()
            .map(proto_task_to_core)
            .collect())
    }

    pub async fn get_task(&self, id: TaskId) -> Result<Option<Task>> {
        let mut client = self
            .task_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        match client
            .get_task(herd_proto::GetTaskRequest {
                id: id.to_string(),
            })
            .await
        {
            Ok(resp) => Ok(Some(proto_task_to_core(resp.into_inner()))),
            Err(status) if status.code() == tonic::Code::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn search_tasks(&self, query: &str) -> Result<Vec<Task>> {
        let mut client = self
            .task_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let resp = client
            .search_tasks(herd_proto::SearchTasksRequest {
                query: query.to_string(),
                project_id: None,
                limit: 50,
            })
            .await?;

        Ok(resp
            .into_inner()
            .tasks
            .into_iter()
            .map(proto_task_to_core)
            .collect())
    }

    /// Start streaming agent output via the AttachToAgent gRPC stream.
    /// Returns scrollback lines and a receiver for live output chunks.
    pub async fn attach_agent_stream(
        &self,
        task_id: TaskId,
    ) -> Result<(Vec<u8>, tonic::Streaming<herd_proto::AgentOutput>)> {
        use herd_proto::agent_input::Payload as InputPayload;
        use herd_proto::agent_output::Payload as OutputPayload;
        use herd_proto::{AgentInput, AttachRequest};

        let mut client = self
            .agent_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let (tx, rx) = tokio::sync::mpsc::channel::<AgentInput>(64);
        let rx_stream = tokio_stream::wrappers::ReceiverStream::new(rx);

        // Send initial attach request
        tx.send(AgentInput {
            payload: Some(InputPayload::Attach(AttachRequest {
                agent_id: task_id.to_string(),
                cols: 120,
                rows: 40,
            })),
        })
        .await
        .map_err(|e| anyhow::anyhow!("send attach request: {e}"))?;

        let response = client
            .attach_to_agent(tonic::Request::new(rx_stream))
            .await
            .map_err(|e| anyhow::anyhow!("AttachToAgent RPC: {e}"))?;

        let mut stream = response.into_inner();

        // Read initial scrollback
        let scrollback = match stream.message().await? {
            Some(msg) => match msg.payload {
                Some(OutputPayload::Attached(resp)) => resp.scrollback.to_vec(),
                _ => vec![],
            },
            None => vec![],
        };

        Ok((scrollback, stream))
    }

    pub async fn create_task(&self, req: CreateTaskRequest) -> Result<Task> {
        let mut client = self
            .task_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let agent_config = req.agent_command.map(|cmd| herd_proto::AgentConfig {
            command: cmd,
            args: vec![],
            env: Default::default(),
            restart_policy: None,
            elevated: false,
            auto_start: true,
        });

        let resp = client
            .create_task(herd_proto::CreateTaskRequest {
                project_id: req.project_id.to_string(),
                title: req.name,
                description: req.description.unwrap_or_default(),
                branch: req.branch,
                agent_config,
                worktree_path: req.worktree_path.unwrap_or_default(),
                agent_session_id: req.agent_session_id.unwrap_or_default(),
            })
            .await?;

        Ok(proto_task_to_core(resp.into_inner()))
    }

    pub async fn set_task_status(&self, id: TaskId, status: TaskStatus) -> Result<Task> {
        let mut client = self
            .task_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let id_str = id.to_string();
        let proto_task = match status {
            TaskStatus::Active => {
                client
                    .start_task(herd_proto::StartTaskRequest { id: id_str })
                    .await?
                    .into_inner()
            }
            TaskStatus::Paused => {
                client
                    .pause_task(herd_proto::PauseTaskRequest { id: id_str })
                    .await?
                    .into_inner()
            }
            TaskStatus::Done => {
                client
                    .complete_task(herd_proto::CompleteTaskRequest { id: id_str })
                    .await?
                    .into_inner()
            }
            _ => {
                anyhow::bail!("unsupported status transition to {:?}", status);
            }
        };

        Ok(proto_task_to_core(proto_task))
    }

    pub async fn delete_task(&self, id: TaskId) -> Result<()> {
        let mut client = self
            .task_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        client
            .delete_task(herd_proto::DeleteTaskRequest {
                id: id.to_string(),
                force: false,
            })
            .await?;

        Ok(())
    }

    pub async fn register_project(&self, name: String, path: String) -> Result<Project> {
        let mut client = self
            .project_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let resp = client
            .create_project(herd_proto::CreateProjectRequest {
                name,
                repo_path: path,
                description: String::new(),
                remote_url: String::new(),
                git_roots: vec![],
                main_branch: String::new(),
            })
            .await?;

        Ok(proto_project_to_core(resp.into_inner()))
    }

    pub async fn add_git_root(&self, project_id: ProjectId, path: String) -> Result<Project> {
        let mut client = self
            .project_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let resp = client
            .add_git_root(herd_proto::AddGitRootRequest {
                project_id: project_id.to_string(),
                git_root_path: path,
            })
            .await?;

        Ok(proto_project_to_core(resp.into_inner()))
    }

    pub async fn open_agent_terminal(&self, _task_id: TaskId) -> Result<()> {
        // Opening a terminal is a local operation, not a gRPC call.
        Ok(())
    }

    /// Subscribe to the daemon's log stream. Returns a tonic streaming response.
    pub async fn stream_daemon_logs(
        &self,
    ) -> Result<tonic::Streaming<herd_proto::LogEntry>> {
        let mut client = self
            .daemon_client
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not connected"))?;

        let resp = client
            .stream_logs(herd_proto::StreamLogsRequest {
                min_level: "DEBUG".to_string(),
            })
            .await
            .map_err(|e| anyhow::anyhow!("StreamLogs RPC: {e}"))?;

        Ok(resp.into_inner())
    }
}

// ── Proto → Core conversions ──────────────────────────────────────

fn proto_timestamp_to_datetime(ts: Option<prost_types::Timestamp>) -> DateTime<Utc> {
    ts.and_then(|t| Utc.timestamp_opt(t.seconds, t.nanos as u32).single())
        .unwrap_or_else(Utc::now)
}

fn parse_uuid_or_new(s: &str) -> Uuid {
    Uuid::parse_str(s).unwrap_or_else(|_| Uuid::new_v4())
}

fn proto_task_status_to_core(proto: i32) -> TaskStatus {
    match proto {
        1 => TaskStatus::Pending,
        2 => TaskStatus::Active,
        3 => TaskStatus::Paused,
        4 => TaskStatus::Done,
        5 => TaskStatus::Failed,
        _ => TaskStatus::Pending,
    }
}

fn proto_agent_to_core(agent: Option<herd_proto::AgentStatus>) -> AgentStatus {
    match agent {
        None => AgentStatus::NotStarted,
        Some(a) => match a.process_status {
            2 => AgentStatus::Running,
            3 | 5 => AgentStatus::Exited { code: a.exit_code },
            4 => AgentStatus::Exited { code: a.exit_code },
            _ => AgentStatus::Idle,
        },
    }
}

fn proto_task_to_core(t: herd_proto::Task) -> Task {
    Task {
        id: parse_uuid_or_new(&t.id),
        project_id: parse_uuid_or_new(&t.project_id),
        name: t.title,
        description: if t.description.is_empty() {
            None
        } else {
            Some(t.description)
        },
        branch: t.branch,
        source_branch: None,
        worktree_id: None,
        worktree_path: if t.worktree_path.is_empty() {
            None
        } else {
            Some(t.worktree_path)
        },
        agent_pid: t.agent.as_ref().and_then(|a| {
            if a.pid > 0 {
                Some(a.pid)
            } else {
                None
            }
        }),
        status: proto_task_status_to_core(t.status),
        agent_status: proto_agent_to_core(t.agent),
        initial_prompt: None,
        agent_session_id: if t.agent_session_id.is_empty() {
            None
        } else {
            Some(t.agent_session_id)
        },
        agent_type: None,
        status_message: if t.status_message.is_empty() {
            None
        } else {
            Some(t.status_message)
        },
        created_at: proto_timestamp_to_datetime(t.created_at),
        updated_at: proto_timestamp_to_datetime(t.updated_at),
    }
}

fn proto_project_to_core(p: herd_proto::Project) -> Project {
    Project {
        id: parse_uuid_or_new(&p.id),
        name: p.name,
        remote_url: if p.remote_url.is_empty() {
            if p.repo_path.is_empty() { None } else { Some(p.repo_path.clone()) }
        } else {
            Some(p.remote_url)
        },
        main_branch: if p.main_branch.is_empty() {
            "main".to_string()
        } else {
            p.main_branch
        },
        setup_commands: Vec::new(),
        agent_command: vec!["copilot".to_string()],
        working_dir: if p.repo_path.is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(&p.repo_path))
        },
        admin_required: false,
        max_worktrees: None,
        git_root_ids: Vec::new(),
        created_at: proto_timestamp_to_datetime(p.created_at),
        updated_at: proto_timestamp_to_datetime(p.updated_at),
    }
}

// ── Public types ──────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct CreateTaskRequest {
    pub project_id: ProjectId,
    pub name: String,
    pub description: Option<String>,
    pub branch: String,
    pub agent_command: Option<String>,
    pub worktree_path: Option<String>,
    pub agent_session_id: Option<String>,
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
