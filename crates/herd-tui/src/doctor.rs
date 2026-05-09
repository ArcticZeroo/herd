//! `herd doctor` — diagnostic command that validates the environment.
//!
//! Checks: config file, daemon connectivity, git availability,
//! agent binary resolution (per-project), checkout paths, and
//! custom worktree commands.

use std::path::Path;
use std::process::Command as StdCommand;

use anyhow::Result;

use herd_core::config::HerdConfig;
use herd_proto::daemon_service_client::DaemonServiceClient;

/// A single diagnostic check result.
struct Check {
    name: String,
    status: CheckStatus,
    detail: String,
}

enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl Check {
    fn ok(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: CheckStatus::Ok,
            detail: detail.into(),
        }
    }
    fn warn(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: CheckStatus::Warn,
            detail: detail.into(),
        }
    }
    fn fail(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: CheckStatus::Fail,
            detail: detail.into(),
        }
    }

    fn icon(&self) -> &str {
        match self.status {
            CheckStatus::Ok => "[OK]",
            CheckStatus::Warn => "[!!]",
            CheckStatus::Fail => "[FAIL]",
        }
    }
}

/// Run all diagnostic checks and print results.
pub async fn run_doctor(endpoint: &str) -> Result<()> {
    println!("herd doctor\n");

    let mut checks: Vec<Check> = Vec::new();

    // 1. Config file
    checks.push(check_config_file());

    // 2. Load config for project-level checks
    let config = match HerdConfig::load_or_default() {
        Ok(c) => Some(c),
        Err(e) => {
            checks.push(Check::fail("config parse", format!("{e}")));
            None
        }
    };

    // 3. Git
    checks.push(check_binary_on_path("git"));

    // 4. Daemon connectivity
    checks.push(check_daemon(endpoint).await);

    // 5. Per-project checks
    if let Some(ref config) = config {
        if config.projects.is_empty() {
            checks.push(Check::warn(
                "projects",
                "no projects configured — add [[projects]] to config",
            ));
        }

        for project in &config.projects {
            let resolved = config.resolve_project(&project.name);

            // Agent command
            let agent_cmd = project
                .agent_command
                .as_ref()
                .map(|c| c.as_slice())
                .unwrap_or(&config.defaults.agent_command);

            if let Some(binary) = agent_cmd.first() {
                checks.push(check_command_exists(
                    &format!("{}: agent command", project.name),
                    binary,
                ));
            } else {
                checks.push(Check::fail(
                    format!("{}: agent command", project.name),
                    "agent_command is empty",
                ));
            }

            // Checkout paths
            if project.checkouts.is_empty() {
                if project.remote_url.is_some() {
                    checks.push(Check::warn(
                        format!("{}: checkouts", project.name),
                        "no local checkouts — will clone on first task",
                    ));
                } else {
                    checks.push(Check::fail(
                        format!("{}: checkouts", project.name),
                        "no checkouts and no remote_url — cannot create worktrees",
                    ));
                }
            } else {
                for checkout in &project.checkouts {
                    if checkout.exists() {
                        // Verify it's a git repo
                        if checkout.join(".git").exists() || checkout.join(".git").is_file() {
                            checks.push(Check::ok(
                                format!("{}: checkout", project.name),
                                checkout.display().to_string(),
                            ));
                        } else {
                            checks.push(Check::warn(
                                format!("{}: checkout", project.name),
                                format!("{} exists but is not a git repo", checkout.display()),
                            ));
                        }
                    } else {
                        checks.push(Check::fail(
                            format!("{}: checkout", project.name),
                            format!("{} does not exist", checkout.display()),
                        ));
                    }
                }
            }

            // Custom worktree commands
            if let Some(ref wt_cmd) = project.worktree_create_command {
                if let Some(binary) = wt_cmd.first() {
                    checks.push(check_command_exists(
                        &format!("{}: worktree_create_command", project.name),
                        binary,
                    ));
                }
            }
            if let Some(ref wt_cmd) = project.worktree_remove_command {
                if let Some(binary) = wt_cmd.first() {
                    checks.push(check_command_exists(
                        &format!("{}: worktree_remove_command", project.name),
                        binary,
                    ));
                }
            }

            // Agent types
            if let Some(resolved) = &resolved {
                if resolved.resume_args.is_some() {
                    checks.push(Check::ok(
                        format!("{}: resume support", project.name),
                        "resume_args configured",
                    ));
                }
            }
        }
    }

    // Print results
    let mut fails = 0;
    let mut warns = 0;
    for check in &checks {
        println!("  {:6} {}: {}", check.icon(), check.name, check.detail);
        match check.status {
            CheckStatus::Fail => fails += 1,
            CheckStatus::Warn => warns += 1,
            CheckStatus::Ok => {}
        }
    }

    println!();
    let total = checks.len();
    let oks = total - fails - warns;
    println!(
        "{total} checks: {oks} passed, {warns} warnings, {fails} failures"
    );

    if fails > 0 {
        std::process::exit(1);
    }

    Ok(())
}

// ─── Individual checks ─────────────────────────────────────────────

fn check_config_file() -> Check {
    let path = HerdConfig::default_path();
    if path.exists() {
        Check::ok("config file", path.display().to_string())
    } else {
        Check::warn(
            "config file",
            format!(
                "not found at {} — using defaults. Run `herd init` to create.",
                path.display()
            ),
        )
    }
}

fn check_binary_on_path(name: &str) -> Check {
    match which_binary(name) {
        Some(path) => Check::ok(name, path),
        None => Check::fail(name, format!("{name} not found on PATH")),
    }
}

/// Check if a command is resolvable — could be an absolute path, a .bat/.cmd
/// script, or a binary on PATH.
fn check_command_exists(label: &str, command: &str) -> Check {
    let path = Path::new(command);

    // Absolute or relative path to an existing file
    if path.is_absolute() && path.exists() {
        return Check::ok(label, format!("{command} (file)"));
    }

    // Try common Windows script extensions
    if cfg!(windows) {
        for ext in &["", ".exe", ".cmd", ".bat", ".ps1"] {
            let with_ext = format!("{command}{ext}");
            if which_binary(&with_ext).is_some() {
                return Check::ok(label, format!("{with_ext} (on PATH)"));
            }
        }
    } else if which_binary(command).is_some() {
        return Check::ok(label, format!("{command} (on PATH)"));
    }

    Check::fail(
        label,
        format!("{command} not found — check agent_command in config"),
    )
}

fn which_binary(name: &str) -> Option<String> {
    #[cfg(windows)]
    let result = StdCommand::new("where").arg(name).output();
    #[cfg(not(windows))]
    let result = StdCommand::new("which").arg(name).output();

    match result {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            // `where` on Windows can return multiple lines; take the first
            stdout.lines().next().map(|s| s.trim().to_string())
        }
        _ => None,
    }
}

async fn check_daemon(endpoint: &str) -> Check {
    match DaemonServiceClient::connect(endpoint.to_string()).await {
        Ok(mut client) => match client.get_daemon_info(()).await {
            Ok(resp) => {
                let info = resp.into_inner();
                let uptime_m = info.uptime_secs / 60;
                Check::ok(
                    "daemon",
                    format!(
                        "connected at {endpoint} (v{}, up {}m)",
                        info.version, uptime_m
                    ),
                )
            }
            Err(e) => Check::fail("daemon", format!("connected but RPC failed: {e}")),
        },
        Err(_) => Check::fail(
            "daemon",
            format!("cannot connect to {endpoint} — is herd-daemon running?"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_git_on_path() {
        let check = check_binary_on_path("git");
        // git should be available in the test environment
        assert!(
            matches!(check.status, CheckStatus::Ok),
            "expected git on PATH, got: {}",
            check.detail
        );
    }

    #[test]
    fn test_check_nonexistent_binary() {
        let check = check_binary_on_path("definitely_not_a_real_binary_12345");
        assert!(matches!(check.status, CheckStatus::Fail));
    }

    #[test]
    fn test_check_command_exists_absolute_path() {
        // cmd.exe should exist on Windows
        #[cfg(windows)]
        {
            let check =
                check_command_exists("test", r"C:\Windows\System32\cmd.exe");
            assert!(
                matches!(check.status, CheckStatus::Ok),
                "got: {}",
                check.detail
            );
        }
    }

    #[test]
    fn test_check_command_exists_on_path() {
        let check = check_command_exists("test", "git");
        assert!(
            matches!(check.status, CheckStatus::Ok),
            "got: {}",
            check.detail
        );
    }

    #[test]
    fn test_check_command_not_found() {
        let check = check_command_exists("test", "zzz_fake_agent_binary");
        assert!(matches!(check.status, CheckStatus::Fail));
        assert!(check.detail.contains("not found"));
    }

    #[test]
    fn test_check_config_file_result() {
        // Just verify it doesn't panic — the file may or may not exist
        let check = check_config_file();
        assert!(matches!(
            check.status,
            CheckStatus::Ok | CheckStatus::Warn
        ));
    }
}
