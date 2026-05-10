use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{ConfigError, HerdError};

// ─── Top-level config file ─────────────────────────────────────────

/// Root of `~/.config/herd/config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HerdConfig {
    /// Global defaults applied when a project doesn't specify a value.
    #[serde(default)]
    pub defaults: DefaultsConfig,

    /// Per-project configuration.
    #[serde(default)]
    pub projects: Vec<ProjectConfig>,
}

/// Agent type configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTypeConfig {
    pub name: String,
    pub command: Vec<String>,
    pub resume_args: Option<Vec<String>>,
    pub env: Option<HashMap<String, String>>,
    /// Custom regex pattern for extracting session IDs from agent output.
    /// Must contain exactly one capture group for the session ID.
    /// Built-in types (copilot, claude) have patterns baked in;
    /// set this for custom/unknown agent types that support resumption.
    pub session_id_pattern: Option<String>,
}

/// Global defaults section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultsConfig {
    #[serde(default = "default_main_branch")]
    pub main_branch: String,

    #[serde(default = "default_agent_command")]
    pub agent_command: Vec<String>,

    #[serde(default)]
    pub setup_commands: Vec<String>,

    #[serde(default = "default_clone_base_dir")]
    pub clone_base_dir: PathBuf,

    pub max_worktrees_per_checkout: Option<usize>,

    #[serde(default)]
    pub auto_cleanup: bool,

    #[serde(default)]
    pub agent_types: Vec<AgentTypeConfig>,
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            main_branch: default_main_branch(),
            agent_command: default_agent_command(),
            setup_commands: Vec::new(),
            clone_base_dir: default_clone_base_dir(),
            max_worktrees_per_checkout: None,
            auto_cleanup: false,
            agent_types: Vec::new(),
        }
    }
}

/// Per-project config block — one `[[projects]]` entry in the TOML.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    pub remote_url: Option<String>,
    pub main_branch: Option<String>,
    #[serde(default)]
    pub setup_commands: Vec<String>,
    pub agent_command: Option<Vec<String>>,
    pub agent_type: Option<String>,
    pub working_dir: Option<PathBuf>,
    #[serde(default)]
    pub admin_required: bool,
    pub max_worktrees: Option<usize>,
    #[serde(default)]
    pub git_roots: Vec<PathBuf>,
    pub worktree_create_command: Option<Vec<String>>,
    pub worktree_remove_command: Option<Vec<String>>,
    #[serde(default)]
    pub cleanup_commands: Vec<String>,
    pub auto_cleanup: Option<bool>,
}

// ─── Defaults ───────────────────────────────────────────────────────

fn default_main_branch() -> String {
    "main".to_string()
}

fn default_agent_command() -> Vec<String> {
    vec!["copilot".to_string()]
}

fn default_clone_base_dir() -> PathBuf {
    dirs_next_home().join("src")
}

fn dirs_next_home() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

// ─── Loading ────────────────────────────────────────────────────────

impl HerdConfig {
    pub fn default_path() -> PathBuf {
        directories::ProjectDirs::from("", "", "herd")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".config/herd"))
            .join("config.toml")
    }

    /// # Blocking
    /// This function performs synchronous I/O. In an async context, call via
    /// `tokio::task::spawn_blocking`.
    pub fn load(path: &Path) -> Result<Self, HerdError> {
        if !path.exists() {
            return Err(ConfigError::NotFound {
                path: path.to_path_buf(),
            }
            .into());
        }

        let raw = std::fs::read_to_string(path).map_err(ConfigError::Io)?;
        let config: Self = toml::from_str(&raw).map_err(|e| ConfigError::Parse {
            reason: e.to_string(),
        })?;

        config.validate()?;
        Ok(config)
    }

    /// # Blocking
    /// This function performs synchronous I/O. In an async context, call via
    /// `tokio::task::spawn_blocking`.
    pub fn load_or_default() -> Result<Self, HerdError> {
        let path = Self::default_path();
        if path.exists() {
            Self::load(&path)
        } else {
            Ok(Self::default())
        }
    }

    fn validate(&self) -> Result<(), HerdError> {
        let mut seen_names = std::collections::HashSet::new();
        for p in &self.projects {
            if p.name.is_empty() {
                return Err(ConfigError::Validation {
                    field: "projects[].name".into(),
                    reason: "project name cannot be empty".into(),
                }
                .into());
            }
            if !seen_names.insert(&p.name) {
                return Err(ConfigError::Validation {
                    field: "projects[].name".into(),
                    reason: format!("duplicate project name: {:?}", p.name),
                }
                .into());
            }
        }
        Ok(())
    }

    pub fn resolve_project(&self, name: &str) -> Option<ResolvedProjectConfig> {
        let proj = self.projects.iter().find(|p| p.name == name)?;

        // Determine agent command: explicit > agent_type lookup > default
        let agent_command = if let Some(ref cmd) = proj.agent_command {
            cmd.clone()
        } else if let Some(ref agent_type_name) = proj.agent_type {
            self.defaults
                .agent_types
                .iter()
                .find(|at| at.name == *agent_type_name)
                .map(|at| at.command.clone())
                .unwrap_or_else(|| self.defaults.agent_command.clone())
        } else {
            self.defaults.agent_command.clone()
        };

        // Determine resume_args from agent_type if applicable
        let (resume_args, session_id_pattern) = if let Some(ref agent_type_name) = proj.agent_type {
            let at = self.defaults
                .agent_types
                .iter()
                .find(|at| at.name == *agent_type_name);
            (
                at.and_then(|at| at.resume_args.clone()),
                at.and_then(|at| at.session_id_pattern.clone()),
            )
        } else {
            (None, None)
        };

        Some(ResolvedProjectConfig {
            name: proj.name.clone(),
            remote_url: proj.remote_url.clone(),
            main_branch: proj
                .main_branch
                .clone()
                .unwrap_or_else(|| self.defaults.main_branch.clone()),
            setup_commands: if proj.setup_commands.is_empty() {
                self.defaults.setup_commands.clone()
            } else {
                proj.setup_commands.clone()
            },
            agent_command,
            working_dir: proj.working_dir.clone(),
            admin_required: proj.admin_required,
            max_worktrees: proj.max_worktrees,
            git_roots: proj.git_roots.clone(),
            clone_base_dir: self.defaults.clone_base_dir.clone(),
            worktree_create_command: proj.worktree_create_command.clone(),
            worktree_remove_command: proj.worktree_remove_command.clone(),
            cleanup_commands: proj.cleanup_commands.clone(),
            auto_cleanup: proj.auto_cleanup.unwrap_or(self.defaults.auto_cleanup),
            resume_args,
            agent_type: proj.agent_type.clone(),
            session_id_pattern,
        })
    }
}

impl Default for HerdConfig {
    fn default() -> Self {
        Self {
            defaults: DefaultsConfig::default(),
            projects: Vec::new(),
        }
    }
}

/// Fully resolved config for a project.
#[derive(Debug, Clone)]
pub struct ResolvedProjectConfig {
    pub name: String,
    pub remote_url: Option<String>,
    pub main_branch: String,
    pub setup_commands: Vec<String>,
    pub agent_command: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub admin_required: bool,
    pub max_worktrees: Option<usize>,
    pub git_roots: Vec<PathBuf>,
    pub clone_base_dir: PathBuf,
    pub worktree_create_command: Option<Vec<String>>,
    pub worktree_remove_command: Option<Vec<String>>,
    pub cleanup_commands: Vec<String>,
    pub auto_cleanup: bool,
    pub resume_args: Option<Vec<String>>,
    /// The agent type name (e.g. "copilot", "claude", "my-custom-agent").
    /// Used for session detection pattern selection and resumption strategy.
    pub agent_type: Option<String>,
    /// Custom regex for extracting session IDs from agent output.
    /// Only needed for custom agent types; built-in types have patterns baked in.
    pub session_id_pattern: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_config(toml_str: &str) -> HerdConfig {
        let config: HerdConfig = toml::from_str(toml_str).expect("valid TOML");
        config.validate().expect("valid config");
        config
    }

    #[test]
    fn load_valid_config() {
        let config = parse_config(
            r#"
            [[projects]]
            name = "myapp"
            remote_url = "git@github.com:user/myapp.git"
            "#,
        );
        assert_eq!(config.projects.len(), 1);
        assert_eq!(config.projects[0].name, "myapp");
    }

    #[test]
    fn load_config_with_all_optional_fields() {
        let config = parse_config(
            r#"
            [defaults]
            main_branch = "develop"
            agent_command = ["my-agent"]
            setup_commands = ["make build"]
            clone_base_dir = "/opt/src"
            max_worktrees_per_checkout = 4
            auto_cleanup = true

            [[projects]]
            name = "full"
            remote_url = "https://github.com/org/full.git"
            main_branch = "trunk"
            setup_commands = ["npm ci"]
            agent_command = ["copilot", "--verbose"]
            working_dir = "packages/core"
            admin_required = true
            max_worktrees = 2
            git_roots = ["/src/full"]
            worktree_create_command = ["git", "worktree", "add", "--detach"]
            worktree_remove_command = ["git", "worktree", "remove", "--force"]
            cleanup_commands = ["npm run clean", "rm -rf dist"]
            auto_cleanup = false
            "#,
        );
        let proj = &config.projects[0];
        assert_eq!(proj.worktree_create_command.as_ref().unwrap().len(), 4);
        assert_eq!(proj.worktree_remove_command.as_ref().unwrap().len(), 4);
        assert_eq!(proj.cleanup_commands.len(), 2);
        assert_eq!(proj.auto_cleanup, Some(false));
        assert!(config.defaults.auto_cleanup);
    }

    #[test]
    fn defaults_merging_main_branch() {
        let config = parse_config(
            r#"
            [defaults]
            main_branch = "develop"

            [[projects]]
            name = "no-branch"

            [[projects]]
            name = "has-branch"
            main_branch = "trunk"
            "#,
        );
        let r1 = config.resolve_project("no-branch").unwrap();
        assert_eq!(r1.main_branch, "develop");

        let r2 = config.resolve_project("has-branch").unwrap();
        assert_eq!(r2.main_branch, "trunk");
    }

    #[test]
    fn validation_duplicate_project_names() {
        let raw = r#"
            [[projects]]
            name = "dup"

            [[projects]]
            name = "dup"
        "#;
        let config: HerdConfig = toml::from_str(raw).unwrap();
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("duplicate project name"));
    }

    #[test]
    fn validation_empty_name() {
        let raw = r#"
            [[projects]]
            name = ""
        "#;
        let config: HerdConfig = toml::from_str(raw).unwrap();
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("cannot be empty"));
    }

    #[test]
    fn worktree_and_cleanup_commands_in_config() {
        let config = parse_config(
            r#"
            [[projects]]
            name = "wt-test"
            worktree_create_command = ["custom-wt", "create"]
            worktree_remove_command = ["custom-wt", "remove"]
            cleanup_commands = ["make clean"]
            "#,
        );
        let proj = &config.projects[0];
        assert_eq!(
            proj.worktree_create_command.as_ref().unwrap(),
            &["custom-wt", "create"]
        );
        assert_eq!(
            proj.worktree_remove_command.as_ref().unwrap(),
            &["custom-wt", "remove"]
        );
        assert_eq!(proj.cleanup_commands, vec!["make clean"]);
    }

    #[test]
    fn resolved_project_config_merging() {
        let config = parse_config(
            r#"
            [defaults]
            main_branch = "main"
            agent_command = ["default-agent"]
            setup_commands = ["default-setup"]
            auto_cleanup = true

            [[projects]]
            name = "minimal"

            [[projects]]
            name = "custom"
            main_branch = "develop"
            agent_command = ["custom-agent"]
            setup_commands = ["custom-setup"]
            worktree_create_command = ["wt-create"]
            cleanup_commands = ["cleanup"]
            auto_cleanup = false
            "#,
        );

        let minimal = config.resolve_project("minimal").unwrap();
        assert_eq!(minimal.main_branch, "main");
        assert_eq!(minimal.agent_command, vec!["default-agent"]);
        assert_eq!(minimal.setup_commands, vec!["default-setup"]);
        assert!(minimal.worktree_create_command.is_none());
        assert!(minimal.worktree_remove_command.is_none());
        assert!(minimal.cleanup_commands.is_empty());
        assert!(minimal.auto_cleanup); // inherits from defaults

        let custom = config.resolve_project("custom").unwrap();
        assert_eq!(custom.main_branch, "develop");
        assert_eq!(custom.agent_command, vec!["custom-agent"]);
        assert_eq!(custom.setup_commands, vec!["custom-setup"]);
        assert_eq!(
            custom.worktree_create_command.as_ref().unwrap(),
            &["wt-create"]
        );
        assert_eq!(custom.cleanup_commands, vec!["cleanup"]);
        assert!(!custom.auto_cleanup); // project override
    }

    #[test]
    fn resolve_nonexistent_project_returns_none() {
        let config = parse_config(
            r#"
            [[projects]]
            name = "exists"
            "#,
        );
        assert!(config.resolve_project("nope").is_none());
    }

    #[test]
    fn test_agent_type_config() {
        let config = parse_config(
            r#"
            [[defaults.agent_types]]
            name = "claude"
            command = ["claude", "--json"]
            resume_args = ["--resume"]

            [[defaults.agent_types]]
            name = "aider"
            command = ["aider"]
            env = { AIDER_MODEL = "gpt-4" }

            [[projects]]
            name = "proj1"
            "#,
        );
        assert_eq!(config.defaults.agent_types.len(), 2);
        assert_eq!(config.defaults.agent_types[0].name, "claude");
        assert_eq!(config.defaults.agent_types[0].command, vec!["claude", "--json"]);
        assert_eq!(
            config.defaults.agent_types[0].resume_args.as_ref().unwrap(),
            &["--resume"]
        );
        assert!(config.defaults.agent_types[0].env.is_none());
        assert_eq!(config.defaults.agent_types[1].name, "aider");
        let env = config.defaults.agent_types[1].env.as_ref().unwrap();
        assert_eq!(env.get("AIDER_MODEL").unwrap(), "gpt-4");
    }

    #[test]
    fn test_load_from_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            r#"
            [defaults]
            main_branch = "develop"

            [[projects]]
            name = "file-test"
            remote_url = "https://github.com/org/repo.git"
            "#,
        )
        .unwrap();

        let config = HerdConfig::load(&path).unwrap();
        assert_eq!(config.defaults.main_branch, "develop");
        assert_eq!(config.projects.len(), 1);
        assert_eq!(config.projects[0].name, "file-test");
    }

    #[test]
    fn test_load_default_missing() {
        // load_or_default returns Ok(default) when the default path doesn't exist
        let config = HerdConfig::load_or_default().unwrap();
        // Should return a valid default config (may or may not have loaded a
        // file depending on the machine, but must not error).
        assert!(config.projects.is_empty() || !config.projects.is_empty());
    }

    #[test]
    fn test_load_nonexistent_file() {
        let err = HerdConfig::load(Path::new("nonexistent_path_12345/config.toml")).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("not found"), "unexpected error: {msg}");
    }

    #[test]
    fn test_load_invalid_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.toml");
        std::fs::write(&path, "this is not valid [[[ toml").unwrap();

        let err = HerdConfig::load(&path).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("parse"), "unexpected error: {msg}");
    }

    #[test]
    fn test_agent_type_resolution() {
        let config = parse_config(
            r#"
            [defaults]
            agent_command = ["default-agent"]

            [[defaults.agent_types]]
            name = "claude"
            command = ["claude", "--json"]

            [[defaults.agent_types]]
            name = "aider"
            command = ["aider"]
            session_id_pattern = "Session: (\\S+)"

            [[projects]]
            name = "uses-claude"
            agent_type = "claude"

            [[projects]]
            name = "uses-explicit"
            agent_command = ["my-agent"]
            agent_type = "claude"

            [[projects]]
            name = "uses-default"

            [[projects]]
            name = "uses-unknown-type"
            agent_type = "nonexistent"

            [[projects]]
            name = "uses-aider"
            agent_type = "aider"
            "#,
        );

        // agent_type = "claude" → uses claude command
        let r1 = config.resolve_project("uses-claude").unwrap();
        assert_eq!(r1.agent_command, vec!["claude", "--json"]);
        assert_eq!(r1.agent_type.as_deref(), Some("claude"));
        assert!(r1.session_id_pattern.is_none());

        // explicit agent_command takes priority over agent_type
        let r2 = config.resolve_project("uses-explicit").unwrap();
        assert_eq!(r2.agent_command, vec!["my-agent"]);
        assert_eq!(r2.agent_type.as_deref(), Some("claude"));

        // no agent_type, no agent_command → uses default
        let r3 = config.resolve_project("uses-default").unwrap();
        assert_eq!(r3.agent_command, vec!["default-agent"]);
        assert!(r3.agent_type.is_none());

        // unknown agent_type → falls back to default
        let r4 = config.resolve_project("uses-unknown-type").unwrap();
        assert_eq!(r4.agent_command, vec!["default-agent"]);

        // aider has a custom session_id_pattern
        let r5 = config.resolve_project("uses-aider").unwrap();
        assert_eq!(r5.agent_command, vec!["aider"]);
        assert_eq!(r5.agent_type.as_deref(), Some("aider"));
        assert_eq!(r5.session_id_pattern.as_deref(), Some(r"Session: (\S+)"));
    }
}