use std::collections::HashMap;

use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use crate::client::DaemonEvent;
use crate::client::DaemonClient;
use herd_core::git_detect::GitWorktree;
use herd_core::model::{Project, Task, TaskId, TaskStatus, Worktree};

use crate::tui::actions::Action;
use super::branch_picker::TaskWizardState;
use super::search::TaskSearchState;

pub struct AppState {
    pub client: DaemonClient,
    pub action_tx: mpsc::UnboundedSender<Action>,
    pub connected: bool,
    pub has_ever_connected: bool,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub worktrees: Vec<Worktree>,
    pub search_results: Vec<Task>,
    pub agent_output: HashMap<TaskId, Vec<String>>,
    pub loading: bool,
    pub attached_task: Option<TaskId>,
    pub notification: Option<Notification>,
    pub terminal_size: (u16, u16),
    pub dashboard: DashboardState,
    pub project_browser: ProjectBrowserState,
    pub task_search: TaskSearchState,
    pub task_wizard: TaskWizardState,
    pub log_viewer: LogState,
    pub unmanaged_sessions: Vec<herd_core::copilot_sessions::CopilotSession>,
    /// Buffer for daemon log entries received via gRPC streaming.
    pub daemon_log_buffer: crate::tui::log_layer::LogBuffer,
}

impl AppState {
    pub fn new(client: DaemonClient, action_tx: mpsc::UnboundedSender<Action>) -> Self {
        Self {
            client,
            action_tx,
            connected: false,
            has_ever_connected: false,
            projects: vec![],
            tasks: vec![],
            worktrees: vec![],
            search_results: vec![],
            agent_output: HashMap::new(),
            loading: true,
            attached_task: None,
            notification: None,
            terminal_size: (80, 24),
            dashboard: DashboardState::default(),
            project_browser: ProjectBrowserState::default(),
            task_search: TaskSearchState::default(),
            task_wizard: TaskWizardState::default(),
            log_viewer: LogState::new(),
            unmanaged_sessions: Vec::new(),
            daemon_log_buffer: crate::tui::log_layer::LogBuffer::new(),
        }
    }

    pub fn apply_daemon_event(&mut self, event: DaemonEvent) {
        match event {
            DaemonEvent::TaskUpdated(task) => {
                if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == task.id) {
                    *existing = task;
                }
            }
            DaemonEvent::TaskCreated(task) => {
                self.tasks.push(task);
            }
            DaemonEvent::TaskRemoved(id) => {
                self.tasks.retain(|t| t.id != id);
            }
            DaemonEvent::AgentOutput { task_id, line } => {
                self.agent_output
                    .entry(task_id)
                    .or_default()
                    .push(line);
            }
            DaemonEvent::Connected => {
                self.connected = true;
            }
            DaemonEvent::Disconnected => {
                self.connected = false;
            }
        }
    }

    pub fn tasks_by_project(&self) -> Vec<(&Project, Vec<&Task>)> {
        self.projects
            .iter()
            .map(|project| {
                let project_tasks: Vec<&Task> = self
                    .tasks
                    .iter()
                    .filter(|t| t.project_id == project.id)
                    .collect();
                (project, project_tasks)
            })
            .filter(|(_, tasks)| !tasks.is_empty())
            .collect()
    }

    pub fn active_task_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| !matches!(t.status, TaskStatus::Done | TaskStatus::Cancelled | TaskStatus::Failed))
            .count()
    }
}

#[derive(Debug, Default)]
pub struct DashboardState {
    pub selected_index: usize,
    pub scroll_offset: usize,
    /// Task pending deletion confirmation. Set by [x], confirmed by [y], cancelled by [n]/[Esc].
    pub confirm_delete: Option<uuid::Uuid>,
}

#[derive(Debug, Default)]
pub struct ProjectBrowserState {
    pub selected_project: usize,
    pub expanded: HashMap<usize, bool>,
    /// Cached git worktrees keyed by project index.
    pub git_worktrees: HashMap<usize, Vec<GitWorktree>>,
}

#[derive(Debug)]
pub struct LogState {
    pub lines: Vec<String>,
    pub scroll_offset: usize,
    pub max_lines: usize,
}

impl LogState {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            scroll_offset: 0,
            max_lines: 1000,
        }
    }

    /// Drain all pending lines from the log buffer into the viewer.
    /// This is the only way to add lines — forces all logging through tracing.
    pub fn drain_from(&mut self, buffer: &crate::tui::log_layer::LogBuffer) {
        for line in buffer.drain() {
            self.lines.push(line);
        }
        if self.lines.len() > self.max_lines {
            let excess = self.lines.len() - self.max_lines;
            self.lines.drain(..excess);
            self.scroll_offset = self.scroll_offset.saturating_sub(excess);
        }
    }

    /// Direct push — test only.
    #[cfg(test)]
    pub fn push_line(&mut self, line: String) {
        self.lines.push(line);
        if self.lines.len() > self.max_lines {
            let excess = self.lines.len() - self.max_lines;
            self.lines.drain(..excess);
            self.scroll_offset = self.scroll_offset.saturating_sub(excess);
        }
    }
}

impl Default for LogState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub message: String,
    pub level: NotificationLevel,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy)]
pub enum NotificationLevel {
    Info,
    Warning,
    Error,
}

impl Notification {
    pub fn info(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
            level: NotificationLevel::Info,
            created_at: Utc::now(),
        }
    }

    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
            level: NotificationLevel::Error,
            created_at: Utc::now(),
        }
    }

    pub fn is_expired(&self) -> bool {
        (Utc::now() - self.created_at).num_seconds() > 5
    }
}
