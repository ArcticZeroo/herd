use std::path::PathBuf;
use std::process::Stdio;

use chrono::Utc;
use tokio::process::Command;
use tracing::{error, info, warn};
use uuid::Uuid;

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::{HerdError, WorktreeError};
use herd_core::model::task::{Task, TaskStatus};
use herd_core::model::worktree::{Worktree, WorktreeState};
use crate::project::Registry;
use crate::worktree::git::Git;
use crate::worktree::selector::{CheckoutSelector, DefaultCheckoutSelector};

/// Orchestrates the full worktree lifecycle.
pub struct WorktreeManager {
    selector: Box<dyn CheckoutSelector>,
}

impl Default for WorktreeManager {
    fn default() -> Self {
        Self {
            selector: Box::new(DefaultCheckoutSelector),
        }
    }
}

impl WorktreeManager {
    pub fn new(selector: Box<dyn CheckoutSelector>) -> Self {
        Self { selector }
    }

    pub async fn provision(
        &self,
        task: &mut Task,
        config: &ResolvedProjectConfig,
        registry: &mut Registry,
    ) -> Result<Uuid, HerdError> {
        task.status = TaskStatus::Provisioning;
        task.updated_at = Utc::now();

        if registry.checkouts_for_project(&config.name).is_empty() {
            self.auto_clone(config, registry).await?;
        }

        let checkout_id = {
            let checkout = self.selector.select(&config.name, registry)?;
            checkout.id
        };
        let checkout_path = registry
            .checkouts
            .get(&checkout_id)
            .expect("selector returned valid id")
            .path
            .clone();

        if let Err(e) = Git::fetch_all(&checkout_path).await {
            warn!(error = %e, "fetch failed; proceeding with local state");
        }

        let base_branch = task
            .source_branch
            .as_deref()
            .unwrap_or(&config.main_branch);

        let branch_name = &task.branch;
        let worktree_path = Git::worktree_path(&checkout_path, branch_name);

        Git::worktree_add(&checkout_path, &worktree_path, branch_name, base_branch).await?;

        let mut worktree = Worktree::new(
            checkout_id,
            &config.name,
            worktree_path.clone(),
            branch_name.as_str(),
            base_branch,
        );

        worktree.state = WorktreeState::SettingUp;
        worktree.updated_at = Utc::now();
        registry.register_worktree(worktree.clone());

        if let Err(e) = self.run_setup(&worktree_path, config).await {
            worktree.state = WorktreeState::Failed;
            worktree.updated_at = Utc::now();
            if let Some(w) = registry.get_worktree_mut(worktree.id) {
                *w = worktree;
            }
            return Err(e);
        }

        worktree.state = WorktreeState::Ready;
        worktree.task_id = Some(task.id);
        worktree.updated_at = Utc::now();
        if let Some(w) = registry.get_worktree_mut(worktree.id) {
            *w = worktree.clone();
        }

        task.worktree_id = Some(worktree.id);
        task.updated_at = Utc::now();

        info!(
            worktree_id = %worktree.id,
            path = %worktree_path.display(),
            "worktree provisioned"
        );

        Ok(worktree.id)
    }

    async fn auto_clone(
        &self,
        config: &ResolvedProjectConfig,
        registry: &mut Registry,
    ) -> Result<Uuid, HerdError> {
        let url = config.remote_url.as_deref().ok_or_else(|| {
            herd_core::error::ProjectError::NoCheckouts {
                name: config.name.clone(),
            }
        })?;

        let dest = config.clone_base_dir.join(&config.name);

        if dest.exists() {
            info!(
                path = %dest.display(),
                "directory already exists; registering as checkout"
            );
        } else {
            Git::clone(url, &dest).await?;
        }

        let id = registry.add_checkout(&config.name, dest)?;
        info!(checkout_id = %id, "auto-cloned and registered checkout");
        Ok(id)
    }

    async fn run_setup(
        &self,
        worktree_path: &PathBuf,
        config: &ResolvedProjectConfig,
    ) -> Result<(), HerdError> {
        for cmd_str in &config.setup_commands {
            info!(cmd = %cmd_str, path = %worktree_path.display(), "running setup command");

            let cwd = match &config.working_dir {
                Some(rel) => worktree_path.join(rel),
                None => worktree_path.clone(),
            };

            let shell = if cfg!(windows) { "cmd" } else { "sh" };
            let flag = if cfg!(windows) { "/C" } else { "-c" };

            let output = Command::new(shell)
                .args([flag, cmd_str])
                .current_dir(&cwd)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| WorktreeError::SetupFailed {
                    path: cwd.clone(),
                    reason: e.to_string(),
                })?
                .wait_with_output()
                .await
                .map_err(|e| WorktreeError::SetupFailed {
                    path: cwd.clone(),
                    reason: e.to_string(),
                })?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).to_string();
                error!(cmd = %cmd_str, %stderr, "setup command failed");
                return Err(WorktreeError::SetupFailed {
                    path: cwd,
                    reason: format!("command {:?} exited with {}: {}", cmd_str, output.status, stderr),
                }
                .into());
            }
        }

        Ok(())
    }

    pub async fn cleanup(
        &self,
        worktree_id: Uuid,
        registry: &mut Registry,
    ) -> Result<(), HerdError> {
        let worktree = registry
            .get_worktree(worktree_id)
            .ok_or(WorktreeError::NotFound { id: worktree_id })?
            .clone();

        if worktree.state == WorktreeState::InUse {
            return Err(WorktreeError::InUse {
                id: worktree_id,
                task_id: worktree.task_id.unwrap_or_default(),
            }
            .into());
        }

        let checkout_path = registry
            .checkouts
            .get(&worktree.checkout_id)
            .map(|c| c.path.clone())
            .unwrap_or_default();

        if let Some(w) = registry.get_worktree_mut(worktree_id) {
            w.state = WorktreeState::Cleaning;
            w.updated_at = Utc::now();
        }

        if Git::is_dirty(&worktree.path).await.unwrap_or(false) {
            if let Some(w) = registry.get_worktree_mut(worktree_id) {
                w.state = WorktreeState::Done;
                w.updated_at = Utc::now();
            }
            return Err(WorktreeError::DirtyWorktree {
                path: worktree.path,
            }
            .into());
        }

        Git::worktree_remove(&checkout_path, &worktree.path).await?;

        if let Err(e) = Git::delete_branch(&checkout_path, &worktree.branch).await {
            warn!(error = %e, branch = %worktree.branch, "failed to delete branch (may have been pushed)");
        }

        if let Some(w) = registry.get_worktree_mut(worktree_id) {
            w.state = WorktreeState::Removed;
            w.updated_at = Utc::now();
        }

        info!(worktree_id = %worktree_id, "worktree cleaned up");
        Ok(())
    }
}
