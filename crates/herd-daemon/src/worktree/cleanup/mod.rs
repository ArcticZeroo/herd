use std::path::Path;
use std::sync::Arc;

use tracing::{info, warn};

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::HerdError;

use crate::db::Database;
use crate::worktree::git::Git;

mod scripts;
pub(crate) use scripts::run_cleanup_commands;

#[cfg(test)]
mod tests;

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
