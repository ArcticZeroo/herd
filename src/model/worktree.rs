use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Lifecycle states a worktree moves through.  Transitions are
/// enforced by `WorktreeManager` — callers never set state directly.
///
/// ```text
///  Creating ──► Ready ──► InUse ──► Done
///                  │                  │
///                  └──► Failed        └──► Cleaning ──► Removed
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeState {
    /// `git worktree add` is running.
    Creating,
    /// Worktree exists on disk; setup commands have not run (or are running).
    SettingUp,
    /// Setup complete; ready for an agent.
    Ready,
    /// An agent is actively running inside this worktree.
    InUse,
    /// The task is finished; worktree awaits cleanup confirmation.
    Done,
    /// Cleanup (branch delete + `git worktree remove`) in progress.
    Cleaning,
    /// Worktree has been fully removed from disk and git.
    Removed,
    /// Something went wrong during creation or setup.
    Failed,
}

/// A git worktree created for a single task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Worktree {
    pub id: Uuid,

    /// The checkout this worktree was created from.
    pub checkout_id: Uuid,

    /// Project name (denormalised for convenience in TUI display).
    pub project_name: String,

    /// Absolute path to the worktree directory on disk.
    pub path: PathBuf,

    /// The branch checked out inside this worktree.
    pub branch: String,

    /// The branch this worktree was created *from* (for display/audit).
    pub base_branch: String,

    pub state: WorktreeState,

    /// UUID of the task using this worktree, if any.
    pub task_id: Option<Uuid>,

    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Worktree {
    pub fn new(
        checkout_id: Uuid,
        project_name: impl Into<String>,
        path: PathBuf,
        branch: impl Into<String>,
        base_branch: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            checkout_id,
            project_name: project_name.into(),
            path,
            branch: branch.into(),
            base_branch: base_branch.into(),
            state: WorktreeState::Creating,
            task_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            WorktreeState::Creating
                | WorktreeState::SettingUp
                | WorktreeState::Ready
                | WorktreeState::InUse
        )
    }
}
