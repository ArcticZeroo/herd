use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ProjectId;

pub type TaskId = Uuid;

/// High-level lifecycle of a task.
///
/// ```text
///  Pending ──► Provisioning ──► Active ──► Done
///                                  │         │
///                                  ├► Paused  │
///                                  └► Failed ◄┘
///                                      ▲
///                                Cancelled
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    /// Task created; waiting for worktree provisioning.
    Pending,
    /// Worktree is being created and set up.
    Provisioning,
    /// Agent is running (or ready to run).
    Active,
    /// User paused the agent.
    Paused,
    /// Agent exited successfully / user marked done.
    Done,
    /// Agent or setup failed.
    Failed,
    /// User explicitly cancelled.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    /// Agent process is running.
    Running,
    /// Agent is idle / waiting for input.
    Idle,
    /// Agent process has exited.
    Exited { code: Option<i32> },
    /// Agent has not been started yet.
    NotStarted,
}

/// A task is the unit of work the user cares about: "fix bug X in
/// project Y".  It owns exactly one worktree and one agent process.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,

    /// Project this task targets.
    pub project_id: ProjectId,

    /// Human-readable label, e.g. the issue title.
    pub name: String,

    /// Optional longer description.
    pub description: Option<String>,

    /// The branch name created for this task's worktree.
    pub branch: String,

    /// Optional: start from a specific branch instead of the project's
    /// main branch.
    pub source_branch: Option<String>,

    /// The worktree allocated to this task.
    pub worktree_id: Option<Uuid>,

    /// PID of the agent process (while running).
    pub agent_pid: Option<u32>,

    pub status: TaskStatus,
    pub agent_status: AgentStatus,

    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Task {
    pub fn new(
        name: impl Into<String>,
        project_id: ProjectId,
        branch: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            project_id,
            name: name.into(),
            description: None,
            branch: branch.into(),
            source_branch: None,
            worktree_id: None,
            agent_pid: None,
            status: TaskStatus::Pending,
            agent_status: AgentStatus::NotStarted,
            created_at: now,
            updated_at: now,
        }
    }

    /// Human-readable time since last activity (e.g. "2m ago", "1h ago").
    pub fn time_since_activity(&self) -> String {
        let elapsed = Utc::now() - self.updated_at;
        if elapsed.num_seconds() < 60 {
            format!("{}s ago", elapsed.num_seconds())
        } else if elapsed.num_minutes() < 60 {
            format!("{}m ago", elapsed.num_minutes())
        } else if elapsed.num_hours() < 24 {
            format!("{}h ago", elapsed.num_hours())
        } else {
            format!("{}d ago", elapsed.num_days())
        }
    }
}
