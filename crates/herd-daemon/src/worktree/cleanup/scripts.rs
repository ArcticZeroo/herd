use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;
use tracing::{info, warn};

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::HerdError;

/// Run cleanup commands inside a worktree before removing it.
pub(crate) async fn run_cleanup_commands(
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
