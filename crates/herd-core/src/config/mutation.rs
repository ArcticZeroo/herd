use std::path::Path;

use toml_edit::{Array, DocumentMut, Item, Table};

use crate::config::schema::ProjectConfig;
use crate::error::{ConfigError, HerdError};

/// Add a new project entry to the config file.
/// Appends a `[[projects]]` table to the TOML document, preserving existing
/// content and comments.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn add_project_to_config(config_path: &Path, project: &ProjectConfig) -> Result<(), HerdError> {
    with_config_file(config_path, |doc| {
        // Ensure `projects` exists as an array-of-tables.
        if !doc.contains_array_of_tables("projects") {
            doc.remove("projects");
            doc.insert(
                "projects",
                Item::ArrayOfTables(toml_edit::ArrayOfTables::new()),
            );
        }

        let projects = doc["projects"]
            .as_array_of_tables_mut()
            .expect("just ensured projects is array-of-tables");

        let mut table = Table::new();
        table.insert("name", toml_edit::value(&project.name));

        if let Some(ref url) = project.remote_url {
            table.insert("remote_url", toml_edit::value(url));
        }
        if let Some(ref branch) = project.main_branch {
            table.insert("main_branch", toml_edit::value(branch));
        }
        if !project.setup_commands.is_empty() {
            let arr = to_string_array(&project.setup_commands);
            table.insert("setup_commands", toml_edit::value(arr));
        }
        if let Some(ref cmd) = project.agent_command {
            let arr = to_string_array(cmd);
            table.insert("agent_command", toml_edit::value(arr));
        }
        if let Some(ref agent) = project.agent_type {
            table.insert("agent_type", toml_edit::value(agent));
        }
        if let Some(ref dir) = project.working_dir {
            table.insert("working_dir", toml_edit::value(dir.to_string_lossy().as_ref()));
        }
        if project.admin_required {
            table.insert("admin_required", toml_edit::value(true));
        }
        if let Some(max) = project.max_worktrees {
            table.insert("max_worktrees", toml_edit::value(max as i64));
        }
        if !project.git_roots.is_empty() {
            let arr = to_path_array(&project.git_roots);
            table.insert("git_roots", toml_edit::value(arr));
        }
        if let Some(ref cmd) = project.worktree_create_command {
            table.insert("worktree_create_command", toml_edit::value(to_string_array(cmd)));
        }
        if let Some(ref cmd) = project.worktree_remove_command {
            table.insert("worktree_remove_command", toml_edit::value(to_string_array(cmd)));
        }
        if !project.cleanup_commands.is_empty() {
            table.insert("cleanup_commands", toml_edit::value(to_string_array(&project.cleanup_commands)));
        }
        if let Some(auto) = project.auto_cleanup {
            table.insert("auto_cleanup", toml_edit::value(auto));
        }

        projects.push(table);
        Ok(())
    })
}

/// Add a git root path to an existing project in the config file.
/// Finds the `[[projects]]` entry whose `name` matches and appends to its
/// `git_roots` array. Returns an error if the project is not found.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn add_git_root_to_config(
    config_path: &Path,
    project_name: &str,
    git_root_path: &Path,
) -> Result<(), HerdError> {
    let project_name = project_name.to_string();
    let git_root_str = git_root_path.to_string_lossy().to_string();

    with_config_file(config_path, |doc| {
        let projects = doc["projects"]
            .as_array_of_tables_mut()
            .ok_or_else(|| ConfigError::Validation {
                field: "projects".into(),
                reason: "no [[projects]] entries in config".into(),
            })?;

        let mut found = false;

        for table in projects.iter_mut() {
            let name = table
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if name != project_name {
                continue;
            }

            // Get or create the git_roots array.
            if !table.contains_key("git_roots") {
                table.insert("git_roots", toml_edit::value(Array::new()));
            }

            let arr = table["git_roots"]
                .as_value_mut()
                .and_then(|v| v.as_array_mut())
                .ok_or_else(|| ConfigError::Parse {
                    reason: "git_roots is not an array".into(),
                })?;

            // Don't add duplicates.
            let already_present = arr
                .iter()
                .any(|v| v.as_str().map(|s| s == git_root_str).unwrap_or(false));
            if !already_present {
                arr.push(git_root_str.as_str());
            }

            found = true;
            break;
        }

        if !found {
            return Err(crate::error::ProjectError::NotFound {
                name: project_name.to_string(),
            }
            .into());
        }

        Ok(())
    })
}

/// Check if a project with the given remote URL or git root path already
/// exists in the config. Returns the name of the first matching project.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn find_duplicate_project(
    config_path: &Path,
    remote_url: Option<&str>,
    git_root_path: Option<&Path>,
) -> Result<Option<String>, HerdError> {
    let raw = read_config_file(config_path)?;
    let doc = parse_document(&raw)?;

    let projects = match doc.get("projects").and_then(|v| v.as_array_of_tables()) {
        Some(p) => p,
        None => return Ok(None),
    };

    let git_root_str = git_root_path.map(|p| p.to_string_lossy().to_string());

    for table in projects.iter() {
        let name = table
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();

        // Match by remote_url.
        if let Some(url) = remote_url {
            if let Some(existing) = table.get("remote_url").and_then(|v| v.as_str()) {
                if existing == url {
                    return Ok(Some(name));
                }
            }
        }

        // Match by git root path.
        if let Some(ref co) = git_root_str {
            if let Some(arr) = table.get("git_roots").and_then(|v| v.as_array()) {
                for v in arr.iter() {
                    if let Some(s) = v.as_str() {
                        if s == co.as_str() {
                            return Ok(Some(name));
                        }
                    }
                }
            }
        }
    }

    Ok(None)
}

// ─── helpers ────────────────────────────────────────────────────────

/// Read a TOML config, apply a mutation via the closure, and write it back.
fn with_config_file<F>(path: &Path, f: F) -> Result<(), HerdError>
where
    F: FnOnce(&mut DocumentMut) -> Result<(), HerdError>,
{
    let raw = read_config_file(path)?;
    let mut doc = parse_document(&raw)?;
    f(&mut doc)?;
    std::fs::write(path, doc.to_string()).map_err(ConfigError::Io)?;
    Ok(())
}

fn read_config_file(path: &Path) -> Result<String, HerdError> {
    if !path.exists() {
        return Err(ConfigError::NotFound {
            path: path.to_path_buf(),
        }
        .into());
    }
    std::fs::read_to_string(path).map_err(|e| HerdError::Config(ConfigError::Io(e)))
}

fn parse_document(raw: &str) -> Result<DocumentMut, HerdError> {
    raw.parse::<DocumentMut>().map_err(|e| {
        HerdError::Config(ConfigError::Parse {
            reason: e.to_string(),
        })
    })
}

fn to_string_array(items: &[String]) -> Array {
    let mut arr = Array::new();
    for s in items {
        arr.push(s.as_str());
    }
    arr
}

fn to_path_array(items: &[std::path::PathBuf]) -> Array {
    let mut arr = Array::new();
    for p in items {
        arr.push(p.to_string_lossy().as_ref());
    }
    arr
}

/// Remove a project from the config file by name.
pub fn remove_project_from_config(config_path: &Path, name: &str) -> Result<(), HerdError> {
    with_config_file(config_path, |doc| {
        if let Some(projects) = doc.get_mut("projects").and_then(|v| v.as_array_of_tables_mut()) {
            let idx = projects.iter().position(|p| {
                p.get("name").and_then(|v| v.as_str()) == Some(name)
            });
            if let Some(i) = idx {
                projects.remove(i);
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn minimal_project(name: &str) -> ProjectConfig {
        ProjectConfig {
            name: name.to_string(),
            remote_url: Some("https://github.com/user/repo.git".to_string()),
            main_branch: Some("main".to_string()),
            git_roots: vec![PathBuf::from(r"C:\dev\my-project")],
            setup_commands: Vec::new(),
            agent_command: None,
            agent_type: None,
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            worktree_create_command: None,
            worktree_remove_command: None,
            cleanup_commands: Vec::new(),
            auto_cleanup: None,
        }
    }

    fn base_config() -> &'static str {
        r#"[defaults]
main_branch = "main"

[[projects]]
name = "existing"
remote_url = "https://github.com/user/existing.git"
git_roots = ["C:\\src\\existing"]
"#
    }

    fn write_config(dir: &Path, content: &str) -> PathBuf {
        let path = dir.join("config.toml");
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn test_add_project_to_config() {
        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), base_config());

        let project = minimal_project("new-project");
        add_project_to_config(&path, &project).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        let config: crate::config::schema::HerdConfig = toml::from_str(&raw).unwrap();
        assert_eq!(config.projects.len(), 2);

        let added = config.projects.iter().find(|p| p.name == "new-project").unwrap();
        assert_eq!(added.remote_url.as_deref(), Some("https://github.com/user/repo.git"));
        assert_eq!(added.main_branch.as_deref(), Some("main"));
        assert_eq!(added.git_roots.len(), 1);
    }

    #[test]
    fn test_add_project_preserves_comments() {
        let config_with_comments = r#"# Global herd configuration
[defaults]
main_branch = "main"
# This is an important comment

[[projects]]
name = "existing"
remote_url = "https://github.com/user/existing.git"
# keep this comment too
git_roots = ["C:\\src\\existing"]
"#;

        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), config_with_comments);

        let project = minimal_project("another");
        add_project_to_config(&path, &project).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("# Global herd configuration"), "top comment missing");
        assert!(raw.contains("# This is an important comment"), "defaults comment missing");
        assert!(raw.contains("# keep this comment too"), "project comment missing");

        // Still valid TOML
        let config: crate::config::schema::HerdConfig = toml::from_str(&raw).unwrap();
        assert_eq!(config.projects.len(), 2);
    }

    #[test]
    fn test_add_git_root_to_existing_project() {
        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), base_config());

        let new_git_root = PathBuf::from(r"D:\extra\existing");
        add_git_root_to_config(&path, "existing", &new_git_root).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        let config: crate::config::schema::HerdConfig = toml::from_str(&raw).unwrap();
        let proj = config.projects.iter().find(|p| p.name == "existing").unwrap();
        assert_eq!(proj.git_roots.len(), 2);
        assert!(proj.git_roots.contains(&PathBuf::from(r"D:\extra\existing")));
    }

    #[test]
    fn test_add_git_root_creates_array() {
        let no_git_roots = r#"[defaults]
main_branch = "main"

[[projects]]
name = "bare"
remote_url = "https://github.com/user/bare.git"
"#;

        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), no_git_roots);

        let git_root = PathBuf::from(r"C:\dev\bare");
        add_git_root_to_config(&path, "bare", &git_root).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        let config: crate::config::schema::HerdConfig = toml::from_str(&raw).unwrap();
        let proj = config.projects.iter().find(|p| p.name == "bare").unwrap();
        assert_eq!(proj.git_roots.len(), 1);
        assert_eq!(proj.git_roots[0], PathBuf::from(r"C:\dev\bare"));
    }

    #[test]
    fn test_find_duplicate_by_url() {
        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), base_config());

        let result = find_duplicate_project(
            &path,
            Some("https://github.com/user/existing.git"),
            None,
        )
        .unwrap();
        assert_eq!(result, Some("existing".to_string()));
    }

    #[test]
    fn test_find_duplicate_by_checkout() {
        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), base_config());

        let result = find_duplicate_project(
            &path,
            None,
            Some(Path::new(r"C:\src\existing")),
        )
        .unwrap();
        assert_eq!(result, Some("existing".to_string()));
    }

    #[test]
    fn test_find_no_duplicate() {
        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), base_config());

        let result = find_duplicate_project(
            &path,
            Some("https://github.com/user/nonexistent.git"),
            Some(Path::new(r"Z:\nowhere")),
        )
        .unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn test_add_project_to_empty_config() {
        let empty = r#"[defaults]
main_branch = "main"
"#;

        let dir = tempdir().unwrap();
        let path = write_config(dir.path(), empty);

        let project = minimal_project("first");
        add_project_to_config(&path, &project).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        let config: crate::config::schema::HerdConfig = toml::from_str(&raw).unwrap();
        assert_eq!(config.projects.len(), 1);
        assert_eq!(config.projects[0].name, "first");
    }
}
