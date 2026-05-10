use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeState {
    Creating,
    SettingUp,
    Ready,
    InUse,
    Done,
    Cleaning,
    Removed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Worktree {
    pub id: Uuid,
    pub git_root_id: Uuid,
    pub project_name: String,
    pub path: PathBuf,
    pub branch: String,
    pub base_branch: String,
    pub state: WorktreeState,
    pub task_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Worktree {
    pub fn new(
        git_root_id: Uuid,
        project_name: impl Into<String>,
        path: PathBuf,
        branch: impl Into<String>,
        base_branch: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            git_root_id,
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
