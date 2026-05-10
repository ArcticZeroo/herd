use super::*;
use crate::worktree::git::Git;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

/// Helper: init a git repo with one commit.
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

fn make_config(auto_cleanup: bool, cleanup_commands: Vec<String>) -> ResolvedProjectConfig {
    ResolvedProjectConfig {
        name: "test-project".to_string(),
        remote_url: None,
        main_branch: "main".to_string(),
        setup_commands: Vec::new(),
        agent_command: vec!["echo".to_string()],
        working_dir: None,
        admin_required: false,
        max_worktrees: None,
        git_roots: Vec::new(),
        clone_base_dir: PathBuf::from("."),
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands,
        auto_cleanup,
        resume_args: None,
        agent_type: None,
        session_id_pattern: None,
    }
}

fn setup_db() -> (Arc<Database>, String) {
    let db = Database::in_memory().unwrap();
    let project = db.create_project("test-project", "/repo", "", "", &[], "").unwrap();
    (Arc::new(db), project.id)
}

#[tokio::test]
async fn test_find_mergeable_worktrees() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let main_branch = Git::current_branch(repo).await.unwrap();

    // Create and merge a branch
    Git::run(repo, &["checkout", "-b", "merged-branch"])
        .await
        .unwrap();
    fs::write(repo.join("merged.txt"), "merged").unwrap();
    Git::run(repo, &["add", "."]).await.unwrap();
    Git::run(repo, &["commit", "-m", "merged commit"])
        .await
        .unwrap();
    Git::run(repo, &["checkout", &main_branch]).await.unwrap();
    Git::run(repo, &["merge", "merged-branch"]).await.unwrap();

    // Create an unmerged branch
    Git::run(repo, &["checkout", "-b", "unmerged-branch"])
        .await
        .unwrap();
    fs::write(repo.join("unmerged.txt"), "unmerged").unwrap();
    Git::run(repo, &["add", "."]).await.unwrap();
    Git::run(repo, &["commit", "-m", "unmerged commit"])
        .await
        .unwrap();
    Git::run(repo, &["checkout", &main_branch]).await.unwrap();

    let (db, project_id) = setup_db();

    // Create tasks in terminal state
    let task1 = db
        .create_task(&project_id, "Merged task", "", Some("merged-branch"))
        .unwrap();
    db.update_task_status(&task1.id, "done").unwrap();

    let task2 = db
        .create_task(&project_id, "Unmerged task", "", Some("unmerged-branch"))
        .unwrap();
    db.update_task_status(&task2.id, "done").unwrap();

    // Create worktrees in DB
    db.create_worktree(
        &project_id,
        Some(&task1.id),
        &repo.join("wt-merged").to_string_lossy(),
        "merged-branch",
    )
    .unwrap();
    db.create_worktree(
        &project_id,
        Some(&task2.id),
        &repo.join("wt-unmerged").to_string_lossy(),
        "unmerged-branch",
    )
    .unwrap();

    let cleanup_mgr = CleanupManager::new(Arc::clone(&db));
    let candidates = cleanup_mgr
        .find_mergeable_worktrees(&project_id, repo, &main_branch)
        .await
        .unwrap();

    assert_eq!(candidates.len(), 2);

    let merged = candidates
        .iter()
        .find(|c| c.branch == "merged-branch")
        .unwrap();
    assert_eq!(merged.merge_status, MergeStatus::MergedLocal);

    let unmerged = candidates
        .iter()
        .find(|c| c.branch == "unmerged-branch")
        .unwrap();
    assert_eq!(unmerged.merge_status, MergeStatus::NotMerged);
}

#[tokio::test]
async fn test_cleanup_skips_dirty_worktrees() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let _main_branch = Git::current_branch(repo).await.unwrap();

    // Create a worktree
    let wt_path = repo.parent().unwrap().join("wt-dirty-test");
    Git::worktree_add(repo, &wt_path, "dirty-branch", "HEAD")
        .await
        .unwrap();

    // Make it dirty
    fs::write(wt_path.join("dirty.txt"), "dirty content").unwrap();

    let (db, project_id) = setup_db();
    let task = db
        .create_task(&project_id, "Dirty task", "", Some("dirty-branch"))
        .unwrap();
    db.update_task_status(&task.id, "done").unwrap();
    db.create_worktree(
        &project_id,
        Some(&task.id),
        &wt_path.to_string_lossy(),
        "dirty-branch",
    )
    .unwrap();

    let cleanup_mgr = CleanupManager::new(Arc::clone(&db));
    let config = make_config(true, Vec::new());

    let candidate = CleanupCandidate {
        worktree_id: "test-id".to_string(),
        task_id: Some(task.id.clone()),
        path: wt_path.to_string_lossy().to_string(),
        branch: "dirty-branch".to_string(),
        merge_status: MergeStatus::MergedLocal,
        is_dirty: true,
    };

    let result = cleanup_mgr
        .cleanup_worktree(&candidate, repo, &config)
        .await
        .unwrap();

    assert!(!result.success);
    assert!(result.error.as_ref().unwrap().contains("uncommitted changes"));

    // Worktree should still exist
    assert!(wt_path.exists());

    // Clean up
    Git::worktree_remove(repo, &wt_path).await.unwrap();
}

#[tokio::test]
async fn test_cleanup_runs_cleanup_commands() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let _main_branch = Git::current_branch(repo).await.unwrap();

    // Create and merge a branch
    let wt_path = repo.parent().unwrap().join("wt-cleanup-cmd-test");
    Git::worktree_add(repo, &wt_path, "cleanup-cmd-branch", "HEAD")
        .await
        .unwrap();

    // Merge the branch
    Git::run(repo, &["merge", "cleanup-cmd-branch"])
        .await
        .unwrap();

    let (db, project_id) = setup_db();
    let task = db
        .create_task(
            &project_id,
            "Cleanup cmd task",
            "",
            Some("cleanup-cmd-branch"),
        )
        .unwrap();
    db.update_task_status(&task.id, "done").unwrap();
    let wt_row = db
        .create_worktree(
            &project_id,
            Some(&task.id),
            &wt_path.to_string_lossy(),
            "cleanup-cmd-branch",
        )
        .unwrap();

    // Use a cleanup command that creates a marker file in the repo
    let marker_path = repo.join("cleanup-marker.txt");
    let cleanup_cmd = if cfg!(windows) {
        format!("echo cleanup_ran > {}", marker_path.to_string_lossy())
    } else {
        format!("echo cleanup_ran > {}", marker_path.to_string_lossy())
    };

    let config = make_config(true, vec![cleanup_cmd]);
    let cleanup_mgr = CleanupManager::new(Arc::clone(&db));

    let candidate = CleanupCandidate {
        worktree_id: wt_row.id.clone(),
        task_id: Some(task.id.clone()),
        path: wt_path.to_string_lossy().to_string(),
        branch: "cleanup-cmd-branch".to_string(),
        merge_status: MergeStatus::MergedLocal,
        is_dirty: false,
    };

    let result = cleanup_mgr
        .cleanup_worktree(&candidate, repo, &config)
        .await
        .unwrap();

    assert!(result.success, "cleanup should succeed: {:?}", result.error);
    assert!(result.artifacts_preserved);

    // Marker file should have been created by cleanup command
    assert!(marker_path.exists(), "cleanup command should have run");
}

#[tokio::test]
async fn test_cleanup_result_tracking() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let (db, project_id) = setup_db();

    // Create a worktree that doesn't exist on disk (simulates already removed)
    let task = db
        .create_task(&project_id, "Ghost task", "", Some("ghost-branch"))
        .unwrap();
    db.update_task_status(&task.id, "done").unwrap();
    let wt_row = db
        .create_worktree(
            &project_id,
            Some(&task.id),
            "/nonexistent/path/wt-ghost",
            "ghost-branch",
        )
        .unwrap();

    let config = make_config(true, Vec::new());
    let cleanup_mgr = CleanupManager::new(Arc::clone(&db));

    // This candidate's path doesn't exist, so worktree removal is skipped,
    // but branch deletion will fail (branch doesn't exist in repo).
    // The result should still be tracked as success since the worktree path is gone.
    let candidate = CleanupCandidate {
        worktree_id: wt_row.id.clone(),
        task_id: Some(task.id.clone()),
        path: "/nonexistent/path/wt-ghost".to_string(),
        branch: "ghost-branch".to_string(),
        merge_status: MergeStatus::MergedLocal,
        is_dirty: false,
    };

    let result = cleanup_mgr
        .cleanup_worktree(&candidate, repo, &config)
        .await
        .unwrap();

    // Should succeed (worktree already gone, branch delete is best-effort)
    assert!(result.success);
    assert_eq!(result.worktree_id, wt_row.id);
    assert_eq!(result.branch, "ghost-branch");
    assert!(!result.artifacts_preserved);

    // DB record should be deleted
    assert!(db.get_worktree(&wt_row.id).unwrap().is_none());
}

#[tokio::test]
async fn test_merge_status_detection() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let main_branch = Git::current_branch(repo).await.unwrap();

    // Create and merge a branch locally
    Git::run(repo, &["checkout", "-b", "local-merged"])
        .await
        .unwrap();
    fs::write(repo.join("local.txt"), "content").unwrap();
    Git::run(repo, &["add", "."]).await.unwrap();
    Git::run(repo, &["commit", "-m", "local merge commit"])
        .await
        .unwrap();
    Git::run(repo, &["checkout", &main_branch]).await.unwrap();
    Git::run(repo, &["merge", "local-merged"]).await.unwrap();

    // Create an unmerged branch
    Git::run(repo, &["checkout", "-b", "not-merged"])
        .await
        .unwrap();
    fs::write(repo.join("notmerged.txt"), "content").unwrap();
    Git::run(repo, &["add", "."]).await.unwrap();
    Git::run(repo, &["commit", "-m", "not merged commit"])
        .await
        .unwrap();
    Git::run(repo, &["checkout", &main_branch]).await.unwrap();

    // Test local merge detection
    let status = CleanupManager::detect_merge_status(repo, "local-merged", &main_branch).await;
    assert_eq!(status, MergeStatus::MergedLocal);

    // Test not merged detection
    let status = CleanupManager::detect_merge_status(repo, "not-merged", &main_branch).await;
    assert_eq!(status, MergeStatus::NotMerged);
}

#[tokio::test]
async fn test_auto_cleanup_respects_config() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let (db, project_id) = setup_db();
    let cleanup_mgr = CleanupManager::new(Arc::clone(&db));

    // With auto_cleanup = false, should return empty results
    let config = make_config(false, Vec::new());
    let results = cleanup_mgr
        .auto_cleanup(&project_id, repo, &config)
        .await
        .unwrap();
    assert!(results.is_empty());

    // With auto_cleanup = true but no worktrees, should return empty
    let config = make_config(true, Vec::new());
    let results = cleanup_mgr
        .auto_cleanup(&project_id, repo, &config)
        .await
        .unwrap();
    assert!(results.is_empty());
}
