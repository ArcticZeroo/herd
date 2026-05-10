use std::collections::HashMap;

use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use crate::client::DaemonEvent;
use crate::client::DaemonClient;
use herd_core::git_detect::GitWorktree;
use herd_core::model::{Project, Task, TaskId, TaskStatus, Worktree};

use crate::tui::actions::Action;

pub struct AppState {
    pub client: DaemonClient,
    pub action_tx: mpsc::UnboundedSender<Action>,
    pub connected: bool,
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
            log_viewer: LogState::new(),
            unmanaged_sessions: Vec::new(),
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
}

#[derive(Debug, Default)]
pub struct ProjectBrowserState {
    pub selected_project: usize,
    pub expanded: HashMap<usize, bool>,
    /// Cached git worktrees keyed by project index.
    pub git_worktrees: HashMap<usize, Vec<GitWorktree>>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SearchFilter {
    #[default]
    All,
    Mine,
    Discovered,
}

impl SearchFilter {
    pub fn next(self) -> Self {
        match self {
            SearchFilter::All => SearchFilter::Mine,
            SearchFilter::Mine => SearchFilter::Discovered,
            SearchFilter::Discovered => SearchFilter::All,
        }
    }
}

#[derive(Debug, Default)]
pub struct TaskSearchState {
    pub query: String,
    pub cursor_pos: usize,
    pub selected_index: usize,
    pub filter: SearchFilter,
}

#[derive(Debug, Default)]
pub struct TaskWizardState {
    pub step: WizardStep,
    pub selected_project: Option<usize>,
    pub branch_name: String,
    pub initial_prompt: String,
    /// Branch picker state (populated async after project selection).
    pub branch_picker: BranchPickerState,
    /// When true, an existing worktree will be reused (no creation needed).
    pub using_existing_worktree: bool,
}

/// State for the fzf-style branch picker.
#[derive(Debug, Default)]
pub struct BranchPickerState {
    /// All known branches (populated async).
    pub all_branches: Vec<herd_core::git_detect::BranchInfo>,
    /// True while the background fetch is in progress.
    pub loading: bool,
    /// Filtered view indices into `all_branches`.
    pub filtered_indices: Vec<usize>,
    /// Selected index within `filtered_indices`.
    pub selected: usize,
    /// The text the user has typed (doubles as filter and new-branch name).
    pub input: String,
}

impl BranchPickerState {
    pub fn refilter(&mut self) {
        let query = self.input.to_lowercase();
        if query.is_empty() {
            self.filtered_indices = (0..self.all_branches.len()).collect();
        } else {
            self.filtered_indices = self
                .all_branches
                .iter()
                .enumerate()
                .filter(|(_, b)| b.name.to_lowercase().contains(&query))
                .map(|(i, _)| i)
                .collect();
        }
        // When input is non-empty, row 0 = "create", so reset to 0 (the create option).
        // When input is empty, clamp to list bounds.
        if !self.input.trim().is_empty() {
            self.selected = 0;
        } else if self.filtered_indices.is_empty() {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(self.filtered_indices.len() - 1);
        }
    }

    /// Total number of rows (create row + filtered branches).
    pub fn total_rows(&self) -> usize {
        let has_create = !self.input.trim().is_empty();
        let base = self.filtered_indices.len();
        if has_create { 1 + base } else { base }
    }

    pub fn input_matches_existing(&self) -> bool {
        let q = self.input.trim();
        if q.is_empty() {
            return false;
        }
        self.all_branches.iter().any(|b| b.name == q)
    }

    pub fn selected_branch(&self) -> Option<&herd_core::git_detect::BranchInfo> {
        self.filtered_indices
            .get(self.selected)
            .and_then(|&idx| self.all_branches.get(idx))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WizardStep {
    #[default]
    SelectProject,
    BranchPicker,
    InitialPrompt,
}

impl WizardStep {
    pub fn next(self) -> Option<Self> {
        match self {
            Self::SelectProject => Some(Self::BranchPicker),
            Self::BranchPicker => Some(Self::InitialPrompt),
            Self::InitialPrompt => None,
        }
    }

    pub fn prev(self) -> Option<Self> {
        match self {
            Self::SelectProject => None,
            Self::BranchPicker => Some(Self::SelectProject),
            Self::InitialPrompt => Some(Self::BranchPicker),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::SelectProject => "Select Project",
            Self::BranchPicker => "Branch",
            Self::InitialPrompt => "Initial Prompt",
        }
    }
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
