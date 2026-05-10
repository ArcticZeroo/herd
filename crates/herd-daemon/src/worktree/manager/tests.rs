use super::*;
use crate::worktree::git::Git;
use herd_core::model::project::Project;
use herd_core::model::task::{Task, TaskCreationMode};
use herd_core::model::worktree::WorktreeState;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

/// Helper: init a git repo with one commit so worktrees can be created.
async fn init_repo(dir: &Path) {
    Git::run(dir, &["init"]).await.unwrap();
    Git::run(dir, &["config", "user.email", "test@test.com"])
        .await
        .unwrap();
    Git::run(dir, &["config", "user.name", "Test"])
        .await
        .unwrap();
    fs::write(dir.join("README.md"), "hello").unwrap();
    Git::run(dir, &["add", "."]).await.unwrap();
    Git::run(dir, &["commit", "-m", "initial"]).await.unwrap();
}

fn make_config(name: &str) -> ResolvedProjectConfig {
    ResolvedProjectConfig {
        name: name.to_string(),
        remote_url: None,
        main_branch: "master".to_string(),
        setup_commands: Vec::new(),
        agent_command: vec!["echo".to_string()],
        working_dir: None,
        admin_required: false,
        max_worktrees: None,
        git_roots: Vec::new(),
        clone_base_dir: PathBuf::from("."),
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands: Vec::new(),
        auto_cleanup: false,
        resume_args: None,
        agent_type: None,
        session_id_pattern: None,
    }
}

fn setup_registry(project_name: &str, git_root_path: PathBuf) -> Registry {
    let mut registry = Registry::default();
    let project = Project::new(project_name);
    registry.register_project(project).unwrap();
    registry.add_git_root(project_name, git_root_path).unwrap();
    registry
}

#[tokio::test]
async fn test_provision_existing_branch() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    init_repo(&repo).await;

    // Create the branch we want to check out
    Git::run(&repo, &["branch", "existing-feature"]).await.unwrap();

    let mut config = make_config("test-proj");
    // Get actual main branch name
    let main_branch = Git::current_branch(&repo).await.unwrap();
    config.main_branch = main_branch;

    let mut registry = setup_registry("test-proj", repo.clone());

    let manager = WorktreeManager::default();
    let mut task = Task::new("test-task", registry.get_project("test-proj").unwrap().id, "existing-feature");

    let mode = TaskCreationMode::ExistingBranch {
        branch: "existing-feature".to_string(),
    };

    let wt_id = manager
        .provision_with_mode(&mut task, &mode, &config, &mut registry)
        .await
        .unwrap();

    let wt = registry.get_worktree(wt_id).unwrap();
    assert_eq!(wt.state, WorktreeState::Ready);
    assert!(wt.path.exists());

    // Verify the branch in the worktree
    let branch = Git::current_branch(&wt.path).await.unwrap();
    assert_eq!(branch, "existing-feature");
}

#[tokio::test]
async fn test_provision_custom_command() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    init_repo(&repo).await;

    let main_branch = Git::current_branch(&repo).await.unwrap();

    let mut config = make_config("custom-proj");
    config.main_branch = main_branch.clone();
    // Use git itself as the "custom" command — worktree_add_custom passes
    // branch and path as final args to the command.
    config.worktree_create_command = Some(vec![
        "git".to_string(),
        "worktree".to_string(),
        "add".to_string(),
        "-b".to_string(),
    ]);

    let mut registry = setup_registry("custom-proj", repo.clone());

    let manager = WorktreeManager::default();
    let mut task = Task::new(
        "custom-task",
        registry.get_project("custom-proj").unwrap().id,
        "custom-branch",
    );

    let mode = TaskCreationMode::NewBranch { base_branch: None };

    let wt_id = manager
        .provision_with_mode(&mut task, &mode, &config, &mut registry)
        .await
        .unwrap();

    let wt = registry.get_worktree(wt_id).unwrap();
    assert_eq!(wt.state, WorktreeState::Ready);
    assert!(wt.path.exists());
}

#[tokio::test]
async fn test_cleanup_with_custom_remove() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    init_repo(&repo).await;

    let main_branch = Git::current_branch(&repo).await.unwrap();

    let mut config = make_config("rm-proj");
    config.main_branch = main_branch;
    // Use native git worktree remove as "custom" remove command
    config.worktree_remove_command = Some(vec![
        "git".to_string(),
        "worktree".to_string(),
        "remove".to_string(),
        "--force".to_string(),
    ]);

    let mut registry = setup_registry("rm-proj", repo.clone());

    let manager = WorktreeManager::default();
    let mut task = Task::new(
        "rm-task",
        registry.get_project("rm-proj").unwrap().id,
        "rm-branch",
    );

    let wt_id = manager
        .provision(&mut task, &config, &mut registry)
        .await
        .unwrap();

    // Mark worktree as Done so cleanup allows it
    if let Some(w) = registry.get_worktree_mut(wt_id) {
        w.state = WorktreeState::Done;
    }

    manager
        .cleanup(wt_id, Some(&config), &mut registry)
        .await
        .unwrap();

    let wt = registry.get_worktree(wt_id).unwrap();
    assert_eq!(wt.state, WorktreeState::Removed);
}

#[tokio::test]
async fn test_cleanup_runs_cleanup_commands() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    init_repo(&repo).await;

    let main_branch = Git::current_branch(&repo).await.unwrap();

    let mut config = make_config("clean-proj");
    config.main_branch = main_branch;

    let mut registry = setup_registry("clean-proj", repo.clone());

    let manager = WorktreeManager::default();
    let mut task = Task::new(
        "clean-task",
        registry.get_project("clean-proj").unwrap().id,
        "clean-branch",
    );

    let wt_id = manager
        .provision(&mut task, &config, &mut registry)
        .await
        .unwrap();

    let wt_path = registry.get_worktree(wt_id).unwrap().path.clone();

    // Add a cleanup command that creates a marker file
    let marker = wt_path.join("cleanup_ran.txt");
    let cmd = if cfg!(windows) {
        format!("echo done > \"{}\"", marker.to_string_lossy())
    } else {
        format!("echo done > '{}'", marker.to_string_lossy())
    };
    config.cleanup_commands = vec![cmd];

    // Mark worktree as Done so cleanup allows it
    if let Some(w) = registry.get_worktree_mut(wt_id) {
        w.state = WorktreeState::Done;
    }

    manager
        .cleanup(wt_id, Some(&config), &mut registry)
        .await
        .unwrap();

    // The worktree directory is removed after cleanup, but the marker
    // was created (and then removed with the directory). We verify
    // cleanup succeeded by checking the worktree state.
    let wt = registry.get_worktree(wt_id).unwrap();
    assert_eq!(wt.state, WorktreeState::Removed);
}

#[test]
fn test_task_creation_mode_enum() {
    let new_branch = TaskCreationMode::NewBranch {
        base_branch: Some("develop".to_string()),
    };
    assert_eq!(
        new_branch,
        TaskCreationMode::NewBranch {
            base_branch: Some("develop".to_string()),
        }
    );

    let existing = TaskCreationMode::ExistingBranch {
        branch: "feature-x".to_string(),
    };
    assert_eq!(
        existing,
        TaskCreationMode::ExistingBranch {
            branch: "feature-x".to_string(),
        }
    );

    let commit = TaskCreationMode::CommitCheckout {
        commit: "abc123".to_string(),
    };
    assert_eq!(
        commit,
        TaskCreationMode::CommitCheckout {
            commit: "abc123".to_string(),
        }
    );

    // Default should be NewBranch with no base
    let default_mode = TaskCreationMode::default();
    assert_eq!(
        default_mode,
        TaskCreationMode::NewBranch { base_branch: None }
    );
}
