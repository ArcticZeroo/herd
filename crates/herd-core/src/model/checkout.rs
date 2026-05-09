use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Checkout {
    pub id: Uuid,
    pub project_name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub preferred: bool,
    pub max_worktrees: Option<usize>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutHealth {
    Healthy,
    Invalid,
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
