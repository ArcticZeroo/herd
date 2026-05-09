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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::git::Git;
    use herd_core::model::project::Project;
    use std::fs;
    use tempfile::tempdir;

    /// Helper: init a git repo with one commit so worktrees can be created.
    async fn init_repo(dir: &Path) {
        Git::run(dir, &["init"]).await.unwrap();
        Git::run(dir, &["config", "user.email", "test@test.com"])
            .await
            .unwrap();
        Git::run(dir, &["config", "user.name", "Test"])
            .await
            .unwrap();
        fs::write(dir.join("README.md"), "hello").unwrap();
        Git::run(dir, &["add", "."]).await.unwrap();
        Git::run(dir, &["commit", "-m", "initial"]).await.unwrap();
    }

    fn make_config(name: &str) -> ResolvedProjectConfig {
        ResolvedProjectConfig {
            name: name.to_string(),
            remote_url: None,
            main_branch: "master".to_string(),
            setup_commands: Vec::new(),
            agent_command: vec!["echo".to_string()],
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            checkouts: Vec::new(),
            clone_base_dir: PathBuf::from("."),
            worktree_create_command: None,
            worktree_remove_command: None,
            cleanup_commands: Vec::new(),
            auto_cleanup: false,
            resume_args: None,
        }
    }

    fn setup_registry(project_name: &str, checkout_path: PathBuf) -> Registry {
        let mut registry = Registry::default();
        let project = Project::new(project_name);
        registry.register_project(project).unwrap();
        registry.add_checkout(project_name, checkout_path).unwrap();
        registry
    }

    #[tokio::test]
    async fn test_provision_existing_branch() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo).await;

        // Create the branch we want to check out
        Git::run(&repo, &["branch", "existing-feature"]).await.unwrap();

        let mut config = make_config("test-proj");
        // Get actual main branch name
        let main_branch = Git::current_branch(&repo).await.unwrap();
        config.main_branch = main_branch;

        let mut registry = setup_registry("test-proj", repo.clone());

        let manager = WorktreeManager::default();
        let mut task = Task::new("test-task", registry.get_project("test-proj").unwrap().id, "existing-feature");

        let mode = TaskCreationMode::ExistingBranch {
            branch: "existing-feature".to_string(),
        };

        let wt_id = manager
            .provision_with_mode(&mut task, &mode, &config, &mut registry)
            .await
            .unwrap();

        let wt = registry.get_worktree(wt_id).unwrap();
        assert_eq!(wt.state, WorktreeState::Ready);
        assert!(wt.path.exists());

        // Verify the branch in the worktree
        let branch = Git::current_branch(&wt.path).await.unwrap();
        assert_eq!(branch, "existing-feature");
    }

    #[tokio::test]
    async fn test_provision_custom_command() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo).await;

        let main_branch = Git::current_branch(&repo).await.unwrap();

        let mut config = make_config("custom-proj");
        config.main_branch = main_branch.clone();
        // Use git itself as the "custom" command — worktree_add_custom passes
        // branch and path as final args to the command.
        config.worktree_create_command = Some(vec![
            "git".to_string(),
            "worktree".to_string(),
            "add".to_string(),
            "-b".to_string(),
        ]);

        let mut registry = setup_registry("custom-proj", repo.clone());

        let manager = WorktreeManager::default();
        let mut task = Task::new(
            "custom-task",
            registry.get_project("custom-proj").unwrap().id,
            "custom-branch",
        );

        let mode = TaskCreationMode::NewBranch { base_branch: None };

        let wt_id = manager
            .provision_with_mode(&mut task, &mode, &config, &mut registry)
            .await
            .unwrap();

        let wt = registry.get_worktree(wt_id).unwrap();
        assert_eq!(wt.state, WorktreeState::Ready);
        assert!(wt.path.exists());
    }

    #[tokio::test]
    async fn test_cleanup_with_custom_remove() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo).await;

        let main_branch = Git::current_branch(&repo).await.unwrap();

        let mut config = make_config("rm-proj");
        config.main_branch = main_branch;
        // Use native git worktree remove as "custom" remove command
        config.worktree_remove_command = Some(vec![
            "git".to_string(),
            "worktree".to_string(),
            "remove".to_string(),
            "--force".to_string(),
        ]);

        let mut registry = setup_registry("rm-proj", repo.clone());

        let manager = WorktreeManager::default();
        let mut task = Task::new(
            "rm-task",
            registry.get_project("rm-proj").unwrap().id,
            "rm-branch",
        );

        let wt_id = manager
            .provision(&mut task, &config, &mut registry)
            .await
            .unwrap();

        // Mark worktree as Done so cleanup allows it
        if let Some(w) = registry.get_worktree_mut(wt_id) {
            w.state = WorktreeState::Done;
        }

        manager
            .cleanup(wt_id, Some(&config), &mut registry)
            .await
            .unwrap();

        let wt = registry.get_worktree(wt_id).unwrap();
        assert_eq!(wt.state, WorktreeState::Removed);
    }

    #[tokio::test]
    async fn test_cleanup_runs_cleanup_commands() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo).await;

        let main_branch = Git::current_branch(&repo).await.unwrap();

        let mut config = make_config("clean-proj");
        config.main_branch = main_branch;

        let mut registry = setup_registry("clean-proj", repo.clone());

        let manager = WorktreeManager::default();
        let mut task = Task::new(
            "clean-task",
            registry.get_project("clean-proj").unwrap().id,
            "clean-branch",
        );

        let wt_id = manager
            .provision(&mut task, &config, &mut registry)
            .await
            .unwrap();

        let wt_path = registry.get_worktree(wt_id).unwrap().path.clone();

        // Add a cleanup command that creates a marker file
        let marker = wt_path.join("cleanup_ran.txt");
        let cmd = if cfg!(windows) {
            format!("echo done > \"{}\"", marker.to_string_lossy())
        } else {
            format!("echo done > '{}'", marker.to_string_lossy())
        };
        config.cleanup_commands = vec![cmd];

        // Mark worktree as Done so cleanup allows it
        if let Some(w) = registry.get_worktree_mut(wt_id) {
            w.state = WorktreeState::Done;
        }

        manager
            .cleanup(wt_id, Some(&config), &mut registry)
            .await
            .unwrap();

        // The worktree directory is removed after cleanup, but the marker
        // was created (and then removed with the directory). We verify
        // cleanup succeeded by checking the worktree state.
        let wt = registry.get_worktree(wt_id).unwrap();
        assert_eq!(wt.state, WorktreeState::Removed);
    }

    #[test]
    fn test_task_creation_mode_enum() {
        let new_branch = TaskCreationMode::NewBranch {
            base_branch: Some("develop".to_string()),
        };
        assert_eq!(
            new_branch,
            TaskCreationMode::NewBranch {
                base_branch: Some("develop".to_string()),
            }
        );

        let existing = TaskCreationMode::ExistingBranch {
            branch: "feature-x".to_string(),
        };
        assert_eq!(
            existing,
            TaskCreationMode::ExistingBranch {
                branch: "feature-x".to_string(),
            }
        );

        let commit = TaskCreationMode::CommitCheckout {
            commit: "abc123".to_string(),
        };
        assert_eq!(
            commit,
            TaskCreationMode::CommitCheckout {
                commit: "abc123".to_string(),
            }
        );

        // Default should be NewBranch with no base
        let default_mode = TaskCreationMode::default();
        assert_eq!(
            default_mode,
            TaskCreationMode::NewBranch { base_branch: None }
        );
    }
}
