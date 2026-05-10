use super::*;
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

#[tokio::test]
async fn test_worktree_dir_name() {
    assert_eq!(Git::worktree_dir_name("feature/foo"), "feature-foo");
    assert_eq!(Git::worktree_dir_name("main"), "main");
    assert_eq!(Git::worktree_dir_name("a/b/c"), "a-b-c");
}

#[tokio::test]
async fn test_worktree_path() {
    let root = PathBuf::from("/repos/myproject");
    let result = Git::worktree_path(&root, "feature/login");
    assert_eq!(result, PathBuf::from("/repos/myproject--feature-login"));
}

#[tokio::test]
async fn test_branch_exists() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    // The default branch should exist
    let current = Git::current_branch(repo).await.unwrap();
    assert!(Git::branch_exists(repo, &current).await.unwrap());

    // A non-existing branch should return false
    assert!(!Git::branch_exists(repo, "nonexistent").await.unwrap());
}

#[tokio::test]
async fn test_is_dirty() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    // Clean repo
    assert!(!Git::is_dirty(repo).await.unwrap());

    // Dirty repo
    fs::write(repo.join("new_file.txt"), "dirty").unwrap();
    assert!(Git::is_dirty(repo).await.unwrap());
}

#[tokio::test]
async fn test_worktree_add_and_remove() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let wt_path = repo.parent().unwrap().join("wt-test");
    Git::worktree_add(repo, &wt_path, "test-branch", "HEAD")
        .await
        .unwrap();

    assert!(wt_path.exists());
    assert!(Git::branch_exists(repo, "test-branch").await.unwrap());

    Git::worktree_remove(repo, &wt_path).await.unwrap();
    assert!(!wt_path.exists());
}

#[tokio::test]
async fn test_worktree_list() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let wt_path = repo.parent().unwrap().join("wt-list-test");
    Git::worktree_add(repo, &wt_path, "list-branch", "HEAD")
        .await
        .unwrap();

    let list = Git::worktree_list(repo).await.unwrap();
    // Should have at least the main worktree and the one we just created
    assert!(list.len() >= 2);

    Git::worktree_remove(repo, &wt_path).await.unwrap();
}

#[tokio::test]
async fn test_is_branch_merged() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    let main_branch = Git::current_branch(repo).await.unwrap();

    // Create a feature branch, add a commit, merge it back
    Git::run(repo, &["checkout", "-b", "feature-merge-test"])
        .await
        .unwrap();
    fs::write(repo.join("feature.txt"), "feature work").unwrap();
    Git::run(repo, &["add", "."]).await.unwrap();
    Git::run(repo, &["commit", "-m", "feature commit"])
        .await
        .unwrap();
    Git::run(repo, &["checkout", &main_branch]).await.unwrap();
    Git::run(repo, &["merge", "feature-merge-test"])
        .await
        .unwrap();

    // Branch should be merged
    assert!(
        Git::is_branch_merged(repo, "feature-merge-test", &main_branch)
            .await
            .unwrap()
    );

    // Create an unmerged branch
    Git::run(repo, &["checkout", "-b", "unmerged-branch"])
        .await
        .unwrap();
    fs::write(repo.join("unmerged.txt"), "unmerged work").unwrap();
    Git::run(repo, &["add", "."]).await.unwrap();
    Git::run(repo, &["commit", "-m", "unmerged commit"])
        .await
        .unwrap();
    Git::run(repo, &["checkout", &main_branch]).await.unwrap();

    assert!(
        !Git::is_branch_merged(repo, "unmerged-branch", &main_branch)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn test_worktree_add_existing() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path();
    init_repo(repo).await;

    // Create a branch
    Git::run(repo, &["branch", "existing-branch"]).await.unwrap();

    let wt_path = repo.parent().unwrap().join("wt-existing-test");
    Git::worktree_add_existing(repo, &wt_path, "existing-branch")
        .await
        .unwrap();

    assert!(wt_path.exists());
    let branch = Git::current_branch(&wt_path).await.unwrap();
    assert_eq!(branch, "existing-branch");

    Git::worktree_remove(repo, &wt_path).await.unwrap();
}
