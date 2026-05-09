//! PID file management for the daemon.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

/// Write the current process's PID to a file.
pub fn write_pid_file(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("creating PID file directory")?;
    }
    let pid = std::process::id();
    fs::write(path, pid.to_string()).context("writing PID file")?;
    Ok(())
}

/// Read a PID from a file, returning `None` if it doesn't exist.
pub fn read_pid_file(path: &Path) -> Result<Option<u32>> {
    if !path.exists() {
        return Ok(None);
    }
    let contents = fs::read_to_string(path).context("reading PID file")?;
    let pid: u32 = contents
        .trim()
        .parse()
        .context("parsing PID from file")?;
    Ok(Some(pid))
}

/// Remove the PID file if it exists.
pub fn remove_pid_file(path: &Path) -> Result<()> {
    if path.exists() {
        fs::remove_file(path).context("removing PID file")?;
    }
    Ok(())
}

/// Check whether a daemon is running by reading the PID file and probing the process.
pub fn is_daemon_running(path: &Path) -> bool {
    match read_pid_file(path) {
        Ok(Some(pid)) => is_process_alive(pid),
        _ => false,
    }
}

/// Platform-specific process-alive check.
#[cfg(windows)]
fn is_process_alive(pid: u32) -> bool {
    use std::process::Command;
    // Use tasklist to check if the PID exists
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .map(|output| {
            let stdout = String::from_utf8_lossy(&output.stdout);
            stdout.contains(&pid.to_string())
        })
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_process_alive(pid: u32) -> bool {
    // kill -0 checks existence without sending a signal
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_pid_file_write_read_remove() {
        let dir = TempDir::new().unwrap();
        let pid_path = dir.path().join("test.pid");

        // Write
        write_pid_file(&pid_path).unwrap();
        assert!(pid_path.exists());

        // Read
        let pid = read_pid_file(&pid_path).unwrap();
        assert_eq!(pid, Some(std::process::id()));

        // Remove
        remove_pid_file(&pid_path).unwrap();
        assert!(!pid_path.exists());

        // Read after remove
        let pid = read_pid_file(&pid_path).unwrap();
        assert_eq!(pid, None);
    }

    #[test]
    fn test_pid_file_detects_stale() {
        let dir = TempDir::new().unwrap();
        let pid_path = dir.path().join("stale.pid");

        // Write a PID that almost certainly doesn't exist
        fs::write(&pid_path, "4294967").unwrap();

        // Should not be detected as running (stale PID)
        assert!(!is_daemon_running(&pid_path));
    }

    #[test]
    fn test_read_nonexistent_pid_file() {
        let dir = TempDir::new().unwrap();
        let pid_path = dir.path().join("nonexistent.pid");
        assert_eq!(read_pid_file(&pid_path).unwrap(), None);
    }
}
