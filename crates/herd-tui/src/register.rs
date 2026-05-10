//! `herd register` — register a project from an existing checkout.

use anyhow::{Context, Result};

use herd_core::config::mutation::{
    add_checkout_to_config, add_project_to_config, find_duplicate_project,
};
use herd_core::config::schema::{HerdConfig, ProjectConfig};
use herd_core::git_detect;

pub async fn run_register(name: Option<&str>, path: Option<&str>) -> Result<()> {
    let raw_path = path.unwrap_or(".");
    let abs_path = std::fs::canonicalize(raw_path)
        .with_context(|| format!("path '{}' not found", raw_path))?;

    // Detect git info
    let is_git = git_detect::is_git_repo(&abs_path);
    let remote_url = if is_git {
        git_detect::git_detect_remote(&abs_path)
    } else {
        None
    };
    let main_branch = if is_git {
        git_detect::git_detect_main_branch(&abs_path)
    } else {
        None
    };
    let auto_name = if is_git {
        git_detect::git_detect_repo_name(&abs_path)
    } else {
        None
    };

    let project_name = name
        .map(String::from)
        .or(auto_name)
        .unwrap_or_else(|| {
            abs_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string()
        });

    let config_path = HerdConfig::default_path();
    if !config_path.exists() {
        anyhow::bail!(
            "Config file not found at {}. Run 'herd init' first.",
            config_path.display()
        );
    }

    // Check for duplicates
    let dup = find_duplicate_project(&config_path, remote_url.as_deref(), Some(&abs_path))?;

    if let Some(existing) = dup {
        add_checkout_to_config(&config_path, &existing, &abs_path)?;
        println!("✓ Added checkout to existing project '{}'", existing);
        println!("  Path: {}", abs_path.display());
        return Ok(());
    }

    // Create new project
    let project = ProjectConfig {
        name: project_name.clone(),
        remote_url: remote_url.clone(),
        main_branch: main_branch.clone(),
        checkouts: vec![abs_path.clone()],
        setup_commands: vec![],
        agent_command: None,
        agent_type: None,
        working_dir: None,
        admin_required: false,
        max_worktrees: None,
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands: vec![],
        auto_cleanup: None,
    };

    add_project_to_config(&config_path, &project)?;

    println!("✓ Registered project '{}'", project_name);
    println!("  Path: {}", abs_path.display());
    if let Some(url) = &remote_url {
        println!("  Remote: {}", url);
    }
    if let Some(branch) = &main_branch {
        println!("  Main branch: {}", branch);
    }

    Ok(())
}
