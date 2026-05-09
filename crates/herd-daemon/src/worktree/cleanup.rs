use std::path::Path;
use std::sync::Arc;

use tracing::{info, warn};

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::HerdError;

use crate::db::Database;
use crate::worktree::git::Git;

/// Merge status of a worktree branch relative to the main branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeStatus {
    MergedLocal,
    MergedRemote,
    NotMerged,
    Unknown,
}

/// A worktree that is a candidate for cleanup.
#[derive(Debug, Clone)]
pub struct CleanupCandidate {
    pub worktree_id: String,
    pub task_id: Option<String>,
    pub path: String,
    pub branch: String,
    pub merge_status: MergeStatus,
    pub is_dirty: bool,
}

/// Result of a cleanup operation on a single worktree.
#[derive(Debug, Clone)]
pub struct CleanupResult {
    pub worktree_id: String,
    pub branch: String,
    pub success: bool,
    pub error: Option<String>,
    pub artifacts_preserved: bool,
}

/// Manages automated and manual cleanup of worktrees.
pub struct CleanupManager {
    db: Arc<Database>,
}

impl CleanupManager {
    pub fn new(db: Arc<Database>) -> Self {
        Self { db }
    }

    /// Determine the merge status of a branch against the main branch.
    pub async fn detect_merge_status(
        checkout_path: &Path,
        branch: &str,
        main_branch: &str,
    ) -> MergeStatus {
        // Check local merge first
        match Git::is_branch_merged(checkout_path, branch, main_branch).await {
            Ok(true) => return MergeStatus::MergedLocal,
            Ok(false) => {}
            Err(e) => {
                warn!(branch, error = %e, "failed to check local merge status");
                return MergeStatus::Unknown;
            }
        }

        // Check remote merge — if it fails (e.g. no remote), fall back to NotMerged
        let remote_target = format!("origin/{main_branch}");
        match Git::is_branch_merged_remote(checkout_path, branch, &remote_target).await {
            Ok(true) => MergeStatus::MergedRemote,
            Ok(false) => MergeStatus::NotMerged,
            Err(_) => {
                // No remote or remote check failed; local check already said not merged
                MergeStatus::NotMerged
            }
        }
    }

    /// Scan all worktrees for a project and return those eligible for cleanup.
    ///
    /// A worktree is eligible if:
    /// - Its associated task status is done, failed, or cancelled
    /// - It's not currently in use (active task)
    pub async fn find_mergeable_worktrees(
        &self,
        project_id: &str,
        checkout_path: &Path,
        main_branch: &str,
    ) -> Result<Vec<CleanupCandidate>, HerdError> {
        let worktrees = self.db.list_worktrees(project_id)?;
        if worktrees.is_empty() {
            return Ok(Vec::new());
        }

        // Get tasks in terminal states for this project
        let terminal_statuses: &[&str] = &["done", "failed", "cancelled"];
        let terminal_tasks = self.db.list_tasks(Some(project_id), Some(terminal_statuses))?;
        let terminal_task_ids: std::collections::HashSet<&str> =
            terminal_tasks.iter().map(|t| t.id.as_str()).collect();

        // Also get active tasks to exclude their worktrees
        let active_statuses: &[&str] = &["pending", "provisioning", "active", "paused"];
        let active_tasks = self.db.list_tasks(Some(project_id), Some(active_statuses))?;
        let active_task_ids: std::collections::HashSet<&str> =
            active_tasks.iter().map(|t| t.id.as_str()).collect();

        let mut candidates = Vec::new();

        for wt in &worktrees {
            // Skip worktrees with active tasks
            if let Some(ref tid) = wt.task_id {
                if active_task_ids.contains(tid.as_str()) {
                    continue;
                }
                // Only consider worktrees whose task is in a terminal state
                if !terminal_task_ids.contains(tid.as_str()) {
                    continue;
                }
            }

            let merge_status =
                Self::detect_merge_status(checkout_path, &wt.branch, main_branch).await;

            let wt_path = Path::new(&wt.path);
            let is_dirty = if wt_path.exists() {
                Git::is_dirty(wt_path).await.unwrap_or(false)
            } else {
                false
            };

            candidates.push(CleanupCandidate {
                worktree_id: wt.id.clone(),
                task_id: wt.task_id.clone(),
                path: wt.path.clone(),
                branch: wt.branch.clone(),
                merge_status,
                is_dirty,
            });
        }

        Ok(candidates)
    }

    /// Clean up a single worktree: run cleanup commands, remove worktree, delete branch.
    pub async fn cleanup_worktree(
        &self,
        candidate: &CleanupCandidate,
        checkout_path: &Path,
        config: &ResolvedProjectConfig,
    ) -> Result<CleanupResult, HerdError> {
        let result_branch = candidate.branch.clone();
        let result_id = candidate.worktree_id.clone();

        // Refuse to clean dirty worktrees
        if candidate.is_dirty {
            warn!(
                worktree_id = %candidate.worktree_id,
                branch = %candidate.branch,
                "worktree has uncommitted changes; skipping cleanup"
            );
            return Ok(CleanupResult {
                worktree_id: result_id,
                branch: result_branch,
                success: false,
                error: Some("worktree has uncommitted changes".to_string()),
                artifacts_preserved: false,
            });
        }

        let wt_path = Path::new(&candidate.path);

        // Run cleanup commands if configured (handles artifact preservation)
        let mut artifacts_preserved = false;
        if !config.cleanup_commands.is_empty() && wt_path.exists() {
            info!(
                worktree_id = %candidate.worktree_id,
                "running cleanup commands before removal"
            );
            if let Err(e) = run_cleanup_commands(wt_path, config).await {
                warn!(error = %e, "cleanup commands failed (continuing with removal)");
            } else {
                artifacts_preserved = true;
            }
        }

        // Remove the worktree
        if wt_path.exists() {
            let remove_result = if let Some(ref custom_cmd) = config.worktree_remove_command {
                Git::worktree_remove_custom(checkout_path, wt_path, custom_cmd).await
            } else {
                Git::worktree_remove(checkout_path, wt_path).await
            };

            if let Err(e) = remove_result {
                return Ok(CleanupResult {
                    worktree_id: result_id,
                    branch: result_branch,
                    success: false,
                    error: Some(format!("failed to remove worktree: {e}")),
                    artifacts_preserved,
                });
            }
        }

        // Delete the branch
        if let Err(e) = Git::delete_branch(checkout_path, &candidate.branch).await {
            warn!(
                error = %e,
                branch = %candidate.branch,
                "failed to delete branch (may have been pushed)"
            );
        }

        // Remove from database
        if let Err(e) = self.db.delete_worktree(&candidate.worktree_id) {
            warn!(error = %e, "failed to delete worktree from database");
        }

        info!(
            worktree_id = %candidate.worktree_id,
            branch = %candidate.branch,
            "worktree cleaned up successfully"
        );

        Ok(CleanupResult {
            worktree_id: result_id,
            branch: result_branch,
            success: true,
            error: None,
            artifacts_preserved,
        })
    }

    /// Run the full auto-cleanup cycle for a project.
    ///
    /// Only cleans up worktrees whose branches have been merged and are not dirty.
    pub async fn auto_cleanup(
        &self,
        project_id: &str,
        checkout_path: &Path,
        config: &ResolvedProjectConfig,
    ) -> Result<Vec<CleanupResult>, HerdError> {
        if !config.auto_cleanup {
            info!(project = %config.name, "auto_cleanup disabled; skipping");
            return Ok(Vec::new());
        }

        info!(project = %config.name, "starting auto-cleanup cycle");

        // Fetch latest remote state
        if let Err(e) = Git::fetch_all(checkout_path).await {
            warn!(error = %e, "fetch failed; proceeding with local state");
        }

        let candidates =
            self.find_mergeable_worktrees(project_id, checkout_path, &config.main_branch)
                .await?;

        let mut results = Vec::new();

        for candidate in &candidates {
            match candidate.merge_status {
                MergeStatus::MergedLocal | MergeStatus::MergedRemote => {
                    if candidate.is_dirty {
                        warn!(
                            worktree_id = %candidate.worktree_id,
                            branch = %candidate.branch,
                            "merged branch has dirty worktree; requires manual review"
                        );
                        results.push(CleanupResult {
                            worktree_id: candidate.worktree_id.clone(),
                            branch: candidate.branch.clone(),
                            success: false,
                            error: Some(
                                "merged but has uncommitted changes; manual review required"
                                    .to_string(),
                            ),
                            artifacts_preserved: false,
                        });
                    } else {
                        let result =
                            self.cleanup_worktree(candidate, checkout_path, config).await?;
                        results.push(result);
                    }
                }
                MergeStatus::NotMerged => {
                    info!(
                        worktree_id = %candidate.worktree_id,
                        branch = %candidate.branch,
                        "branch not merged; skipping cleanup"
                    );
                }
                MergeStatus::Unknown => {
                    warn!(
                        worktree_id = %candidate.worktree_id,
                        branch = %candidate.branch,
                        "could not determine merge status; skipping cleanup"
                    );
                }
            }
        }

        info!(
            project = %config.name,
            cleaned = results.iter().filter(|r| r.success).count(),
            total_candidates = candidates.len(),
            "auto-cleanup cycle complete"
        );

        Ok(results)
    }
}

/// Run cleanup commands inside a worktree before removing it.
async fn run_cleanup_commands(
    worktree_path: &Path,
    config: &ResolvedProjectConfig,
) -> Result<(), HerdError> {
    use std::process::Stdio;
    use tokio::process::Command;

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
            .map_err(|e| {
                herd_core::error::WorktreeError::SetupFailed {
                    path: cwd.clone(),
                    reason: format!("cleanup command failed to start: {e}"),
                }
            })?
            .wait_with_output()
            .await
            .map_err(|e| {
                herd_core::error::WorktreeError::SetupFailed {
                    path: cwd.clone(),
                    reason: format!("cleanup command failed: {e}"),
                }
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            warn!(cmd = %cmd_str, %stderr, "cleanup command failed (continuing)");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::git::Git;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;

    /// Helper: init a git repo with one commit.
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

    fn make_config(auto_cleanup: bool, cleanup_commands: Vec<String>) -> ResolvedProjectConfig {
        ResolvedProjectConfig {
            name: "test-project".to_string(),
            remote_url: None,
            main_branch: "main".to_string(),
            setup_commands: Vec::new(),
            agent_command: vec!["echo".to_string()],
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            checkouts: Vec::new(),
            clone_base_dir: PathBuf::from("."),
            worktree_create_command: None,
            worktree_remove_command: None,
            cleanup_commands,
            auto_cleanup,
            resume_args: None,
        }
    }

    fn setup_db() -> (Arc<Database>, String) {
        let db = Database::in_memory().unwrap();
        let project = db.create_project("test-project", "/repo", "").unwrap();
        (Arc::new(db), project.id)
    }

    #[tokio::test]
    async fn test_find_mergeable_worktrees() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path();
        init_repo(repo).await;

        let main_branch = Git::current_branch(repo).await.unwrap();

        // Create and merge a branch
        Git::run(repo, &["checkout", "-b", "merged-branch"])
            .await
            .unwrap();
        fs::write(repo.join("merged.txt"), "merged").unwrap();
        Git::run(repo, &["add", "."]).await.unwrap();
        Git::run(repo, &["commit", "-m", "merged commit"])
            .await
            .unwrap();
        Git::run(repo, &["checkout", &main_branch]).await.unwrap();
        Git::run(repo, &["merge", "merged-branch"]).await.unwrap();

        // Create an unmerged branch
        Git::run(repo, &["checkout", "-b", "unmerged-branch"])
            .await
            .unwrap();
        fs::write(repo.join("unmerged.txt"), "unmerged").unwrap();
        Git::run(repo, &["add", "."]).await.unwrap();
        Git::run(repo, &["commit", "-m", "unmerged commit"])
            .await
            .unwrap();
        Git::run(repo, &["checkout", &main_branch]).await.unwrap();

        let (db, project_id) = setup_db();

        // Create tasks in terminal state
        let task1 = db
            .create_task(&project_id, "Merged task", "", Some("merged-branch"))
            .unwrap();
        db.update_task_status(&task1.id, "done").unwrap();

        let task2 = db
            .create_task(&project_id, "Unmerged task", "", Some("unmerged-branch"))
            .unwrap();
        db.update_task_status(&task2.id, "done").unwrap();

        // Create worktrees in DB
        db.create_worktree(
            &project_id,
            Some(&task1.id),
            &repo.join("wt-merged").to_string_lossy(),
            "merged-branch",
        )
        .unwrap();
        db.create_worktree(
            &project_id,
            Some(&task2.id),
            &repo.join("wt-unmerged").to_string_lossy(),
            "unmerged-branch",
        )
        .unwrap();

        let cleanup_mgr = CleanupManager::new(Arc::clone(&db));
        let candidates = cleanup_mgr
            .find_mergeable_worktrees(&project_id, repo, &main_branch)
            .await
            .unwrap();

        assert_eq!(candidates.len(), 2);

        let merged = candidates
            .iter()
            .find(|c| c.branch == "merged-branch")
            .unwrap();
        assert_eq!(merged.merge_status, MergeStatus::MergedLocal);

        let unmerged = candidates
            .iter()
            .find(|c| c.branch == "unmerged-branch")
            .unwrap();
        assert_eq!(unmerged.merge_status, MergeStatus::NotMerged);
    }

    #[tokio::test]
    async fn test_cleanup_skips_dirty_worktrees() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path();
        init_repo(repo).await;

        let _main_branch = Git::current_branch(repo).await.unwrap();

        // Create a worktree
        let wt_path = repo.parent().unwrap().join("wt-dirty-test");
        Git::worktree_add(repo, &wt_path, "dirty-branch", "HEAD")
            .await
            .unwrap();

        // Make it dirty
        fs::write(wt_path.join("dirty.txt"), "dirty content").unwrap();

        let (db, project_id) = setup_db();
        let task = db
            .create_task(&project_id, "Dirty task", "", Some("dirty-branch"))
            .unwrap();
        db.update_task_status(&task.id, "done").unwrap();
        db.create_worktree(
            &project_id,
            Some(&task.id),
            &wt_path.to_string_lossy(),
            "dirty-branch",
        )
        .unwrap();

        let cleanup_mgr = CleanupManager::new(Arc::clone(&db));
        let config = make_config(true, Vec::new());

        let candidate = CleanupCandidate {
            worktree_id: "test-id".to_string(),
            task_id: Some(task.id.clone()),
            path: wt_path.to_string_lossy().to_string(),
            branch: "dirty-branch".to_string(),
            merge_status: MergeStatus::MergedLocal,
            is_dirty: true,
        };

        let result = cleanup_mgr
            .cleanup_worktree(&candidate, repo, &config)
            .await
            .unwrap();

        assert!(!result.success);
        assert!(result.error.as_ref().unwrap().contains("uncommitted changes"));

        // Worktree should still exist
        assert!(wt_path.exists());

        // Clean up
        Git::worktree_remove(repo, &wt_path).await.unwrap();
    }

    #[tokio::test]
    async fn test_cleanup_runs_cleanup_commands() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path();
        init_repo(repo).await;

        let _main_branch = Git::current_branch(repo).await.unwrap();

        // Create and merge a branch
        let wt_path = repo.parent().unwrap().join("wt-cleanup-cmd-test");
        Git::worktree_add(repo, &wt_path, "cleanup-cmd-branch", "HEAD")
            .await
            .unwrap();

        // Merge the branch
        Git::run(repo, &["merge", "cleanup-cmd-branch"])
            .await
            .unwrap();

        let (db, project_id) = setup_db();
        let task = db
            .create_task(
                &project_id,
                "Cleanup cmd task",
                "",
                Some("cleanup-cmd-branch"),
            )
            .unwrap();
        db.update_task_status(&task.id, "done").unwrap();
        let wt_row = db
            .create_worktree(
                &project_id,
                Some(&task.id),
                &wt_path.to_string_lossy(),
                "cleanup-cmd-branch",
            )
            .unwrap();

        // Use a cleanup command that creates a marker file in the repo
        let marker_path = repo.join("cleanup-marker.txt");
        let cleanup_cmd = if cfg!(windows) {
            format!("echo cleanup_ran > {}", marker_path.to_string_lossy())
        } else {
            format!("echo cleanup_ran > {}", marker_path.to_string_lossy())
        };

        let config = make_config(true, vec![cleanup_cmd]);
        let cleanup_mgr = CleanupManager::new(Arc::clone(&db));

        let candidate = CleanupCandidate {
            worktree_id: wt_row.id.clone(),
            task_id: Some(task.id.clone()),
            path: wt_path.to_string_lossy().to_string(),
            branch: "cleanup-cmd-branch".to_string(),
            merge_status: MergeStatus::MergedLocal,
            is_dirty: false,
        };

        let result = cleanup_mgr
            .cleanup_worktree(&candidate, repo, &config)
            .await
            .unwrap();

        assert!(result.success, "cleanup should succeed: {:?}", result.error);
        assert!(result.artifacts_preserved);

        // Marker file should have been created by cleanup command
        assert!(marker_path.exists(), "cleanup command should have run");
    }

    #[tokio::test]
    async fn test_cleanup_result_tracking() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path();
        init_repo(repo).await;

        let (db, project_id) = setup_db();

        // Create a worktree that doesn't exist on disk (simulates already removed)
        let task = db
            .create_task(&project_id, "Ghost task", "", Some("ghost-branch"))
            .unwrap();
        db.update_task_status(&task.id, "done").unwrap();
        let wt_row = db
            .create_worktree(
                &project_id,
                Some(&task.id),
                "/nonexistent/path/wt-ghost",
                "ghost-branch",
            )
            .unwrap();

        let config = make_config(true, Vec::new());
        let cleanup_mgr = CleanupManager::new(Arc::clone(&db));

        // This candidate's path doesn't exist, so worktree removal is skipped,
        // but branch deletion will fail (branch doesn't exist in repo).
        // The result should still be tracked as success since the worktree path is gone.
        let candidate = CleanupCandidate {
            worktree_id: wt_row.id.clone(),
            task_id: Some(task.id.clone()),
            path: "/nonexistent/path/wt-ghost".to_string(),
            branch: "ghost-branch".to_string(),
            merge_status: MergeStatus::MergedLocal,
            is_dirty: false,
        };

        let result = cleanup_mgr
            .cleanup_worktree(&candidate, repo, &config)
            .await
            .unwrap();

        // Should succeed (worktree already gone, branch delete is best-effort)
        assert!(result.success);
        assert_eq!(result.worktree_id, wt_row.id);
        assert_eq!(result.branch, "ghost-branch");
        assert!(!result.artifacts_preserved);

        // DB record should be deleted
        assert!(db.get_worktree(&wt_row.id).unwrap().is_none());
    }

    #[tokio::test]
    async fn test_merge_status_detection() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path();
        init_repo(repo).await;

        let main_branch = Git::current_branch(repo).await.unwrap();

        // Create and merge a branch locally
        Git::run(repo, &["checkout", "-b", "local-merged"])
            .await
            .unwrap();
        fs::write(repo.join("local.txt"), "content").unwrap();
        Git::run(repo, &["add", "."]).await.unwrap();
        Git::run(repo, &["commit", "-m", "local merge commit"])
            .await
            .unwrap();
        Git::run(repo, &["checkout", &main_branch]).await.unwrap();
        Git::run(repo, &["merge", "local-merged"]).await.unwrap();

        // Create an unmerged branch
        Git::run(repo, &["checkout", "-b", "not-merged"])
            .await
            .unwrap();
        fs::write(repo.join("notmerged.txt"), "content").unwrap();
        Git::run(repo, &["add", "."]).await.unwrap();
        Git::run(repo, &["commit", "-m", "not merged commit"])
            .await
            .unwrap();
        Git::run(repo, &["checkout", &main_branch]).await.unwrap();

        // Test local merge detection
        let status = CleanupManager::detect_merge_status(repo, "local-merged", &main_branch).await;
        assert_eq!(status, MergeStatus::MergedLocal);

        // Test not merged detection
        let status = CleanupManager::detect_merge_status(repo, "not-merged", &main_branch).await;
        assert_eq!(status, MergeStatus::NotMerged);
    }

    #[tokio::test]
    async fn test_auto_cleanup_respects_config() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path();
        init_repo(repo).await;

        let (db, project_id) = setup_db();
        let cleanup_mgr = CleanupManager::new(Arc::clone(&db));

        // With auto_cleanup = false, should return empty results
        let config = make_config(false, Vec::new());
        let results = cleanup_mgr
            .auto_cleanup(&project_id, repo, &config)
            .await
            .unwrap();
        assert!(results.is_empty());

        // With auto_cleanup = true but no worktrees, should return empty
        let config = make_config(true, Vec::new());
        let results = cleanup_mgr
            .auto_cleanup(&project_id, repo, &config)
            .await
            .unwrap();
        assert!(results.is_empty());
    }
}
