use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use chrono::Utc;
use tokio::process::Command;
use tracing::{error, info, warn};
use uuid::Uuid;

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::{HerdError, WorktreeError};
use herd_core::model::task::{Task, TaskCreationMode, TaskStatus};
use herd_core::model::worktree::{Worktree, WorktreeState};
use crate::db::Database;
use crate::project::Registry;
use crate::worktree::git::Git;
use crate::worktree::selector::{CheckoutSelector, DefaultCheckoutSelector};

mod provision;

#[cfg(test)]
mod tests;

/// Orchestrates the full worktree lifecycle.
pub struct WorktreeManager {
    selector: Box<dyn CheckoutSelector>,
    db: Option<Arc<Database>>,
}

impl Default for WorktreeManager {
    fn default() -> Self {
        Self {
            selector: Box::new(DefaultCheckoutSelector),
            db: None,
        }
    }
}

impl WorktreeManager {
    pub fn new(selector: Box<dyn CheckoutSelector>) -> Self {
        Self {
            selector,
            db: None,
        }
    }

    pub fn with_db(selector: Box<dyn CheckoutSelector>, db: Arc<Database>) -> Self {
        Self {
            selector,
            db: Some(db),
        }
    }

    /// Run cleanup commands inside a worktree before removing it.
    async fn run_cleanup_commands(
        &self,
        worktree_path: &Path,
        config: &ResolvedProjectConfig,
    ) -> Result<(), HerdError> {
        for cmd_str in &config.cleanup_commands {
            info!(cmd = %cmd_str, path = %worktree_path.display(), "running cleanup command");

            let cwd = match &config.working_dir {
                Some(rel) => worktree_path.join(rel),
                None => worktree_path.to_path_buf(),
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
                    reason: format!("cleanup command failed to start: {e}"),
                })?
                .wait_with_output()
                .await
                .map_err(|e| WorktreeError::SetupFailed {
                    path: cwd.clone(),
                    reason: format!("cleanup command failed: {e}"),
                })?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).to_string();
                warn!(cmd = %cmd_str, %stderr, "cleanup command failed (continuing)");
            }
        }

        Ok(())
    }

    pub async fn cleanup(
        &self,
        worktree_id: Uuid,
        config: Option<&ResolvedProjectConfig>,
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

        // Run cleanup commands if config provided
        if let Some(cfg) = config {
            if let Err(e) = self.run_cleanup_commands(&worktree.path, cfg).await {
                warn!(error = %e, "cleanup commands failed (continuing with removal)");
            }
        }

        // Remove the worktree using custom or default command
        if let Some(ref custom_cmd) = config.and_then(|c| c.worktree_remove_command.as_ref()) {
            Git::worktree_remove_custom(&checkout_path, &worktree.path, custom_cmd).await?;
        } else {
            Git::worktree_remove(&checkout_path, &worktree.path).await?;
        }

        if let Err(e) = Git::delete_branch(&checkout_path, &worktree.branch).await {
            warn!(error = %e, branch = %worktree.branch, "failed to delete branch (may have been pushed)");
        }

        if let Some(w) = registry.get_worktree_mut(worktree_id) {
            w.state = WorktreeState::Removed;
            w.updated_at = Utc::now();
        }

        // Persist removal to database
        if let Some(ref db) = self.db {
            let id_str = worktree_id.to_string();
            if let Err(e) = db.delete_worktree(&id_str) {
                warn!(error = %e, "failed to delete worktree from database");
            }
        }

        info!(worktree_id = %worktree_id, "worktree cleaned up");
        Ok(())
    }
}
