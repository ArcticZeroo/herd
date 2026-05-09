use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;
use tracing::{debug, error, info};

use herd_core::error::{GitError, HerdError};

mod worktree_ops;

#[cfg(test)]
mod tests;

/// Thin async wrapper around git CLI commands.
pub struct Git;

impl Git {
    pub(crate) async fn run(cwd: &Path, args: &[&str]) -> Result<String, HerdError> {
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

    pub async fn is_dirty(worktree: &Path) -> Result<bool, HerdError> {
        let output = Self::run(worktree, &["status", "--porcelain"]).await?;
        Ok(!output.is_empty())
    }

    pub async fn delete_branch(repo: &Path, branch: &str) -> Result<(), HerdError> {
        Self::run(repo, &["branch", "-D", branch]).await?;
        Ok(())
    }

    /// Check if a branch has been merged into the target branch (locally).
    pub async fn is_branch_merged(
        repo: &Path,
        branch: &str,
        target: &str,
    ) -> Result<bool, HerdError> {
        let output = Self::run(repo, &["branch", "--merged", target]).await?;
        let merged = output
            .lines()
            .any(|line| line.trim().trim_start_matches("* ") == branch);
        Ok(merged)
    }

    /// Check if a branch has been merged into the remote target branch.
    /// Uses `git log --oneline origin/<target>..<branch>` — if empty, branch is merged.
    pub async fn is_branch_merged_remote(
        repo: &Path,
        branch: &str,
        remote_target: &str,
    ) -> Result<bool, HerdError> {
        let range = format!("{remote_target}..{branch}");
        let output = Self::run(repo, &["log", "--oneline", &range]).await?;
        Ok(output.is_empty())
    }

    /// Check if a branch exists on a remote.
    pub async fn remote_branch_exists(repo: &Path, branch: &str) -> Result<bool, HerdError> {
        let result = Self::run(
            repo,
            &["ls-remote", "--heads", "origin", branch],
        )
        .await;
        match result {
            Ok(output) => Ok(!output.is_empty()),
            Err(HerdError::Git(GitError::CommandFailed { .. })) => Ok(false),
            Err(e) => Err(e),
        }
    }
}
