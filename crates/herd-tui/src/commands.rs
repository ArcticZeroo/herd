//! CLI subcommand handlers for non-TUI workflows.

use anyhow::{Context, Result};
use tonic::Request;

use herd_proto::agent_service_client::AgentServiceClient;
use herd_proto::daemon_service_client::DaemonServiceClient;
use herd_proto::task_service_client::TaskServiceClient;
use herd_proto::{
    CreateTaskRequest, ListTasksRequest, RestartAgentRequest, SearchTasksRequest,
    StopAgentRequest, TaskStatus as ProtoTaskStatus,
};

/// `herd status` — show daemon info + task summary.
pub async fn run_status(endpoint: &str) -> Result<()> {
    let mut daemon = DaemonServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let info = daemon
        .get_daemon_info(())
        .await
        .context("GetDaemonInfo RPC failed")?
        .into_inner();

    let hours = info.uptime_secs / 3600;
    let minutes = (info.uptime_secs % 3600) / 60;

    let mut task_client = TaskServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let tasks = task_client
        .list_tasks(Request::new(ListTasksRequest {
            project_id: None,
            statuses: vec![],
        }))
        .await
        .context("ListTasks RPC failed")?
        .into_inner()
        .tasks;

    let active = tasks
        .iter()
        .filter(|t| t.status == ProtoTaskStatus::Active as i32)
        .count();
    let paused = tasks
        .iter()
        .filter(|t| t.status == ProtoTaskStatus::Paused as i32)
        .count();
    let done = tasks
        .iter()
        .filter(|t| t.status == ProtoTaskStatus::Done as i32)
        .count();

    println!(
        "Daemon: running (uptime: {}h {:02}m, version: {})",
        hours, minutes, info.version
    );
    println!("Tasks: {} active, {} paused, {} done", active, paused, done);

    Ok(())
}

/// `herd new` — create a task from CLI.
pub async fn run_new(
    endpoint: &str,
    project_name: &str,
    branch: Option<&str>,
    prompt: Option<&str>,
) -> Result<()> {
    let mut task_client = TaskServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let branch = branch.unwrap_or("main").to_string();
    let description = prompt.unwrap_or_default().to_string();

    let task = task_client
        .create_task(Request::new(CreateTaskRequest {
            project_id: String::new(),
            title: project_name.to_string(),
            description,
            branch,
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        }))
        .await
        .context("CreateTask RPC failed")?
        .into_inner();

    println!("Created task: {}", task.id);

    Ok(())
}

/// `herd resume <task-id>` — restart a paused task's agent.
pub async fn run_resume(endpoint: &str, task_id: &str) -> Result<()> {
    let mut agent_client = AgentServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let status = agent_client
        .restart_agent(Request::new(RestartAgentRequest {
            agent_id: task_id.to_string(),
        }))
        .await
        .context("RestartAgent RPC failed")?
        .into_inner();

    let state = match status.process_status {
        2 => "running",
        _ => "started",
    };

    println!("Agent for task {} is now {}", task_id, state);

    Ok(())
}

/// `herd stop <task-id>` — stop a task's agent.
pub async fn run_stop(endpoint: &str, task_id: &str) -> Result<()> {
    let mut agent_client = AgentServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    agent_client
        .stop_agent(Request::new(StopAgentRequest {
            agent_id: task_id.to_string(),
            force: false,
        }))
        .await
        .context("StopAgent RPC failed")?;

    println!("Stopped agent for task {}", task_id);

    Ok(())
}

/// `herd delete <task_id>` — delete a task from CLI.
pub async fn run_delete(endpoint: &str, task_id: &str) -> Result<()> {
    let mut task_client = TaskServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    task_client
        .delete_task(Request::new(herd_proto::DeleteTaskRequest {
            id: task_id.to_string(),
            force: false,
        }))
        .await
        .context("DeleteTask RPC failed")?;

    println!("Deleted task {}", task_id);

    Ok(())
}

/// `herd search <query>` — search tasks from CLI.
pub async fn run_search(endpoint: &str, query: &str) -> Result<()> {
    let mut task_client = TaskServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let tasks = task_client
        .search_tasks(Request::new(SearchTasksRequest {
            query: query.to_string(),
            project_id: None,
            limit: 50,
        }))
        .await
        .context("SearchTasks RPC failed")?
        .into_inner()
        .tasks;

    if tasks.is_empty() {
        println!("No tasks matching \"{}\".", query);
        return Ok(());
    }

    println!(
        "{:<12} {:<14} {:<30} {:<10} {:<20}",
        "ID", "PROJECT", "TITLE", "STATUS", "BRANCH"
    );
    println!("{}", "-".repeat(86));

    for task in &tasks {
        let short_id = if task.id.len() > 10 {
            &task.id[..10]
        } else {
            &task.id
        };

        let status = match ProtoTaskStatus::try_from(task.status) {
            Ok(ProtoTaskStatus::Pending) => "pending",
            Ok(ProtoTaskStatus::Active) => "active",
            Ok(ProtoTaskStatus::Paused) => "paused",
            Ok(ProtoTaskStatus::Done) => "done",
            Ok(ProtoTaskStatus::Failed) => "failed",
            _ => "unknown",
        };

        let project_id = if task.project_id.len() > 12 {
            &task.project_id[..12]
        } else {
            &task.project_id
        };

        let title = if task.title.len() > 28 {
            format!("{}…", &task.title[..27])
        } else {
            task.title.clone()
        };

        println!(
            "{:<12} {:<14} {:<30} {:<10} {:<20}",
            short_id, project_id, title, status, task.branch
        );
    }

    println!("\n{} result(s)", tasks.len());
    Ok(())
}
