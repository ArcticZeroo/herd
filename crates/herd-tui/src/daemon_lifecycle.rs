//! Daemon lifecycle management — auto-start, version checks, restart logic.

use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result};
use herd_proto::daemon_service_client::DaemonServiceClient;

/// Result of checking the daemon's status.
#[derive(Debug)]
pub enum DaemonStatus {
    /// Daemon is running and compatible.
    Ready,
    /// Daemon was not running and has been started.
    Started,
    /// Daemon was outdated, had no active agents, and was restarted.
    Restarted,
    /// Daemon is running but outdated; active agents prevent restart.
    VersionMismatch {
        daemon_version: String,
        our_version: String,
        active_agents: u32,
    },
    /// Daemon is newer than us — user should update the CLI.
    ClientOutdated {
        daemon_version: String,
        our_version: String,
    },
}

const OUR_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Ensure the daemon is running and check version compatibility.
/// Returns the status indicating what action was taken.
pub async fn ensure_daemon(endpoint: &str) -> Result<DaemonStatus> {
    match probe_daemon(endpoint).await {
        Ok(info) => {
            evaluate_version(&info.version, info.active_agents, endpoint).await
        }
        Err(_) => {
            // Daemon not reachable — start it
            spawn_daemon(endpoint)?;
            // Wait for it to become ready
            wait_for_daemon(endpoint, Duration::from_secs(5)).await?;
            Ok(DaemonStatus::Started)
        }
    }
}

/// Info returned from probing the daemon.
pub struct DaemonInfo {
    pub version: String,
    pub active_agents: u32,
}

pub async fn probe_daemon(endpoint: &str) -> Result<DaemonInfo> {
    let channel = tonic::transport::Channel::from_shared(endpoint.to_string())?
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(3))
        .connect()
        .await
        .context("connect to daemon")?;

    let mut client = DaemonServiceClient::new(channel);
    let info = client
        .get_daemon_info(())
        .await
        .context("GetDaemonInfo RPC")?
        .into_inner();

    Ok(DaemonInfo {
        version: info.version,
        active_agents: info.active_agents,
    })
}

/// Compare versions and decide what to do.
async fn evaluate_version(
    daemon_version: &str,
    active_agents: u32,
    endpoint: &str,
) -> Result<DaemonStatus> {
    let cmp = compare_versions(OUR_VERSION, daemon_version);

    match cmp {
        VersionCmp::Same => Ok(DaemonStatus::Ready),
        VersionCmp::ClientNewer => {
            // We're newer than the daemon — try to restart it
            if active_agents == 0 {
                restart_daemon(endpoint).await?;
                Ok(DaemonStatus::Restarted)
            } else {
                Ok(DaemonStatus::VersionMismatch {
                    daemon_version: daemon_version.to_string(),
                    our_version: OUR_VERSION.to_string(),
                    active_agents,
                })
            }
        }
        VersionCmp::DaemonNewer => Ok(DaemonStatus::ClientOutdated {
            daemon_version: daemon_version.to_string(),
            our_version: OUR_VERSION.to_string(),
        }),
    }
}

/// Spawn the daemon as a detached background process.
pub fn spawn_daemon(endpoint: &str) -> Result<()> {
    let port = extract_port(endpoint);

    // Find the daemon binary — same directory as our binary, or on PATH
    let daemon_exe = find_daemon_exe()?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        const DETACHED_PROCESS: u32 = 0x00000008;

        Command::new(&daemon_exe)
            .args(["start", "--port", &port.to_string(), "--foreground"])
            .creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .with_context(|| format!("failed to spawn daemon: {}", daemon_exe.display()))?;
    }

    #[cfg(not(windows))]
    {
        Command::new(&daemon_exe)
            .args(["start", "--port", &port.to_string(), "--foreground"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .with_context(|| format!("failed to spawn daemon: {}", daemon_exe.display()))?;
    }

    Ok(())
}

/// Send shutdown to old daemon, wait for exit, then spawn new one.
async fn restart_daemon(endpoint: &str) -> Result<()> {
    // Send shutdown
    let channel = tonic::transport::Channel::from_shared(endpoint.to_string())?
        .connect_timeout(Duration::from_secs(2))
        .connect()
        .await?;

    let mut client = DaemonServiceClient::new(channel);
    let _ = client
        .shutdown(herd_proto::ShutdownRequest { force: false })
        .await;

    // Wait for it to go down
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if probe_daemon(endpoint).await.is_err() {
            break;
        }
    }

    // Start new one
    spawn_daemon(endpoint)?;
    wait_for_daemon(endpoint, Duration::from_secs(5)).await?;

    Ok(())
}

/// Poll until daemon responds or timeout.
pub async fn wait_for_daemon(endpoint: &str, timeout: Duration) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        if probe_daemon(endpoint).await.is_ok() {
            return Ok(());
        }
        if start.elapsed() > timeout {
            anyhow::bail!("daemon did not start within {}s", timeout.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Find the herd-daemon executable.
fn find_daemon_exe() -> Result<std::path::PathBuf> {
    // First: look next to our own binary
    if let Ok(our_exe) = std::env::current_exe() {
        if let Some(dir) = our_exe.parent() {
            let candidate = dir.join(if cfg!(windows) {
                "herd-daemon.exe"
            } else {
                "herd-daemon"
            });
            if candidate.exists() {
                return Ok(candidate);
            }
        }
    }

    // Fallback: assume it's on PATH
    Ok(std::path::PathBuf::from(if cfg!(windows) {
        "herd-daemon.exe"
    } else {
        "herd-daemon"
    }))
}

fn extract_port(endpoint: &str) -> u16 {
    endpoint
        .rsplit(':')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(50051)
}

#[derive(Debug, PartialEq)]
enum VersionCmp {
    Same,
    ClientNewer,
    DaemonNewer,
}

fn compare_versions(client: &str, daemon: &str) -> VersionCmp {
    // Parse as semver; if either fails, compare as strings
    let c_parts = parse_semver(client);
    let d_parts = parse_semver(daemon);

    match (c_parts, d_parts) {
        (Some(c), Some(d)) => {
            if c == d {
                VersionCmp::Same
            } else if c > d {
                VersionCmp::ClientNewer
            } else {
                VersionCmp::DaemonNewer
            }
        }
        _ => {
            if client == daemon {
                VersionCmp::Same
            } else {
                // Can't compare meaningfully — treat as same to avoid bad behavior
                VersionCmp::Same
            }
        }
    }
}

fn parse_semver(v: &str) -> Option<(u32, u32, u32)> {
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compare_versions_same() {
        assert_eq!(compare_versions("0.1.0", "0.1.0"), VersionCmp::Same);
    }

    #[test]
    fn test_compare_versions_client_newer() {
        assert_eq!(compare_versions("0.2.0", "0.1.0"), VersionCmp::ClientNewer);
        assert_eq!(compare_versions("1.0.0", "0.9.9"), VersionCmp::ClientNewer);
        assert_eq!(compare_versions("0.1.1", "0.1.0"), VersionCmp::ClientNewer);
    }

    #[test]
    fn test_compare_versions_daemon_newer() {
        assert_eq!(compare_versions("0.1.0", "0.2.0"), VersionCmp::DaemonNewer);
        assert_eq!(compare_versions("0.1.0", "1.0.0"), VersionCmp::DaemonNewer);
    }

    #[test]
    fn test_compare_versions_unparseable() {
        assert_eq!(compare_versions("abc", "def"), VersionCmp::Same);
        assert_eq!(compare_versions("0.1.0", "nope"), VersionCmp::Same);
    }

    #[test]
    fn test_extract_port() {
        assert_eq!(extract_port("http://127.0.0.1:50051"), 50051);
        assert_eq!(extract_port("http://127.0.0.1:8080"), 8080);
        assert_eq!(extract_port("garbage"), 50051);
    }

    #[test]
    fn test_find_daemon_exe_doesnt_panic() {
        // Just verify it returns something without panicking
        let _ = find_daemon_exe();
    }
}
