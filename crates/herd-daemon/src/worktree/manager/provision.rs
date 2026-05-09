use std::path::PathBuf;
use std::process::Stdio;

use chrono::Utc;
use tokio::process::Command;
use tracing::{error, info, warn};
use uuid::Uuid;

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::{HerdError, WorktreeError};
use herd_core::model::task::{Task, TaskCreationMode, TaskStatus};
use herd_core::model::worktree::{Worktree, WorktreeState};
use crate::project::Registry;
use crate::worktree::git::Git;

use super::WorktreeManager;

impl WorktreeManager {
    /// Provision a worktree using the default `NewBranch` mode.
    /// Delegates to `provision_with_mode` for the actual work.
    pub async fn provision(
        &self,
        task: &mut Task,
        config: &ResolvedProjectConfig,
        registry: &mut Registry,
    ) -> Result<Uuid, HerdError> {
        let mode = TaskCreationMode::NewBranch {
            base_branch: task.source_branch.clone(),
        };
        self.provision_with_mode(task, &mode, config, registry).await
    }

    /// Provision a worktree using the specified creation mode.
    pub async fn provision_with_mode(
        &self,
        task: &mut Task,
        mode: &TaskCreationMode,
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

        let branch_name = &task.branch;
        let worktree_path = Git::worktree_path(&checkout_path, branch_name);

        // Create the worktree based on the mode
        match mode {
            TaskCreationMode::NewBranch { base_branch } => {
                let base = base_branch
                    .as_deref()
                    .or(task.source_branch.as_deref())
                    .unwrap_or(&config.main_branch);

                if let Some(ref custom_cmd) = config.worktree_create_command {
                    Git::worktree_add_custom(
                        &checkout_path,
                        &worktree_path,
                        branch_name,
                        custom_cmd,
                    )
                    .await?;
                } else {
                    Git::worktree_add(&checkout_path, &worktree_path, branch_name, base).await?;
                }
            }
            TaskCreationMode::ExistingBranch { branch } => {
                Git::worktree_add_existing(&checkout_path, &worktree_path, branch).await?;
            }
            TaskCreationMode::CommitCheckout { commit } => {
                Git::worktree_add_detached(&checkout_path, &worktree_path, commit).await?;
            }
        }

        let base_branch_str = match mode {
            TaskCreationMode::NewBranch { base_branch } => base_branch
                .as_deref()
                .or(task.source_branch.as_deref())
                .unwrap_or(&config.main_branch)
                .to_string(),
            TaskCreationMode::ExistingBranch { .. } => config.main_branch.clone(),
            TaskCreationMode::CommitCheckout { commit } => commit.clone(),
        };

        let mut worktree = Worktree::new(
            checkout_id,
            &config.name,
            worktree_path.clone(),
            branch_name.as_str(),
            &base_branch_str,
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

        // Persist to database if available
        if let Some(ref db) = self.db {
            let task_id_str = task.id.to_string();
            if let Err(e) = db.create_worktree(
                &config.name,
                Some(task_id_str.as_str()),
                &worktree_path.to_string_lossy(),
                branch_name,
            ) {
                warn!(error = %e, "failed to persist worktree to database");
            }
        }

        info!(
            worktree_id = %worktree.id,
            path = %worktree_path.display(),
            "worktree provisioned"
        );

        Ok(worktree.id)
    }

    pub(super) async fn auto_clone(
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

    pub(super) async fn run_setup(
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
}
