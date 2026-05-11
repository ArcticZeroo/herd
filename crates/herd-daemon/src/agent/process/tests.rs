use super::*;
use std::time::Duration;

fn test_registry() -> Arc<PtyRegistry> {
    Arc::new(PtyRegistry::new())
}

fn echo_config() -> ResolvedProjectConfig {
    ResolvedProjectConfig {
        name: "test".into(),
        remote_url: None,
        main_branch: "main".into(),
        setup_commands: Vec::new(),
        agent_command: vec!["cmd".into(), "/C".into(), "echo hello".into()],
        working_dir: None,
        admin_required: false,
        max_worktrees: None,
        git_roots: Vec::new(),
        clone_base_dir: PathBuf::new(),
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands: Vec::new(),
        auto_cleanup: false,
        resume_args: None,
        agent_type: None,
        session_id_pattern: None,
    }
}

fn long_running_config() -> ResolvedProjectConfig {
    ResolvedProjectConfig {
        agent_command: vec!["cmd".into(), "/C".into(), "ping -n 60 127.0.0.1".into()],
        ..echo_config()
    }
}

fn worktree_path() -> PathBuf {
    std::env::current_dir().unwrap()
}

#[tokio::test]
async fn test_spawn_and_track_process() {
    let pm = ProcessManager::new(test_registry());
    let managed = pm
        .spawn_agent("task-1", &long_running_config(), &worktree_path(), None, None)
        .await
        .unwrap();
    assert_eq!(managed.status, ProcessStatus::Running);
    assert!(managed.pid > 0);
    assert!(pm.processes.contains_key("task-1"));
    // Cleanup
    pm.stop_agent("task-1", true).await.unwrap();
}

#[tokio::test]
async fn test_stop_process_graceful() {
    let pm = ProcessManager::new(test_registry());
    pm.spawn_agent("task-g", &long_running_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    pm.stop_agent("task-g", false).await.unwrap();
    let status = pm.get_status("task-g").unwrap();
    assert_eq!(status, ProcessStatus::Stopped);
}

#[tokio::test]
async fn test_stop_process_force() {
    let pm = ProcessManager::new(test_registry());
    pm.spawn_agent("task-f", &long_running_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    pm.stop_agent("task-f", true).await.unwrap();
    let status = pm.get_status("task-f").unwrap();
    assert_eq!(status, ProcessStatus::Stopped);
}

#[tokio::test]
async fn test_get_status() {
    let pm = ProcessManager::new(test_registry());
    pm.spawn_agent("task-s", &long_running_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    assert_eq!(pm.get_status("task-s"), Some(ProcessStatus::Running));
    assert_eq!(pm.get_status("nonexistent"), None);

    pm.stop_agent("task-s", true).await.unwrap();
}

#[tokio::test]
async fn test_list_processes() {
    let pm = ProcessManager::new(test_registry());
    pm.spawn_agent("task-a", &long_running_config(), &worktree_path(), None, None)
        .await
        .unwrap();
    pm.spawn_agent("task-b", &long_running_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    let list = pm.list_processes();
    assert_eq!(list.len(), 2);
    let ids: Vec<&str> = list.iter().map(|(id, _)| id.as_str()).collect();
    assert!(ids.contains(&"task-a"));
    assert!(ids.contains(&"task-b"));

    pm.stop_agent("task-a", true).await.unwrap();
    pm.stop_agent("task-b", true).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_cleanup_stale() {
    let registry = test_registry();
    let pm = ProcessManager::new(Arc::clone(&registry));
    // Spawn a short-lived process.
    pm.spawn_agent("task-stale", &echo_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    // Close the ConPTY so the short-lived process can exit.
    registry.remove_session("task-stale");

    // Wait for the process to exit.
    tokio::time::sleep(Duration::from_secs(2)).await;

    pm.cleanup_stale();
    let status = pm.get_status("task-stale").unwrap();
    assert!(
        status == ProcessStatus::Exited || status == ProcessStatus::Crashed,
        "expected Exited or Crashed, got {:?}",
        status
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_restart_policy_never() {
    let registry = test_registry();
    let pm = ProcessManager::new(Arc::clone(&registry));
    let managed = pm
        .spawn_agent("task-nr", &echo_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    // Default policy is Never — process should not auto-restart.
    assert_eq!(managed.restart_policy.strategy, RestartStrategy::Never);

    // Close the ConPTY so the short-lived process can exit.
    registry.remove_session("task-nr");

    // Wait for exit — give Windows enough time.
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if pm.get_status("task-nr") != Some(ProcessStatus::Running) {
            break;
        }
    }

    let status = pm.get_status("task-nr").unwrap();
    assert!(
        status == ProcessStatus::Exited || status == ProcessStatus::Crashed,
        "expected Exited/Crashed, got {:?}",
        status
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_process_exit_detection() {
    let registry = test_registry();
    let pm = ProcessManager::new(Arc::clone(&registry));
    pm.spawn_agent("task-exit", &echo_config(), &worktree_path(), None, None)
        .await
        .unwrap();

    // Close the ConPTY so the short-lived process can exit.
    registry.remove_session("task-exit");

    // Poll until the monitor detects exit.
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let entry = pm.processes.get("task-exit").unwrap();
        if entry.status != ProcessStatus::Running {
            break;
        }
    }

    let entry = pm.processes.get("task-exit").unwrap();
    assert!(
        entry.status == ProcessStatus::Exited || entry.status == ProcessStatus::Crashed,
        "expected Exited/Crashed, got {:?}",
        entry.status
    );
    assert!(entry.exited_at.is_some());
}

#[tokio::test]
async fn test_spawn_with_resume() {
    let pm = ProcessManager::new(test_registry());
    let mut config = long_running_config();
    config.resume_args = Some(vec!["--resume".to_string()]);

    let managed = pm
        .spawn_agent(
            "task-resume",
            &config,
            &worktree_path(),
            None,
            Some("550e8400-e29b-41d4-a716-446655440000"),
        )
        .await
        .unwrap();

    assert_eq!(managed.status, ProcessStatus::Running);
    assert_eq!(
        managed.agent_session_id,
        Some("550e8400-e29b-41d4-a716-446655440000".to_string())
    );

    // The session detector should have the ID set
    assert_eq!(
        managed.session_detector.session_id(),
        Some("550e8400-e29b-41d4-a716-446655440000".to_string())
    );

    // Verify spawn config stored resume info
    let cfg = pm.spawn_configs.get("task-resume").unwrap();
    assert_eq!(
        cfg.resume_session_id,
        Some("550e8400-e29b-41d4-a716-446655440000".to_string())
    );
    assert_eq!(cfg.resume_args, vec!["--resume".to_string()]);

    pm.stop_agent("task-resume", true).await.unwrap();
}

#[tokio::test]
async fn test_resume_agent() {
    let pm = ProcessManager::new(test_registry());
    let mut config = long_running_config();
    config.resume_args = Some(vec!["--resume".to_string()]);

    // Initial spawn with a session ID
    pm.spawn_agent(
        "task-ra",
        &config,
        &worktree_path(),
        None,
        Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
    )
    .await
    .unwrap();

    // Resume the agent
    let resumed = pm.resume_agent("task-ra").await.unwrap();
    assert_eq!(resumed.status, ProcessStatus::Running);
    assert_eq!(
        resumed.agent_session_id,
        Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string())
    );

    pm.stop_agent("task-ra", true).await.unwrap();
}

#[test]
fn test_task_model_session_id() {
    use herd_core::model::task::Task;

    let task = Task::new("test", uuid::Uuid::new_v4(), "feature/test");
    assert!(task.agent_session_id.is_none());
}
