use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;
use tracing::{debug, error, info};

use herd_core::error::{GitError, HerdError};

use super::Git;

impl Git {
    pub async fn worktree_add(
        repo: &Path,
        worktree_path: &Path,
        branch: &str,
        start_point: &str,
    ) -> Result<(), HerdError> {
        info!(
            repo = %repo.display(),
            path = %worktree_path.display(),
            branch,
            start_point,
            "creating worktree"
        );

        let wt = worktree_path.to_string_lossy();
        Self::run(repo, &["worktree", "add", "-b", branch, &wt, start_point]).await?;
        Ok(())
    }

    pub async fn worktree_remove(repo: &Path, worktree_path: &Path) -> Result<(), HerdError> {
        let wt = worktree_path.to_string_lossy();
        Self::run(repo, &["worktree", "remove", "--force", &wt]).await?;
        Ok(())
    }

    pub async fn worktree_list(repo: &Path) -> Result<Vec<PathBuf>, HerdError> {
        let output = Self::run(repo, &["worktree", "list", "--porcelain"]).await?;
        let paths = output
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from)
            .collect();
        Ok(paths)
    }

    pub fn worktree_dir_name(branch: &str) -> String {
        branch.replace('/', "-")
    }

    pub fn worktree_path(checkout_root: &Path, branch: &str) -> PathBuf {
        let checkout_name = checkout_root
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "repo".to_string());

        let wt_suffix = Self::worktree_dir_name(branch);
        let wt_dir = format!("{checkout_name}--{wt_suffix}");

        checkout_root
            .parent()
            .unwrap_or(checkout_root)
            .join(wt_dir)
    }

    /// Create a worktree for an existing branch (local or remote).
    /// If the branch only exists on remote, track it.
    pub async fn worktree_add_existing(
        repo: &Path,
        worktree_path: &Path,
        branch: &str,
    ) -> Result<(), HerdError> {
        let wt = worktree_path.to_string_lossy();

        // Try local branch first
        if Self::branch_exists(repo, branch).await? {
            Self::run(repo, &["worktree", "add", &wt, branch]).await?;
            return Ok(());
        }

        // Check if remote branch exists; if so, create tracking worktree
        if Self::remote_branch_exists(repo, branch).await? {
            let remote_ref = format!("origin/{branch}");
            Self::run(
                repo,
                &["worktree", "add", "--track", "-b", branch, &wt, &remote_ref],
            )
            .await?;
            return Ok(());
        }

        Err(GitError::BranchNotFound {
            branch: branch.to_string(),
            repo_path: repo.to_path_buf(),
        }
        .into())
    }

    /// Create a worktree at a specific commit (detached HEAD).
    pub async fn worktree_add_detached(
        repo: &Path,
        worktree_path: &Path,
        commit: &str,
    ) -> Result<(), HerdError> {
        let wt = worktree_path.to_string_lossy();
        Self::run(repo, &["worktree", "add", "--detach", &wt, commit]).await?;
        Ok(())
    }

    /// Create a worktree using a custom command instead of `git worktree add`.
    /// The command receives branch_name and target_path as arguments.
    pub async fn worktree_add_custom(
        repo: &Path,
        worktree_path: &Path,
        branch: &str,
        command: &[String],
    ) -> Result<(), HerdError> {
        if command.is_empty() {
            return Err(GitError::CommandFailed {
                command: "custom worktree add".to_string(),
                stderr: "empty command".to_string(),
            }
            .into());
        }

        let wt = worktree_path.to_string_lossy();
        let display_cmd = command.join(" ");
        debug!(cmd = %display_cmd, branch, path = %wt, "running custom worktree add command");

        let output = Command::new(&command[0])
            .args(&command[1..])
            .arg(branch)
            .arg(wt.as_ref())
            .current_dir(repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| GitError::Io(e))?
            .wait_with_output()
            .await
            .map_err(|e| GitError::Io(e))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            error!(cmd = %display_cmd, %stderr, "custom worktree add command failed");
            Err(GitError::CommandFailed {
                command: display_cmd,
                stderr,
            }
            .into())
        }
    }

    /// Remove a worktree using a custom command.
    pub async fn worktree_remove_custom(
        repo: &Path,
        worktree_path: &Path,
        command: &[String],
    ) -> Result<(), HerdError> {
        if command.is_empty() {
            return Err(GitError::CommandFailed {
                command: "custom worktree remove".to_string(),
                stderr: "empty command".to_string(),
            }
            .into());
        }

        let wt = worktree_path.to_string_lossy();
        let display_cmd = command.join(" ");
        debug!(cmd = %display_cmd, path = %wt, "running custom worktree remove command");

        let output = Command::new(&command[0])
            .args(&command[1..])
            .arg(wt.as_ref())
            .current_dir(repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| GitError::Io(e))?
            .wait_with_output()
            .await
            .map_err(|e| GitError::Io(e))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            error!(cmd = %display_cmd, %stderr, "custom worktree remove command failed");
            Err(GitError::CommandFailed {
                command: display_cmd,
                stderr,
            }
            .into())
        }
    }
}
