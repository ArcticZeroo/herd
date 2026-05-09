//! Centralized application state.
//!
//! The TUI state is a projection of daemon state. It is updated either:
//! - **Pull**: action handlers fetch data and write results here.
//! - **Push**: daemon event stream writes incremental updates.
//!
//! Views only read from `AppState`; they never mutate it directly.
//! Mutations go through the `Action` pipeline.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use crate::daemon::client::DaemonEvent;
use crate::daemon::DaemonClient;
use crate::model::{Project, Task, TaskId, TaskStatus, Worktree};

use crate::tui::actions::Action;

/// Top-level application state shared (read-only) with all views.
pub struct AppState {
    // ── Daemon connection ───────────────────────────────────────
    pub client: DaemonClient,
    pub action_tx: mpsc::UnboundedSender<Action>,
    pub connected: bool,

    // ── Cached data ─────────────────────────────────────────────
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub worktrees: Vec<Worktree>,
    pub search_results: Vec<Task>,
    pub agent_output: HashMap<TaskId, Vec<String>>,

    // ── UI state (view-independent) ─────────────────────────────
    pub loading: bool,
    pub attached_task: Option<TaskId>,
    pub notification: Option<Notification>,
    pub terminal_size: (u16, u16),

    // ── Per-view ephemeral state ────────────────────────────────
    pub dashboard: DashboardState,
    pub project_browser: ProjectBrowserState,
    pub task_search: TaskSearchState,
    pub task_wizard: TaskWizardState,
}

impl AppState {
    pub fn new(client: DaemonClient, action_tx: mpsc::UnboundedSender<Action>) -> Self {
        Self {
            client,
            action_tx,
            connected: false,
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
        }
    }

    /// Apply a real-time daemon event to keep cached data fresh.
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

    /// Group tasks by project for the dashboard view.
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

    /// Active (non-done) task count for the status bar.
    pub fn active_task_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| !matches!(t.status, TaskStatus::Done | TaskStatus::Cancelled | TaskStatus::Failed))
            .count()
    }
}

// ── Per-view state ──────────────────────────────────────────────────────

#[derive(Debug, Default)]
pub struct DashboardState {
    pub selected_index: usize,
    pub scroll_offset: usize,
}

#[derive(Debug, Default)]
pub struct ProjectBrowserState {
    pub selected_project: usize,
    pub expanded: HashMap<usize, bool>,
}

#[derive(Debug, Default)]
pub struct TaskSearchState {
    pub query: String,
    pub cursor_pos: usize,
    pub selected_index: usize,
}

#[derive(Debug, Default)]
pub struct TaskWizardState {
    pub step: WizardStep,
    pub project_query: String,
    pub selected_project: Option<usize>,
    pub branch_name: String,
    pub task_name: String,
    pub description: String,
    pub agent_command: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WizardStep {
    #[default]
    SelectProject,
    ConfigureBranch,
    TaskDetails,
    Confirm,
}

impl WizardStep {
    pub fn next(self) -> Option<Self> {
        match self {
            Self::SelectProject => Some(Self::ConfigureBranch),
            Self::ConfigureBranch => Some(Self::TaskDetails),
            Self::TaskDetails => Some(Self::Confirm),
            Self::Confirm => None,
        }
    }

    pub fn prev(self) -> Option<Self> {
        match self {
            Self::SelectProject => None,
            Self::ConfigureBranch => Some(Self::SelectProject),
            Self::TaskDetails => Some(Self::ConfigureBranch),
            Self::Confirm => Some(Self::TaskDetails),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::SelectProject => "Select Project",
            Self::ConfigureBranch => "Configure Branch",
            Self::TaskDetails => "Task Details",
            Self::Confirm => "Confirm & Create",
        }
    }
}

// ── Notifications ──────────────────────────────────────────────────────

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
