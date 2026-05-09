use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A *checkout* is a single local clone of a project's repository.
///
/// Users may have the same repo cloned in several locations (e.g. one
/// on an SSD for fast builds, one on a network drive for backups).
/// The tool tracks every checkout so it can choose the best one when
/// creating a new worktree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Checkout {
    pub id: Uuid,

    /// Which project this checkout belongs to.
    pub project_name: String,

    /// Absolute path to the clone's root (the directory that contains `.git`).
    pub path: PathBuf,

    /// Whether this is the "preferred" checkout for new worktrees.
    /// At most one checkout per project should be preferred.
    #[serde(default)]
    pub preferred: bool,

    /// Maximum concurrent worktrees allowed *in this checkout*.
    /// Useful to cap I/O on slower disks.  `None` = no limit.
    pub max_worktrees: Option<usize>,

    pub created_at: DateTime<Utc>,
}

/// Health status of a checkout as observed at runtime.
/// Not persisted — recomputed on access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutHealth {
    /// Path exists and is a valid git repo.
    Healthy,
    /// Path exists but `.git` is missing or corrupt.
    Invalid,
    /// Path does not exist on disk (drive unmounted, deleted, etc.).
    Missing,
}

impl Checkout {
    pub fn new(project_name: impl Into<String>, path: PathBuf) -> Self {
        Self {
            id: Uuid::new_v4(),
            project_name: project_name.into(),
            path,
            preferred: false,
            max_worktrees: None,
            created_at: Utc::now(),
        }
    }
}
