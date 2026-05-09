use std::path::Path;
use std::process::Stdio;

use chrono::Utc;
use tokio::process::Command;
use tracing::{error, info};
use uuid::Uuid;

use crate::config::ResolvedProjectConfig;
use crate::error::{AgentError, HerdError};
use crate::model::task::{AgentStatus, TaskStatus};
use crate::model::worktree::WorktreeState;
use crate::project::Registry;

// ─── Trait ──────────────────────────────────────────────────────────

/// Extension point for agent process management.
///
/// The default implementation spawns a child process.  Tests can
/// provide a mock; future versions could launch agents in containers,
/// over SSH, etc.
/// Extension point for agent process management.
///
/// The default implementation (`LocalAgentLauncher`) spawns a child
/// process.  Tests can provide a mock; future versions could launch
/// agents in containers, over SSH, etc.
///
/// Uses a manual async pattern (returns boxed futures) instead of the
/// `async_trait` macro to avoid the extra dependency.
pub trait AgentLauncher: Send + Sync {
    /// Start an agent process in the given worktree directory.
    fn start(
        &self,
        worktree_path: &Path,
        config: &ResolvedProjectConfig,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u32, HerdError>> + Send + '_>>;

    /// Check if a process with the given PID is still running.
    fn is_running(
        &self,
        pid: u32,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>>;

    /// Send a termination signal to the agent process.
    fn stop(
        &self,
        pid: u32,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), HerdError>> + Send + '_>>;
}

// ─── Default implementation ─────────────────────────────────────────

/// Spawns agents as local child processes.
pub struct LocalAgentLauncher;

impl LocalAgentLauncher {
    /// Start the agent process.
    pub async fn start(
        &self,
        worktree_path: &Path,
        config: &ResolvedProjectConfig,
    ) -> Result<u32, HerdError> {
        let cmd = config
            .agent_command
            .first()
            .ok_or(AgentError::CommandNotFound {
                command: "<empty>".into(),
            })?;

        let args = &config.agent_command[1..];

        // Resolve working directory (monorepo support).
        let cwd = match &config.working_dir {
            Some(rel) => worktree_path.join(rel),
            None => worktree_path.to_path_buf(),
        };

        if config.admin_required {
            // On Windows, we'd use `runas`; on Unix, `sudo`.
            // For now, just log a warning — the actual elevation
            // mechanism is platform-specific and may require user
            // interaction.
            tracing::warn!("admin mode requested but not yet implemented for auto-elevation");
        }

        info!(
            cmd = %cmd,
            cwd = %cwd.display(),
            "starting agent"
        );

        let child = Command::new(cmd)
            .args(args)
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to spawn {:?}: {}", cmd, e),
            })?;

        let pid = child.id().ok_or(AgentError::StartFailed {
            reason: "process exited immediately".into(),
        })?;

        info!(pid, "agent started");
        Ok(pid)
    }

    /// Check if a process is still running.
    pub async fn is_running(&self, pid: u32) -> bool {
        // Cross-platform check: try to query the process.
        #[cfg(unix)]
        {
            unsafe { libc::kill(pid as i32, 0) == 0 }
        }

        #[cfg(windows)]
        {
            use std::process::Command as StdCommand;
            StdCommand::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
                .unwrap_or(false)
        }

        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    }

    /// Terminate the agent process.
    pub async fn stop(&self, pid: u32) -> Result<(), HerdError> {
        info!(pid, "stopping agent");

        #[cfg(unix)]
        {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }

        #[cfg(windows)]
        {
            let output = Command::new("taskkill")
                .args(["/PID", &pid.to_string()])
                .output()
                .await
                .map_err(|e| AgentError::StartFailed {
                    reason: format!("failed to kill process {pid}: {e}"),
                })?;
            if !output.status.success() {
                error!(pid, "failed to terminate agent");
            }
        }

        Ok(())
    }
}

// ─── Orchestration helper ───────────────────────────────────────────

/// Start an agent for a provisioned task, updating the task and
/// worktree state in the registry.
pub async fn launch_agent_for_task(
    launcher: &LocalAgentLauncher,
    task_id: Uuid,
    config: &ResolvedProjectConfig,
    registry: &mut Registry,
) -> Result<(), HerdError> {
    let task = registry
        .get_task(task_id)
        .ok_or(AgentError::StartFailed {
            reason: format!("task {task_id} not found"),
        })?
        .clone();

    let worktree_id = task.worktree_id.ok_or(AgentError::StartFailed {
        reason: "task has no worktree assigned".into(),
    })?;

    let worktree_path = registry
        .get_worktree(worktree_id)
        .map(|w| w.path.clone())
        .ok_or(AgentError::StartFailed {
            reason: format!("worktree {worktree_id} not found"),
        })?;

    let pid = launcher.start(&worktree_path, config).await?;

    // Update task.
    if let Some(t) = registry.get_task_mut(task_id) {
        t.agent_pid = Some(pid);
        t.agent_status = AgentStatus::Running;
        t.status = TaskStatus::Active;
        t.updated_at = Utc::now();
    }

    // Update worktree.
    if let Some(w) = registry.get_worktree_mut(worktree_id) {
        w.state = WorktreeState::InUse;
        w.updated_at = Utc::now();
    }

    Ok(())
}
