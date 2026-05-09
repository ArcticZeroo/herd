use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;
use tracing::{debug, error, info};

use herd_core::error::{GitError, HerdError};

/// Thin async wrapper around git CLI commands.
pub struct Git;

impl Git {
    async fn run(cwd: &Path, args: &[&str]) -> Result<String, HerdError> {
        let display_cmd = format!("git {}", args.join(" "));
        debug!(cwd = %cwd.display(), cmd = %display_cmd, "running git command");

        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| GitError::Io(e))?
            .wait_with_output()
            .await
            .map_err(|e| GitError::Io(e))?;

        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            error!(cmd = %display_cmd, %stderr, "git command failed");
            Err(GitError::CommandFailed {
                command: display_cmd,
                stderr,
            }
            .into())
        }
    }

    pub async fn clone(url: &str, dest: &Path) -> Result<(), HerdError> {
        info!(url, dest = %dest.display(), "cloning repository");

        let dest_str = dest.to_string_lossy();
        let output = Command::new("git")
            .args(["clone", url, &dest_str])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| GitError::Io(e))?
            .wait_with_output()
            .await
            .map_err(|e| GitError::Io(e))?;

        if output.status.success() {
            info!("clone complete");
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(GitError::CloneFailed {
                url: url.to_string(),
                reason: stderr,
            }
            .into())
        }
    }

    pub async fn fetch_all(repo: &Path) -> Result<(), HerdError> {
        Self::run(repo, &["fetch", "--all", "--prune"]).await?;
        Ok(())
    }

    pub async fn branch_exists(repo: &Path, branch: &str) -> Result<bool, HerdError> {
        let result = Self::run(
            repo,
            &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
        )
        .await;
        match result {
            Ok(_) => Ok(true),
            Err(HerdError::Git(GitError::CommandFailed { .. })) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub async fn current_branch(repo: &Path) -> Result<String, HerdError> {
        Self::run(repo, &["rev-parse", "--abbrev-ref", "HEAD"]).await
    }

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

    pub async fn is_dirty(worktree: &Path) -> Result<bool, HerdError> {
        let output = Self::run(worktree, &["status", "--porcelain"]).await?;
        Ok(!output.is_empty())
    }

    pub async fn delete_branch(repo: &Path, branch: &str) -> Result<(), HerdError> {
        Self::run(repo, &["branch", "-D", branch]).await?;
        Ok(())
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
}
