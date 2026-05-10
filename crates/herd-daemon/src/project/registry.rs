use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use herd_core::error::{HerdError, ProjectError};
use herd_core::model::git_root::{GitRoot, GitRootHealth};
use herd_core::model::project::Project;
use herd_core::model::task::Task;
use herd_core::model::worktree::Worktree;

/// Persistent state for the entire herd daemon.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Registry {
    pub projects: HashMap<String, Project>,
    pub git_roots: HashMap<Uuid, GitRoot>,
    pub worktrees: HashMap<Uuid, Worktree>,
    pub tasks: HashMap<Uuid, Task>,
}

impl Registry {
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
            herd_core::error::ConfigError::Io(e)
        })?;
        let reg: Self = serde_json::from_str(&raw).map_err(|e| {
            herd_core::error::ConfigError::Parse {
                reason: e.to_string(),
            }
        })?;
        Ok(reg)
    }

    pub fn save(&self, path: &Path) -> Result<(), HerdError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(herd_core::error::ConfigError::Io)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| {
            herd_core::error::ConfigError::Parse {
                reason: e.to_string(),
            }
        })?;
        std::fs::write(path, json).map_err(herd_core::error::ConfigError::Io)?;
        Ok(())
    }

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

    pub fn add_git_root(
        &mut self,
        project_name: &str,
        path: PathBuf,
    ) -> Result<Uuid, HerdError> {
        let _proj = self.get_project(project_name)?;

        let git_root = GitRoot::new(project_name, path);
        let id = git_root.id;
        self.git_roots.insert(id, git_root);

        let proj = self.get_project_mut(project_name)?;
        proj.git_root_ids.push(id);
        proj.updated_at = Utc::now();

        Ok(id)
    }

    pub fn git_roots_for_project(&self, project_name: &str) -> Vec<&GitRoot> {
        let proj = match self.projects.get(project_name) {
            Some(p) => p,
            None => return Vec::new(),
        };
        proj.git_root_ids
            .iter()
            .filter_map(|id| self.git_roots.get(id))
            .collect()
    }

    pub fn active_worktree_count(&self, git_root_id: Uuid) -> usize {
        self.worktrees
            .values()
            .filter(|w| w.git_root_id == git_root_id && w.is_active())
            .count()
    }

    pub fn git_root_health(&self, git_root_id: Uuid) -> GitRootHealth {
        match self.git_roots.get(&git_root_id) {
            None => GitRootHealth::Missing,
            Some(c) => {
                if !c.path.exists() {
                    GitRootHealth::Missing
                } else if c.path.join(".git").exists() {
                    GitRootHealth::Healthy
                } else {
                    GitRootHealth::Invalid
                }
            }
        }
    }

    pub fn register_worktree(&mut self, worktree: Worktree) {
        self.worktrees.insert(worktree.id, worktree);
    }

    pub fn get_worktree(&self, id: Uuid) -> Option<&Worktree> {
        self.worktrees.get(&id)
    }

    pub fn get_worktree_mut(&mut self, id: Uuid) -> Option<&mut Worktree> {
        self.worktrees.get_mut(&id)
    }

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
