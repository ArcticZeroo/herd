use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use herd_proto::daemon_service_client::DaemonServiceClient;
use herd_proto::project_service_client::ProjectServiceClient;
use herd_proto::task_service_client::TaskServiceClient;
use herd_proto::agent_service_client::AgentServiceClient;
use herd_proto::{
    CreateProjectRequest, CreateTaskRequest, DeleteProjectRequest, GetProjectRequest,
    ListProjectsRequest, ListTasksRequest, GetTaskRequest, SearchTasksRequest,
    StartTaskRequest, PauseTaskRequest, CompleteTaskRequest,
    GetAgentStatusRequest, AddGitRootRequest,
};
use tonic::transport::Server;

use herd_proto::agent_service_server::AgentServiceServer;
use herd_proto::daemon_service_server::DaemonServiceServer;
use herd_proto::project_service_server::ProjectServiceServer;
use herd_proto::task_service_server::TaskServiceServer;

use crate::agent::ProcessManager;
use crate::db::Database;
use crate::grpc::agent::AgentServiceImpl;
use crate::grpc::daemon::DaemonServiceImpl;
use crate::grpc::project::ProjectServiceImpl;
use crate::grpc::state::AppState;
use crate::grpc::task::TaskServiceImpl;
use crate::pty::PtyRegistry;

/// Create a test AppState with in-memory DB and real PtyRegistry/ProcessManager.
fn test_state() -> Arc<AppState> {
    let db = Arc::new(Database::in_memory().unwrap());
    let pty_registry = Arc::new(PtyRegistry::new());
    let process_manager = Arc::new(ProcessManager::new(Arc::clone(&pty_registry)));

    let (shutdown_tx, _) = tokio::sync::broadcast::channel(1);
    Arc::new(AppState {
        db,
        process_manager,
        pty_registry,
        config: Arc::new(herd_core::config::HerdConfig::default()),
        start_time: Instant::now(),
        shutdown_flag: AtomicBool::new(false),
        shutdown_tx,
        log_broadcast: crate::log_broadcast::LogBroadcast::new(64),
    })
}

/// Spawn a gRPC server on a random port and return the address it bound to.
async fn spawn_test_server(state: Arc<AppState>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let project_svc = ProjectServiceServer::new(ProjectServiceImpl::new(Arc::clone(&state)));
    let task_svc = TaskServiceServer::new(TaskServiceImpl::new(Arc::clone(&state)));
    let agent_svc = AgentServiceServer::new(AgentServiceImpl::new(Arc::clone(&state)));
    let daemon_svc = DaemonServiceServer::new(DaemonServiceImpl::new(Arc::clone(&state)));

    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);

    tokio::spawn(async move {
        Server::builder()
            .add_service(project_svc)
            .add_service(task_svc)
            .add_service(agent_svc)
            .add_service(daemon_svc)
            .serve_with_incoming(incoming)
            .await
            .unwrap();
    });

    // Give the server a moment to start.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    addr
}

fn endpoint(addr: SocketAddr) -> String {
    format!("http://{addr}")
}

#[tokio::test]
async fn test_project_crud_via_grpc() {
    let state = test_state();
    let addr = spawn_test_server(state).await;
    let mut client = ProjectServiceClient::connect(endpoint(addr)).await.unwrap();

    // Create
    let resp = client
        .create_project(CreateProjectRequest {
            name: "my-project".into(),
            repo_path: "/repo/test".into(),
            description: "A test project".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let project = resp.into_inner();
    assert_eq!(project.name, "my-project");
    assert_eq!(project.repo_path, "/repo/test");
    assert!(!project.id.is_empty());

    // Get
    let resp = client
        .get_project(GetProjectRequest {
            id: project.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(resp.into_inner().name, "my-project");

    // List
    let resp = client
        .list_projects(ListProjectsRequest {})
        .await
        .unwrap();
    assert_eq!(resp.into_inner().projects.len(), 1);

    // Delete
    client
        .delete_project(DeleteProjectRequest {
            id: project.id.clone(),
        })
        .await
        .unwrap();

    // Verify deleted
    let resp = client
        .list_projects(ListProjectsRequest {})
        .await
        .unwrap();
    assert_eq!(resp.into_inner().projects.len(), 0);
}

#[tokio::test]
async fn test_task_crud_via_grpc() {
    let state = test_state();
    // Create a project first via DB (to have a valid project_id).
    let project = state.db.create_project("proj", "/repo", "", "", &[], "").unwrap();
    let addr = spawn_test_server(state).await;
    let mut client = TaskServiceClient::connect(endpoint(addr)).await.unwrap();

    // Create task
    let resp = client
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Fix bug".into(),
            description: "Something is broken".into(),
            branch: "fix/bug-1".into(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap();
    let task = resp.into_inner();
    assert_eq!(task.title, "Fix bug");
    assert_eq!(task.branch, "fix/bug-1");

    // Get task
    let resp = client
        .get_task(GetTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(resp.into_inner().title, "Fix bug");

    // List tasks
    let resp = client
        .list_tasks(ListTasksRequest {
            project_id: Some(project.id.clone()),
            statuses: vec![],
        })
        .await
        .unwrap();
    assert_eq!(resp.into_inner().tasks.len(), 1);

    // Create another task for search
    client
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "Implement auth".into(),
            description: "JWT tokens".into(),
            branch: String::new(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap();

    // Search tasks
    let resp = client
        .search_tasks(SearchTasksRequest {
            query: "auth".into(),
            project_id: None,
            limit: 10,
        })
        .await
        .unwrap();
    let results = resp.into_inner().tasks;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].title, "Implement auth");
}

#[tokio::test]
async fn test_task_status_updates() {
    let state = test_state();
    let project = state.db.create_project("proj", "/repo", "", "", &[], "").unwrap();
    let addr = spawn_test_server(state).await;
    let mut client = TaskServiceClient::connect(endpoint(addr)).await.unwrap();

    // Create task — daemon launches full lifecycle (provision + spawn),
    // but test has no project config so it ends up Failed with a status_message.
    let resp = client
        .create_task(CreateTaskRequest {
            project_id: project.id.clone(),
            title: "My task".into(),
            description: String::new(),
            branch: String::new(),
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        })
        .await
        .unwrap();
    let task = resp.into_inner();
    assert_eq!(task.status, herd_proto::TaskStatus::Failed as i32);

    // Pause task
    let resp = client
        .pause_task(PauseTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(resp.into_inner().status, herd_proto::TaskStatus::Paused as i32);

    // Resume via start_task — will also fail (no config), so stays Failed
    let resp = client
        .start_task(StartTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(resp.into_inner().status, herd_proto::TaskStatus::Failed as i32);

    // Complete task
    let resp = client
        .complete_task(CompleteTaskRequest {
            id: task.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(resp.into_inner().status, herd_proto::TaskStatus::Done as i32);
}

#[tokio::test]
async fn test_daemon_ping() {
    let state = test_state();
    let addr = spawn_test_server(state).await;
    let mut client = DaemonServiceClient::connect(endpoint(addr)).await.unwrap();

    let resp = client.ping(()).await;
    assert!(resp.is_ok());
}

#[tokio::test]
async fn test_daemon_info() {
    let state = test_state();
    let addr = spawn_test_server(state).await;
    let mut client = DaemonServiceClient::connect(endpoint(addr)).await.unwrap();

    let resp = client.get_daemon_info(()).await.unwrap();
    let info = resp.into_inner();
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(info.active_agents, 0);
}

#[tokio::test]
async fn test_agent_status() {
    let state = test_state();
    let addr = spawn_test_server(state).await;
    let mut client = AgentServiceClient::connect(endpoint(addr)).await.unwrap();

    // Get status for nonexistent agent should return NotFound.
    let resp = client
        .get_agent_status(GetAgentStatusRequest {
            agent_id: "nonexistent-agent".into(),
        })
        .await;
    assert!(resp.is_err());
    let status = resp.unwrap_err();
    assert_eq!(status.code(), tonic::Code::NotFound);
}

#[tokio::test]
async fn test_add_git_root_via_grpc() {
    let state = test_state();
    let addr = spawn_test_server(state).await;
    let mut client = ProjectServiceClient::connect(endpoint(addr)).await.unwrap();

    // Create a project
    let project = client
        .create_project(CreateProjectRequest {
            name: "checkout-test".into(),
            repo_path: "/repo/checkout".into(),
            description: String::new(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();

    assert!(project.git_roots.is_empty());

    // Add a checkout
    let updated = client
        .add_git_root(AddGitRootRequest {
            project_id: project.id.clone(),
            git_root_path: "/local/checkout1".into(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(updated.git_roots, vec!["/local/checkout1"]);

    // Add another checkout
    let updated = client
        .add_git_root(AddGitRootRequest {
            project_id: project.id.clone(),
            git_root_path: "/local/checkout2".into(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(updated.git_roots, vec!["/local/checkout1", "/local/checkout2"]);

    // Adding duplicate should be idempotent
    let updated = client
        .add_git_root(AddGitRootRequest {
            project_id: project.id.clone(),
            git_root_path: "/local/checkout1".into(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(updated.git_roots, vec!["/local/checkout1", "/local/checkout2"]);

    // Verify via get
    let fetched = client
        .get_project(GetProjectRequest {
            id: project.id.clone(),
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(fetched.git_roots, vec!["/local/checkout1", "/local/checkout2"]);
}

#[tokio::test]
async fn test_add_git_root_nonexistent_project() {
    let state = test_state();
    let addr = spawn_test_server(state).await;
    let mut client = ProjectServiceClient::connect(endpoint(addr)).await.unwrap();

    let resp = client
        .add_git_root(AddGitRootRequest {
            project_id: "nonexistent-id".into(),
            git_root_path: "/path".into(),
        })
        .await;

    assert!(resp.is_err());
    assert_eq!(resp.unwrap_err().code(), tonic::Code::NotFound);
}
