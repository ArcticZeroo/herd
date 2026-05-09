use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{HerdError, ProjectError};
use crate::model::checkout::{Checkout, CheckoutHealth};
use crate::model::project::Project;
use crate::model::task::Task;
use crate::model::worktree::Worktree;

/// Persistent state for the entire herd daemon.
///
/// Serialised to JSON so that UUIDs, enums, and timestamps survive
/// round-trips without lossy coercions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Registry {
    /// Projects keyed by name (the unique slug).
    pub projects: HashMap<String, Project>,

    /// Checkouts keyed by UUID.
    pub checkouts: HashMap<Uuid, Checkout>,

    /// Worktrees keyed by UUID.
    pub worktrees: HashMap<Uuid, Worktree>,

    /// Tasks keyed by UUID.
    pub tasks: HashMap<Uuid, Task>,
}

impl Registry {
    // ─── Persistence ────────────────────────────────────────────

    pub fn state_path() -> PathBuf {
        directories::ProjectDirs::from("", "", "herd")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".local/share/herd"))
            .join("state.json")
    }

    pub fn load(path: &Path) -> Result<Self, HerdError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path).map_err(|e| {
            crate::error::ConfigError::Io(e)
        })?;
        let reg: Self = serde_json::from_str(&raw).map_err(|e| {
            crate::error::ConfigError::Parse {
                reason: e.to_string(),
            }
        })?;
        Ok(reg)
    }

    pub fn save(&self, path: &Path) -> Result<(), HerdError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(crate::error::ConfigError::Io)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| {
            crate::error::ConfigError::Parse {
                reason: e.to_string(),
            }
        })?;
        std::fs::write(path, json).map_err(crate::error::ConfigError::Io)?;
        Ok(())
    }

    // ─── Project CRUD ───────────────────────────────────────────

    pub fn register_project(&mut self, project: Project) -> Result<(), HerdError> {
        if self.projects.contains_key(&project.name) {
            return Err(ProjectError::AlreadyExists {
                name: project.name,
            }
            .into());
        }
        self.projects.insert(project.name.clone(), project);
        Ok(())
    }

    pub fn get_project(&self, name: &str) -> Result<&Project, HerdError> {
        self.projects
            .get(name)
            .ok_or_else(|| ProjectError::NotFound { name: name.into() }.into())
    }

    pub fn get_project_mut(&mut self, name: &str) -> Result<&mut Project, HerdError> {
        self.projects
            .get_mut(name)
            .ok_or_else(|| ProjectError::NotFound { name: name.into() }.into())
    }

    // ─── Checkout management ────────────────────────────────────

    /// Add a checkout for a project.  Returns the checkout UUID.
    pub fn add_checkout(
        &mut self,
        project_name: &str,
        path: PathBuf,
    ) -> Result<Uuid, HerdError> {
        // Ensure project exists.
        let _proj = self.get_project(project_name)?;

        let checkout = Checkout::new(project_name, path);
        let id = checkout.id;
        self.checkouts.insert(id, checkout);

        // Link to project.
        let proj = self.get_project_mut(project_name)?;
        proj.checkout_ids.push(id);
        proj.updated_at = Utc::now();

        Ok(id)
    }

    /// Return all checkouts for a project.
    pub fn checkouts_for_project(&self, project_name: &str) -> Vec<&Checkout> {
        let proj = match self.projects.get(project_name) {
            Some(p) => p,
            None => return Vec::new(),
        };
        proj.checkout_ids
            .iter()
            .filter_map(|id| self.checkouts.get(id))
            .collect()
    }

    /// Count active (non-removed, non-failed) worktrees in a checkout.
    pub fn active_worktree_count(&self, checkout_id: Uuid) -> usize {
        self.worktrees
            .values()
            .filter(|w| w.checkout_id == checkout_id && w.is_active())
            .count()
    }

    /// Check health of a checkout (does the path exist, is it a git repo?).
    pub fn checkout_health(&self, checkout_id: Uuid) -> CheckoutHealth {
        match self.checkouts.get(&checkout_id) {
            None => CheckoutHealth::Missing,
            Some(c) => {
                if !c.path.exists() {
                    CheckoutHealth::Missing
                } else if c.path.join(".git").exists() {
                    CheckoutHealth::Healthy
                } else {
                    CheckoutHealth::Invalid
                }
            }
        }
    }

    // ─── Worktree bookkeeping ───────────────────────────────────

    pub fn register_worktree(&mut self, worktree: Worktree) {
        self.worktrees.insert(worktree.id, worktree);
    }

    pub fn get_worktree(&self, id: Uuid) -> Option<&Worktree> {
        self.worktrees.get(&id)
    }

    pub fn get_worktree_mut(&mut self, id: Uuid) -> Option<&mut Worktree> {
        self.worktrees.get_mut(&id)
    }

    // ─── Task bookkeeping ───────────────────────────────────────

    pub fn register_task(&mut self, task: Task) {
        self.tasks.insert(task.id, task);
    }

    pub fn get_task(&self, id: Uuid) -> Option<&Task> {
        self.tasks.get(&id)
    }

    pub fn get_task_mut(&mut self, id: Uuid) -> Option<&mut Task> {
        self.tasks.get_mut(&id)
    }

    pub fn tasks_for_project(&self, project_name: &str) -> Vec<&Task> {
        let proj = match self.projects.get(project_name) {
            Some(p) => p,
            None => return Vec::new(),
        };
        self.tasks
            .values()
            .filter(|t| t.project_id == proj.id)
            .collect()
    }
}
