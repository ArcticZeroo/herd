//! End-to-end tests that exercise the real agent lifecycle with actual git repos
//! and mock agent processes.
//!
//! These tests are gated behind the `e2e-tests` feature flag because they:
//! - Create real git repos on disk (temp dirs)
//! - Spawn real processes (mock agents)
//! - Take longer than unit tests
//!
//! Run with: `cargo test --features e2e-tests -p herd-daemon e2e`

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use herd_proto::project_service_client::ProjectServiceClient;
use herd_proto::task_service_client::TaskServiceClient;
use herd_proto::{
    CompleteTaskRequest, CreateProjectRequest, CreateTaskRequest,
    PauseTaskRequest, StartTaskRequest,
};
use tempfile::TempDir;
use tokio::sync::broadcast;
use tonic::transport::Channel;

use herd_core::config::{DefaultsConfig, HerdConfig, ProjectConfig};

use crate::agent::ProcessManager;
use crate::db::Database;
use crate::grpc::server::run_server;
use crate::grpc::state::AppState;
use crate::pty::PtyRegistry;

// ─── Helpers ────────────────────────────────────────────────────────

/// Create a real git repo in a temp dir with an initial commit on `main`.
async fn create_test_git_repo(dir: &std::path::Path) {
    run_git(dir, &["init", "-b", "main"]).await;
    run_git(dir, &["config", "user.email", "test@test.com"]).await;
    run_git(dir, &["config", "user.name", "Test"]).await;

    // Create an initial commit so `main` branch exists
    let file = dir.join("README.md");
    tokio::fs::write(&file, "# Test Repo\n").await.unwrap();
    run_git(dir, &["add", "."]).await;
    run_git(dir, &["commit", "-m", "initial"]).await;
}

async fn run_git(cwd: &std::path::Path, args: &[&str]) {
    let output = tokio::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .unwrap();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        panic!(
            "git {} failed in {}: {}",
            args.join(" "),
            cwd.display(),
            stderr
        );
    }
}

/// Create a mock agent script that just sleeps for a while then exits.
/// Returns the path to the script.
fn create_mock_agent(dir: &std::path::Path) -> PathBuf {
    let script_path = dir.join("mock-agent.bat");
    // Windows batch script: echo a message to stdout, then wait
    std::fs::write(
        &script_path,
        "@echo off\r\necho Mock agent started\r\nping -n 30 127.0.0.1 >nul\r\n",
    )
    .unwrap();
    script_path
}

/// Spin up a test server with a custom HerdConfig.
async fn setup_e2e_server(
    config: HerdConfig,
) -> (
    ProjectServiceClient<Channel>,
    TaskServiceClient<Channel>,
    Arc<AppState>,
    broadcast::Sender<()>,
) {
    let db = Arc::new(Database::in_memory().unwrap());
    let pty_registry = Arc::new(PtyRegistry::new());
    let process_manager = Arc::new(ProcessManager::new(Arc::clone(&pty_registry)));

    let (shutdown_tx, shutdown_rx) = broadcast::channel::<()>(1);
    let state = Arc::new(AppState {
        db,
        process_manager,
        pty_registry,
        config: Arc::new(config),
        start_time: Instant::now(),
        shutdown_flag: AtomicBool::new(false),
        shutdown_tx: shutdown_tx.clone(),
        log_broadcast: crate::log_broadcast::LogBroadcast::new(64),
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    drop(listener);

    let server_state = Arc::clone(&state);
    tokio::spawn(async move {
        run_server(server_state, addr, Some(shutdown_rx))
            .await
            .unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let endpoint = format!("http://{addr}");
    let project_client = ProjectServiceClient::connect(endpoint.clone()).await.unwrap();
    let task_client = TaskServiceClient::connect(endpoint).await.unwrap();

    (project_client, task_client, state, shutdown_tx)
}

// ─── Tests ──────────────────────────────────────────────────────────

/// Test that creating a task with a real git root provisions a worktree on disk.
#[tokio::test]
async fn e2e_task_creates_worktree() {
    let tmp = TempDir::new().unwrap();
    let repo_dir = tmp.path().join("my-repo");
    tokio::fs::create_dir_all(&repo_dir).await.unwrap();
    create_test_git_repo(&repo_dir).await;

    // Create a mock agent script in the temp dir
    let mock_agent = create_mock_agent(tmp.path());

    let config = HerdConfig {
        defaults: DefaultsConfig {
            agent_command: vec![mock_agent.to_string_lossy().to_string()],
            main_branch: "main".to_string(),
            ..Default::default()
        },
        projects: vec![ProjectConfig {
            name: "test-project".to_string(),
            git_roots: vec![repo_dir.clone()],
            main_branch: Some("main".to_string()),
            ..default_project_config()
        }],
    };

    let (mut projects, mut tasks, state, _shutdown) = setup_e2e_server(config).await;

    // Create the project in the DB with git_roots
    let project = projects
        .create_project(CreateProjectRequest {
            name: "test-project".into(),
            repo_path: repo_dir.to_string_lossy().to_string(),
            description: "E2E test".into(),
            git_roots: vec![repo_dir.to_string_lossy().to_string()],
            main_branch: "main".into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();

    // Create a task — this should provision a worktree and spawn the mock agent
    let task = tasks
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Feature work".into(),
            description: "Do some feature work".into(),
            branch: "feature/e2e-test".into(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(task.status, herd_proto::TaskStatus::Active as i32);

    // Verify worktree was created on disk
    let expected_wt_dir = repo_dir
        .parent()
        .unwrap()
        .join("my-repo--feature-e2e-test");
    assert!(
        expected_wt_dir.exists(),
        "Worktree dir should exist at {}",
        expected_wt_dir.display()
    );
    assert!(
        expected_wt_dir.join("README.md").exists(),
        "Worktree should contain files from the repo"
    );

    // Verify the task has worktree_path set in the DB
    let db_task = state.db.get_task(&task.id).unwrap().unwrap();
    assert!(
        db_task.worktree_path.is_some(),
        "Task should have worktree_path set"
    );
    assert_eq!(
        db_task.worktree_path.as_deref().unwrap(),
        expected_wt_dir.to_string_lossy().as_ref()
    );

    // Verify the agent process is running
    let agent_status = state.process_manager.get_status(&task.id);
    assert!(
        agent_status.is_some(),
        "Agent process should be registered"
    );

    // Clean up: stop agent
    let _ = state.process_manager.stop_agent(&task.id, true).await;
}

/// Test the adopt flow: creating a task with a pre-existing worktree_path
/// skips provisioning and goes straight to agent spawn.
#[tokio::test]
async fn e2e_adopt_with_existing_worktree() {
    let tmp = TempDir::new().unwrap();
    let repo_dir = tmp.path().join("existing-repo");
    tokio::fs::create_dir_all(&repo_dir).await.unwrap();
    create_test_git_repo(&repo_dir).await;

    let mock_agent = create_mock_agent(tmp.path());

    let config = HerdConfig {
        defaults: DefaultsConfig {
            agent_command: vec![mock_agent.to_string_lossy().to_string()],
            main_branch: "main".to_string(),
            ..Default::default()
        },
        projects: vec![ProjectConfig {
            name: "adopt-project".to_string(),
            git_roots: vec![repo_dir.clone()],
            main_branch: Some("main".to_string()),
            ..default_project_config()
        }],
    };

    let (mut projects, mut tasks, state, _shutdown) = setup_e2e_server(config).await;

    let project = projects
        .create_project(CreateProjectRequest {
            name: "adopt-project".into(),
            repo_path: repo_dir.to_string_lossy().to_string(),
            description: String::new(),
            git_roots: vec![repo_dir.to_string_lossy().to_string()],
            main_branch: "main".into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();

    // Create task WITH worktree_path already set (adopt flow)
    let task = tasks
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Adopted task".into(),
            description: "From external session".into(),
            branch: String::new(),
            agent_config: None,
            worktree_path: repo_dir.to_string_lossy().to_string(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(task.status, herd_proto::TaskStatus::Active as i32);

    // Verify no NEW worktree was created — the original repo_dir is used directly
    let db_task = state.db.get_task(&task.id).unwrap().unwrap();
    assert_eq!(
        db_task.worktree_path.as_deref().unwrap(),
        repo_dir.to_string_lossy().as_ref()
    );

    // Agent should be running in the existing dir
    assert!(state.process_manager.get_status(&task.id).is_some());

    let _ = state.process_manager.stop_agent(&task.id, true).await;
}

/// Test full lifecycle: create → pause (stops agent) → resume (re-spawns) → complete.
#[tokio::test]
async fn e2e_full_task_lifecycle_with_agent() {
    let tmp = TempDir::new().unwrap();
    let repo_dir = tmp.path().join("lifecycle-repo");
    tokio::fs::create_dir_all(&repo_dir).await.unwrap();
    create_test_git_repo(&repo_dir).await;

    let mock_agent = create_mock_agent(tmp.path());

    let config = HerdConfig {
        defaults: DefaultsConfig {
            agent_command: vec![mock_agent.to_string_lossy().to_string()],
            main_branch: "main".to_string(),
            ..Default::default()
        },
        projects: vec![ProjectConfig {
            name: "lifecycle-project".to_string(),
            git_roots: vec![repo_dir.clone()],
            main_branch: Some("main".to_string()),
            ..default_project_config()
        }],
    };

    let (mut projects, mut tasks, state, _shutdown) = setup_e2e_server(config).await;

    let project = projects
        .create_project(CreateProjectRequest {
            name: "lifecycle-project".into(),
            repo_path: repo_dir.to_string_lossy().to_string(),
            description: String::new(),
            git_roots: vec![repo_dir.to_string_lossy().to_string()],
            main_branch: "main".into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();

    // 1. Create → Active with agent
    let task = tasks
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Lifecycle test".into(),
            description: String::new(),
            branch: "feature/lifecycle".into(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(task.status, herd_proto::TaskStatus::Active as i32);
    assert!(
        state.process_manager.get_status(&task.id).is_some(),
        "Agent should be running after create"
    );

    // 2. Pause → Paused, agent stopped
    let paused = tasks
        .pause_task(PauseTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(paused.status, herd_proto::TaskStatus::Paused as i32);
    // Give a moment for process cleanup
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    // Agent process should be gone from the manager
    // (Note: the ProcessManager may keep the entry with Stopped status)

    // 3. Resume → Active with agent re-spawned
    let resumed = tasks
        .start_task(StartTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(resumed.status, herd_proto::TaskStatus::Active as i32);
    assert!(
        state.process_manager.get_status(&task.id).is_some(),
        "Agent should be re-running after resume"
    );

    // 4. Complete → Done, agent stopped
    let done = tasks
        .complete_task(CompleteTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(done.status, herd_proto::TaskStatus::Done as i32);
}

/// Test that when a project has no git roots configured, the task creation
/// still succeeds but reports a meaningful status_message.
#[tokio::test]
async fn e2e_task_no_git_roots_reports_status() {
    let config = HerdConfig {
        defaults: DefaultsConfig {
            agent_command: vec!["nonexistent-agent".to_string()],
            ..Default::default()
        },
        projects: vec![ProjectConfig {
            name: "empty-project".to_string(),
            git_roots: vec![],
            ..default_project_config()
        }],
    };

    let (mut projects, mut tasks, _state, _shutdown) = setup_e2e_server(config).await;

    let project = projects
        .create_project(CreateProjectRequest {
            name: "empty-project".into(),
            repo_path: "/nonexistent".into(),
            description: String::new(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();

    let task = tasks
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Doomed task".into(),
            description: String::new(),
            branch: "feature/doom".into(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap()
        .into_inner();

    // Task should still be created (not an error), but active with a warning
    assert_eq!(task.status, herd_proto::TaskStatus::Active as i32);
    assert!(
        !task.status_message.is_empty(),
        "Should have a status_message explaining why agent didn't start: got '{}'",
        task.status_message
    );
}

/// Test setup_commands run inside the worktree during provisioning.
#[tokio::test]
async fn e2e_setup_commands_run_in_worktree() {
    let tmp = TempDir::new().unwrap();
    let repo_dir = tmp.path().join("setup-repo");
    tokio::fs::create_dir_all(&repo_dir).await.unwrap();
    create_test_git_repo(&repo_dir).await;

    let mock_agent = create_mock_agent(tmp.path());
    let sentinel_name = "setup-ran.txt";

    // Setup command that creates a sentinel file
    let setup_cmd = if cfg!(windows) {
        format!("echo done > {sentinel_name}")
    } else {
        format!("echo done > {sentinel_name}")
    };

    let config = HerdConfig {
        defaults: DefaultsConfig {
            agent_command: vec![mock_agent.to_string_lossy().to_string()],
            main_branch: "main".to_string(),
            setup_commands: vec![setup_cmd],
            ..Default::default()
        },
        projects: vec![ProjectConfig {
            name: "setup-project".to_string(),
            git_roots: vec![repo_dir.clone()],
            main_branch: Some("main".to_string()),
            ..default_project_config()
        }],
    };

    let (mut projects, mut tasks, state, _shutdown) = setup_e2e_server(config).await;

    let project = projects
        .create_project(CreateProjectRequest {
            name: "setup-project".into(),
            repo_path: repo_dir.to_string_lossy().to_string(),
            description: String::new(),
            git_roots: vec![repo_dir.to_string_lossy().to_string()],
            main_branch: "main".into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();

    let task = tasks
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Setup test".into(),
            description: String::new(),
            branch: "feature/setup".into(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap()
        .into_inner();

    // Verify the setup command ran by checking for the sentinel file
    let db_task = state.db.get_task(&task.id).unwrap().unwrap();
    let wt_path = PathBuf::from(db_task.worktree_path.unwrap());
    let sentinel = wt_path.join(sentinel_name);
    assert!(
        sentinel.exists(),
        "Setup command should have created {} in {}",
        sentinel_name,
        wt_path.display()
    );

    let _ = state.process_manager.stop_agent(&task.id, true).await;
}

// ─── Config Helpers ─────────────────────────────────────────────────

fn default_project_config() -> ProjectConfig {
    ProjectConfig {
        name: String::new(),
        remote_url: None,
        main_branch: None,
        setup_commands: vec![],
        agent_command: None,
        agent_type: None,
        working_dir: None,
        admin_required: false,
        max_worktrees: None,
        git_roots: vec![],
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands: vec![],
        auto_cleanup: None,
    }
}
