use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ProjectId;

pub type TaskId = Uuid;

/// How a task's worktree should be created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskCreationMode {
    /// Create a new branch from `base_branch` (or the project default).
    NewBranch { base_branch: Option<String> },
    /// Check out an already-existing local or remote branch.
    ExistingBranch { branch: String },
    /// Check out a specific commit in detached-HEAD mode.
    CommitCheckout { commit: String },
}

impl Default for TaskCreationMode {
    fn default() -> Self {
        Self::NewBranch { base_branch: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    Pending,
    Provisioning,
    Active,
    Paused,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    Running,
    Idle,
    Exited { code: Option<i32> },
    NotStarted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub name: String,
    pub description: Option<String>,
    pub branch: String,
    pub source_branch: Option<String>,
    pub worktree_id: Option<Uuid>,
    pub agent_pid: Option<u32>,
    pub status: TaskStatus,
    pub agent_status: AgentStatus,
    pub initial_prompt: Option<String>,
    pub agent_session_id: Option<String>,
    /// Which agent type is running (e.g. "copilot", "claude"). Determines
    /// resumption strategy, session-ID detection patterns, and stop semantics.
    pub agent_type: Option<String>,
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
            initial_prompt: None,
            agent_session_id: None,
            agent_type: None,
            created_at: now,
            updated_at: now,
        }
    }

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
