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

/// `herd new` v2 — create a task with auto-detect project from cwd.
pub async fn run_new_v2(
    endpoint: &str,
    description: &str,
    project_name: Option<&str>,
    branch: Option<&str>,
    prompt: Option<&str>,
) -> Result<()> {
    use crate::client::{DaemonClient, DaemonConfig};
    use crate::daemon_lifecycle;

    // Ensure daemon is running
    daemon_lifecycle::ensure_daemon(endpoint).await?;

    let config = DaemonConfig { endpoint: endpoint.to_string() };
    let client = DaemonClient::connect(config).await?;

    let projects = client.list_projects().await?;

    if projects.is_empty() {
        anyhow::bail!("No projects registered. Use `herd register` first.");
    }

    // Resolve project
    let project = if let Some(name) = project_name {
        projects.iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .with_context(|| format!("No project named '{}'. Available: {}", name,
                projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")))?
    } else {
        // Try auto-detect from cwd
        let cwd = std::env::current_dir()
            .context("could not determine working directory")?;
        let cwd_str = cwd.to_string_lossy().to_lowercase();

        let matches: Vec<_> = projects.iter()
            .filter(|p| cwd_str.contains(&p.name.to_lowercase()))
            .collect();

        match matches.len() {
            0 => {
                if projects.len() == 1 {
                    &projects[0]
                } else {
                    // Show available projects and bail
                    eprintln!("Could not auto-detect project from cwd.");
                    eprintln!("Available projects:");
                    for p in &projects {
                        eprintln!("  - {}", p.name);
                    }
                    anyhow::bail!("Specify project with --project <name>");
                }
            }
            1 => matches[0],
            _ => {
                // Multiple matches — pick the most specific (longest name match)
                matches.iter()
                    .max_by_key(|p| p.name.len())
                    .unwrap()
            }
        }
    };

    // Create task
    let mut task_client = TaskServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let branch = branch.unwrap_or(&project.main_branch).to_string();

    let task = task_client
        .create_task(Request::new(CreateTaskRequest {
            project_id: project.id.to_string(),
            title: description.to_string(),
            description: prompt.unwrap_or_default().to_string(),
            branch,
            agent_config: None,
            worktree_path: String::new(),
            agent_session_id: String::new(),
        }))
        .await
        .context("CreateTask RPC failed")?
        .into_inner();

    eprintln!("Created task '{}' in project '{}'", description, project.name);
    eprintln!("Task ID: {}", task.id);
    eprintln!("Use `herd` to open it, or `herd open {}` directly.", task.id);

    Ok(())
}

/// Pure function to resolve a project from a list by name or by matching a cwd path.
///
/// Returns the index of the matched project, or an error message.
pub(crate) fn resolve_project_index(
    projects: &[herd_core::model::Project],
    project_name: Option<&str>,
    cwd_lowercase: Option<&str>,
) -> std::result::Result<usize, String> {
    if let Some(name) = project_name {
        projects.iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                let available = projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
                format!("No project named '{}'. Available: {}", name, available)
            })
    } else if let Some(cwd_str) = cwd_lowercase {
        let matches: Vec<usize> = projects.iter().enumerate()
            .filter(|(_, p)| cwd_str.contains(&p.name.to_lowercase()))
            .map(|(i, _)| i)
            .collect();

        match matches.len() {
            0 => {
                if projects.len() == 1 {
                    Ok(0)
                } else {
                    Err("Could not auto-detect project from cwd".to_string())
                }
            }
            1 => Ok(matches[0]),
            _ => {
                // Multiple matches — pick the most specific (longest name match)
                Ok(*matches.iter()
                    .max_by_key(|&&i| projects[i].name.len())
                    .unwrap())
            }
        }
    } else {
        if projects.len() == 1 {
            Ok(0)
        } else {
            Err("Could not determine project".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use herd_core::model::Project;

    #[test]
    fn test_resolve_by_name_exact() {
        let p1 = Project::new("alpha");
        let p2 = Project::new("beta");
        let projects = vec![p1, p2];

        assert_eq!(resolve_project_index(&projects, Some("alpha"), None).unwrap(), 0);
        assert_eq!(resolve_project_index(&projects, Some("beta"), None).unwrap(), 1);
    }

    #[test]
    fn test_resolve_by_name_case_insensitive() {
        let p1 = Project::new("MyProject");
        let projects = vec![p1];

        assert_eq!(resolve_project_index(&projects, Some("myproject"), None).unwrap(), 0);
        assert_eq!(resolve_project_index(&projects, Some("MYPROJECT"), None).unwrap(), 0);
    }

    #[test]
    fn test_resolve_by_name_not_found() {
        let p1 = Project::new("alpha");
        let projects = vec![p1];

        let err = resolve_project_index(&projects, Some("beta"), None).unwrap_err();
        assert!(err.contains("No project named 'beta'"));
        assert!(err.contains("alpha"));
    }

    #[test]
    fn test_resolve_by_cwd_single_match() {
        let p1 = Project::new("alpha");
        let p2 = Project::new("beta");
        let projects = vec![p1, p2];

        let idx = resolve_project_index(&projects, None, Some("c:\\users\\me\\alpha\\src")).unwrap();
        assert_eq!(idx, 0);
    }

    #[test]
    fn test_resolve_by_cwd_no_match_single_project() {
        let p1 = Project::new("alpha");
        let projects = vec![p1];

        // No match in cwd, but only one project → falls back to it
        let idx = resolve_project_index(&projects, None, Some("c:\\users\\me\\other")).unwrap();
        assert_eq!(idx, 0);
    }

    #[test]
    fn test_resolve_by_cwd_no_match_multiple_projects() {
        let p1 = Project::new("alpha");
        let p2 = Project::new("beta");
        let projects = vec![p1, p2];

        let err = resolve_project_index(&projects, None, Some("c:\\users\\me\\other")).unwrap_err();
        assert!(err.contains("Could not auto-detect"));
    }

    #[test]
    fn test_resolve_by_cwd_multiple_matches_picks_longest() {
        let p1 = Project::new("app");
        let p2 = Project::new("app-backend");
        let projects = vec![p1, p2];

        // Both "app" and "app-backend" match "app-backend"
        let idx = resolve_project_index(&projects, None, Some("c:\\projects\\app-backend\\src")).unwrap();
        assert_eq!(idx, 1); // picks "app-backend" (longer)
    }

    #[test]
    fn test_resolve_no_cwd_single_project() {
        let p1 = Project::new("only");
        let projects = vec![p1];

        let idx = resolve_project_index(&projects, None, None).unwrap();
        assert_eq!(idx, 0);
    }

    #[test]
    fn test_resolve_no_cwd_multiple_projects_fails() {
        let p1 = Project::new("alpha");
        let p2 = Project::new("beta");
        let projects = vec![p1, p2];

        let err = resolve_project_index(&projects, None, None).unwrap_err();
        assert!(err.contains("Could not determine"));
    }
}
