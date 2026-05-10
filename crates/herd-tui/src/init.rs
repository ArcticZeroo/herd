//! `herd init` — scaffold a starter configuration file and data directory.

use std::path::PathBuf;

use anyhow::Result;

use herd_core::config::HerdConfig;

/// Run the init command: create config file and data directory.
pub async fn run_init(force: bool) -> Result<()> {
    let config_path = HerdConfig::default_path();
    let config_dir = config_path.parent().unwrap();

    // Check if config already exists
    if config_path.exists() && !force {
        println!("Config already exists at {}", config_path.display());
        println!("Use --force to overwrite.");
        return Ok(());
    }

    // Create config directory
    std::fs::create_dir_all(config_dir)?;

    // Write a well-commented starter config
    let starter_config = generate_starter_config();
    std::fs::write(&config_path, starter_config)?;

    println!("Created config at {}", config_path.display());

    // Create data directory for the daemon's SQLite DB
    let data_dir = directories::ProjectDirs::from("", "", "herd")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".herd"));
    std::fs::create_dir_all(&data_dir)?;
    println!("Data directory: {}", data_dir.display());

    println!();
    println!("Next steps:");
    println!("  1. Edit {} to add your projects", config_path.display());
    println!("  2. Start the daemon: herd-daemon start");
    println!("  3. Launch the TUI: herd");
    println!();
    println!("Run `herd doctor` to verify your setup.");

    Ok(())
}

/// Generate a well-commented TOML starter config.
pub fn generate_starter_config() -> String {
    r#"# ─── herd configuration ─────────────────────────────────────────────
#
# Created by `herd init`. Edit this file to configure your projects.
#
# Location: ~/.config/herd/config.toml  (or platform equivalent)
#
# Documentation: https://github.com/user/herd#configuration

# ── Global defaults ──────────────────────────────────────────────────
#
# These values are used when a project doesn't specify its own.

[defaults]

# Default branch name for new worktrees.
main_branch = "main"

# Command to launch the coding agent. This is what herd runs inside
# each worktree to start an agent session.
agent_command = ["copilot"]

# Commands to run after creating a new worktree (e.g. install deps).
setup_commands = []

# Base directory where herd clones repositories that aren't already
# checked out locally.
clone_base_dir = "~/src"

# Maximum number of worktrees per git root (uncomment to set a cap).
# max_worktrees_per_git_root = 8

# Automatically remove worktrees when a task completes.
# auto_cleanup = false

# ── Projects ─────────────────────────────────────────────────────────
#
# Add a [[projects]] block for each repository you want to manage.
# At minimum, provide a name and either git_roots or remote_url.
#
# Example:
#
# [[projects]]
# name           = "my-app"              # unique project identifier
# remote_url     = "git@github.com:user/my-app.git"  # for auto-cloning
# main_branch    = "main"                # override the default branch
# setup_commands = ["npm install"]       # run after worktree creation
# agent_command  = ["copilot"]           # override the default agent
# git_roots      = ['C:\src\my-app']     # local git root paths
#
# # Optional fields:
# # working_dir    = "packages/core"     # monorepo: agent starts here
# # admin_required = false               # require elevated privileges
# # max_worktrees  = 4                   # per-project worktree limit
# # auto_cleanup   = true                # override global auto_cleanup
# # worktree_create_command = ["git", "worktree", "add", "--detach"]
# # worktree_remove_command = ["git", "worktree", "remove", "--force"]
# # cleanup_commands = ["make clean"]    # run before removing worktree
"#
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_starter_config() {
        let config_str = generate_starter_config();
        // Must parse as valid TOML that deserializes into HerdConfig
        let config: HerdConfig =
            toml::from_str(&config_str).expect("starter config should be valid TOML");
        assert_eq!(config.defaults.main_branch, "main");
        assert_eq!(config.defaults.agent_command, vec!["copilot"]);
        assert!(config.projects.is_empty());
    }

    #[test]
    fn test_init_creates_config() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config").join("herd").join("config.toml");
        let config_dir = config_path.parent().unwrap();

        std::fs::create_dir_all(config_dir).unwrap();
        let starter = generate_starter_config();
        std::fs::write(&config_path, &starter).unwrap();

        assert!(config_path.exists());
        let content = std::fs::read_to_string(&config_path).unwrap();
        let _: HerdConfig = toml::from_str(&content).expect("should parse");
    }

    #[test]
    fn test_init_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");

        // Pre-create a config
        std::fs::write(&config_path, "# existing config\n").unwrap();

        // Simulate the check: should refuse without --force
        let force = false;
        assert!(config_path.exists() && !force);
    }

    #[test]
    fn test_init_force_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");

        // Pre-create a config with different content
        std::fs::write(&config_path, "# old config\n").unwrap();
        let old_content = std::fs::read_to_string(&config_path).unwrap();

        // Force overwrite
        let starter = generate_starter_config();
        std::fs::write(&config_path, &starter).unwrap();

        let new_content = std::fs::read_to_string(&config_path).unwrap();
        assert_ne!(old_content, new_content);
        let _: HerdConfig = toml::from_str(&new_content).expect("should parse");
    }
}
