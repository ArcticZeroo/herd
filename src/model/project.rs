use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type ProjectId = Uuid;

/// A registered project — a logical entity that maps to a single
/// remote git repository.  A project owns zero or more *checkouts*
/// (local clones) and carries configuration that governs how
/// worktrees and agents behave.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,

    /// Human-readable slug used in CLI commands & TUI.  Must be unique.
    /// e.g. "ms-dining", "hxcore"
    pub name: String,

    /// Optional remote URL for auto-cloning.
    /// e.g. "git@github.com:user/repo.git"
    pub remote_url: Option<String>,

    /// The branch that worktrees are created *from* by default.
    /// Defaults to "main" but can be "master", "official/hxcore", etc.
    #[serde(default = "default_main_branch")]
    pub main_branch: String,

    /// Shell commands run inside a fresh worktree *after* creation,
    /// before the agent starts.  Executed sequentially via `sh -c`.
    /// e.g. ["npm install", "npx prisma generate"]
    #[serde(default)]
    pub setup_commands: Vec<String>,

    /// The command (+ args) used to launch the AI agent.
    /// Defaults to `["copilot"]`.
    #[serde(default = "default_agent_command")]
    pub agent_command: Vec<String>,

    /// Relative path inside the repo where the agent's cwd should be
    /// set.  Useful for monorepos where the interesting code lives in
    /// a subdirectory.  `None` means repo root.
    pub working_dir: Option<PathBuf>,

    /// Whether the agent needs elevated / admin privileges.
    #[serde(default)]
    pub admin_required: bool,

    /// Maximum number of concurrent worktrees across all checkouts.
    /// `None` means unlimited.
    pub max_worktrees: Option<usize>,

    /// IDs of all checkouts associated with this project.
    #[serde(default)]
    pub checkout_ids: Vec<Uuid>,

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
            checkout_ids: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }
}
