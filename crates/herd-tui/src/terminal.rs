//! Windows Terminal integration for opening tasks in split panes.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result};

/// Open a task in a new Windows Terminal split pane.
/// Creates: shell (left) | herd attach (right)
pub fn open_in_wt(
    task_id: &str,
    worktree_path: &str,
    task_title: &str,
    herd_exe: &str,
    endpoint: &str,
) -> Result<()> {
    let mut cmd = Command::new("wt.exe");
    cmd.args(build_wt_args(
        task_id,
        worktree_path,
        task_title,
        herd_exe,
        endpoint,
    ));

    cmd.spawn().context("failed to launch wt.exe")?;
    Ok(())
}

/// Build the Windows Terminal CLI arguments.
/// Separated for testability.
pub fn build_wt_args(
    task_id: &str,
    worktree_path: &str,
    task_title: &str,
    herd_exe: &str,
    endpoint: &str,
) -> Vec<String> {
    vec![
        "--title".to_string(),
        task_title.to_string(),
        "-d".to_string(),
        worktree_path.to_string(),
        ";".to_string(),
        "split-pane".to_string(),
        "-H".to_string(),
        "-d".to_string(),
        worktree_path.to_string(),
        "--title".to_string(),
        format!("{} (agent)", task_title),
        herd_exe.to_string(),
        "attach".to_string(),
        task_id.to_string(),
        "--endpoint".to_string(),
        endpoint.to_string(),
    ]
}

/// Detect if Windows Terminal is available.
pub fn is_wt_available() -> bool {
    Command::new("wt.exe")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
}

/// Get the path to the current herd executable.
pub fn herd_exe_path() -> Result<PathBuf> {
    std::env::current_exe().context("failed to determine current executable path")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wt_command_construction() {
        let args = build_wt_args(
            "task-123",
            r"C:\projects\myrepo",
            "Fix login bug",
            r"C:\bin\herd.exe",
            "http://127.0.0.1:50051",
        );

        assert_eq!(args[0], "--title");
        assert_eq!(args[1], "Fix login bug");
        assert_eq!(args[2], "-d");
        assert_eq!(args[3], r"C:\projects\myrepo");
        assert_eq!(args[4], ";");
        assert_eq!(args[5], "split-pane");
        assert_eq!(args[6], "-H");
        assert_eq!(args[7], "-d");
        assert_eq!(args[8], r"C:\projects\myrepo");
        assert_eq!(args[9], "--title");
        assert_eq!(args[10], "Fix login bug (agent)");
        assert_eq!(args[11], r"C:\bin\herd.exe");
        assert_eq!(args[12], "attach");
        assert_eq!(args[13], "task-123");
        assert_eq!(args[14], "--endpoint");
        assert_eq!(args[15], "http://127.0.0.1:50051");
    }

    #[test]
    fn test_herd_exe_path() {
        // Should not panic — always returns something
        let path = herd_exe_path().unwrap();
        assert!(path.to_str().is_some());
    }
}
