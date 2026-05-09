use std::path::PathBuf;

use tokio::process::Command;

use herd_core::config::ResolvedProjectConfig;

use super::SpawnConfig;

/// Check if a process with the given PID is still running.
pub(crate) fn is_process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::process::Command as StdCommand;
        StdCommand::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .map(|o| {
                let out = String::from_utf8_lossy(&o.stdout);
                out.contains(&pid.to_string())
            })
            .unwrap_or(false)
    }

    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }

    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

pub(crate) async fn kill_process(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output()
            .await;
    }

    #[cfg(unix)]
    {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

pub(crate) async fn graceful_stop(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let result = Command::new("taskkill")
            .args(["/PID", &pid.to_string()])
            .output()
            .await;
        if result.is_ok() {
            // Wait up to 5 seconds for the process to actually exit.
            for _ in 0..50 {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                if !is_process_alive(pid) {
                    return true;
                }
            }
        }
        false
    }

    #[cfg(unix)]
    {
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
        }
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if !is_process_alive(pid) {
                return true;
            }
        }
        false
    }
}

/// Build a minimal `ResolvedProjectConfig` from the stored spawn config
/// so we can respawn with the same command.
pub(crate) fn resolved_config_from_spawn(cfg: &SpawnConfig) -> ResolvedProjectConfig {
    ResolvedProjectConfig {
        name: String::new(),
        remote_url: None,
        main_branch: String::new(),
        setup_commands: Vec::new(),
        agent_command: cfg.agent_command.clone(),
        working_dir: cfg.working_dir.clone(),
        admin_required: false,
        max_worktrees: None,
        checkouts: Vec::new(),
        clone_base_dir: PathBuf::new(),
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands: Vec::new(),
        auto_cleanup: false,
        resume_args: if cfg.resume_args.is_empty() {
            None
        } else {
            Some(cfg.resume_args.clone())
        },
        agent_type: cfg.agent_type.clone(),
        session_id_pattern: cfg.session_id_pattern.clone(),
    }
}
