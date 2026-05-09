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
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            main_branch: default_main_branch(),
            agent_command: default_agent_command(),
            setup_commands: Vec::new(),
            clone_base_dir: default_clone_base_dir(),
            max_worktrees_per_checkout: None,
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
    pub working_dir: Option<PathBuf>,
    #[serde(default)]
    pub admin_required: bool,
    pub max_worktrees: Option<usize>,
    #[serde(default)]
    pub checkouts: Vec<PathBuf>,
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
            agent_command: proj
                .agent_command
                .clone()
                .unwrap_or_else(|| self.defaults.agent_command.clone()),
            working_dir: proj.working_dir.clone(),
            admin_required: proj.admin_required,
            max_worktrees: proj.max_worktrees,
            checkouts: proj.checkouts.clone(),
            clone_base_dir: self.defaults.clone_base_dir.clone(),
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
    pub checkouts: Vec<PathBuf>,
    pub clone_base_dir: PathBuf,
}
