//! Quick non-TUI task listing for `herd list`.

use anyhow::{Context, Result};
use tonic::Request;

use herd_proto::task_service_client::TaskServiceClient;
use herd_proto::{ListTasksRequest, TaskStatus as ProtoTaskStatus};

pub async fn run_list(endpoint: &str, project: Option<&str>, active_only: bool) -> Result<()> {
    let mut client = TaskServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let mut statuses = vec![];
    if active_only {
        statuses.push(ProtoTaskStatus::Active.into());
    }

    let resp = client
        .list_tasks(Request::new(ListTasksRequest {
            project_id: project.map(|s| s.to_string()),
            statuses,
        }))
        .await
        .context("ListTasks RPC failed")?;

    let tasks = resp.into_inner().tasks;

    if tasks.is_empty() {
        println!("No tasks found.");
        return Ok(());
    }

    // Print header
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

    println!("\n{} task(s)", tasks.len());
    Ok(())
}
