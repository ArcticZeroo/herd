use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type ProjectId = Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub remote_url: Option<String>,
    #[serde(default = "default_main_branch")]
    pub main_branch: String,
    #[serde(default)]
    pub setup_commands: Vec<String>,
    #[serde(default = "default_agent_command")]
    pub agent_command: Vec<String>,
    pub working_dir: Option<PathBuf>,
    #[serde(default)]
    pub admin_required: bool,
    pub max_worktrees: Option<usize>,
    #[serde(default)]
    pub git_root_ids: Vec<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn default_main_branch() -> String {
    "main".to_string()
}

fn default_agent_command() -> Vec<String> {
    vec!["copilot".to_string()]
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            remote_url: None,
            main_branch: default_main_branch(),
            setup_commands: Vec::new(),
            agent_command: default_agent_command(),
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            git_root_ids: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }
}
