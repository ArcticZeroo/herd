use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::debug;

use super::ResolvedProjectConfig;

/// Per-project config file that lives in the repo root.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectLocalConfig {
    pub main_branch: Option<String>,
    pub setup_commands: Option<Vec<String>>,
    pub agent_command: Option<Vec<String>>,
    pub working_dir: Option<PathBuf>,
    pub admin_required: Option<bool>,
    pub worktree_create_command: Option<Vec<String>>,
    pub worktree_remove_command: Option<Vec<String>>,
    pub cleanup_commands: Option<Vec<String>>,
    pub auto_cleanup: Option<bool>,
}

impl ProjectLocalConfig {
    /// Load from `<repo_root>/.herd.toml`. Returns `None` if the file
    /// doesn't exist or can't be parsed.
    ///
    /// # Blocking
    /// This function performs synchronous I/O. In an async context, call via
    /// `tokio::task::spawn_blocking`.
    pub fn load(repo_root: &Path) -> Option<Self> {
        let path = repo_root.join(".herd.toml");
        if !path.exists() {
            return None;
        }
        let raw = std::fs::read_to_string(&path).ok()?;
        let config: Self = toml::from_str(&raw)
            .inspect_err(|e| {
                debug!("failed to parse .herd.toml at {}: {e}", path.display());
            })
            .ok()?;
        Some(config)
    }

    /// Apply overrides onto a `ResolvedProjectConfig`. Only fields that are
    /// `Some` in this local config will override the resolved values.
    pub fn merge_into(self, resolved: &mut ResolvedProjectConfig) {
        if let Some(branch) = self.main_branch {
            resolved.main_branch = branch;
        }
        if let Some(cmds) = self.setup_commands {
            resolved.setup_commands = cmds;
        }
        if let Some(cmd) = self.agent_command {
            resolved.agent_command = cmd;
        }
        if let Some(dir) = self.working_dir {
            resolved.working_dir = Some(dir);
        }
        if let Some(admin) = self.admin_required {
            resolved.admin_required = admin;
        }
        if let Some(cmd) = self.worktree_create_command {
            resolved.worktree_create_command = Some(cmd);
        }
        if let Some(cmd) = self.worktree_remove_command {
            resolved.worktree_remove_command = Some(cmd);
        }
        if let Some(cmds) = self.cleanup_commands {
            resolved.cleanup_commands = cmds;
        }
        if let Some(auto) = self.auto_cleanup {
            resolved.auto_cleanup = auto;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_project_local_config_load() {
        let dir = std::env::temp_dir().join(format!("herd_plc_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let toml_content = r#"
main_branch = "develop"
setup_commands = ["npm ci"]
admin_required = true
auto_cleanup = true
"#;
        std::fs::write(dir.join(".herd.toml"), toml_content).unwrap();

        let config = ProjectLocalConfig::load(&dir).unwrap();
        assert_eq!(config.main_branch.as_deref(), Some("develop"));
        assert_eq!(
            config.setup_commands.as_ref().unwrap(),
            &["npm ci".to_string()]
        );
        assert_eq!(config.admin_required, Some(true));
        assert_eq!(config.auto_cleanup, Some(true));
        assert!(config.agent_command.is_none());
        assert!(config.working_dir.is_none());

        // Cleanup
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_project_local_config_load_missing() {
        let dir = std::env::temp_dir().join(format!("herd_plc_miss_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        assert!(ProjectLocalConfig::load(&dir).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_project_local_config_merge() {
        let mut resolved = ResolvedProjectConfig {
            name: "test".to_string(),
            remote_url: None,
            main_branch: "main".to_string(),
            setup_commands: vec!["default-setup".to_string()],
            agent_command: vec!["copilot".to_string()],
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            git_roots: vec![],
            clone_base_dir: PathBuf::from("/src"),
            worktree_create_command: None,
            worktree_remove_command: None,
            cleanup_commands: vec![],
            auto_cleanup: false,
            resume_args: None,
            agent_type: None,
            session_id_pattern: None,
        };

        let local = ProjectLocalConfig {
            main_branch: Some("develop".to_string()),
            setup_commands: Some(vec!["npm ci".to_string()]),
            agent_command: None,
            working_dir: Some(PathBuf::from("packages/core")),
            admin_required: Some(true),
            worktree_create_command: Some(vec!["custom-wt".to_string(), "create".to_string()]),
            worktree_remove_command: None,
            cleanup_commands: None,
            auto_cleanup: Some(true),
        };

        local.merge_into(&mut resolved);

        assert_eq!(resolved.main_branch, "develop");
        assert_eq!(resolved.setup_commands, vec!["npm ci"]);
        assert_eq!(resolved.agent_command, vec!["copilot"]); // unchanged
        assert_eq!(resolved.working_dir, Some(PathBuf::from("packages/core")));
        assert!(resolved.admin_required);
        assert_eq!(
            resolved.worktree_create_command.as_ref().unwrap(),
            &["custom-wt", "create"]
        );
        assert!(resolved.worktree_remove_command.is_none()); // unchanged
        assert!(resolved.cleanup_commands.is_empty()); // unchanged
        assert!(resolved.auto_cleanup);
    }
}
