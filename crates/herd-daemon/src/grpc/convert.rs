use chrono::NaiveDateTime;
use prost_types::Timestamp;

use crate::agent::{ManagedProcess, ProcessStatus};
use crate::db::{ProjectRow, TaskRow};

/// Parse a datetime string (from SQLite) into a prost Timestamp.
pub fn parse_timestamp(s: &str) -> Option<Timestamp> {
    // SQLite default format: "YYYY-MM-DD HH:MM:SS"
    let ndt = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok()?;
    let dt = ndt.and_utc();
    Some(Timestamp {
        seconds: dt.timestamp(),
        nanos: dt.timestamp_subsec_nanos() as i32,
    })
}

/// Convert a `ProjectRow` into a proto `Project`.
pub fn project_row_to_proto(row: ProjectRow) -> herd_proto::Project {
    herd_proto::Project {
        id: row.id,
        name: row.name,
        repo_path: row.repo_path,
        description: row.description,
        created_at: parse_timestamp(&row.created_at),
        updated_at: parse_timestamp(&row.updated_at),
        remote_url: row.remote_url,
        git_roots: row.git_roots,
        main_branch: row.main_branch,
    }
}

/// Convert the DB status string into a proto `TaskStatus` enum value.
fn status_str_to_proto(s: &str) -> i32 {
    match s {
        "pending" => herd_proto::TaskStatus::Pending as i32,
        "active" => herd_proto::TaskStatus::Active as i32,
        "paused" => herd_proto::TaskStatus::Paused as i32,
        "done" => herd_proto::TaskStatus::Done as i32,
        "failed" => herd_proto::TaskStatus::Failed as i32,
        _ => herd_proto::TaskStatus::Unspecified as i32,
    }
}

/// Convert a proto `TaskStatus` i32 to its DB string representation.
pub fn proto_status_to_str(v: i32) -> &'static str {
    match herd_proto::TaskStatus::try_from(v) {
        Ok(herd_proto::TaskStatus::Pending) => "pending",
        Ok(herd_proto::TaskStatus::Active) => "active",
        Ok(herd_proto::TaskStatus::Paused) => "paused",
        Ok(herd_proto::TaskStatus::Done) => "done",
        Ok(herd_proto::TaskStatus::Failed) => "failed",
        _ => "pending",
    }
}

/// Convert a `TaskRow` into a proto `Task`, optionally enriching with agent status.
pub fn task_row_to_proto(
    row: TaskRow,
    agent: Option<herd_proto::AgentStatus>,
) -> herd_proto::Task {
    task_row_to_proto_with_message(row, agent, String::new())
}

/// Convert a `TaskRow` into a proto `Task` with a status message.
pub fn task_row_to_proto_with_message(
    row: TaskRow,
    agent: Option<herd_proto::AgentStatus>,
    status_message: String,
) -> herd_proto::Task {
    herd_proto::Task {
        id: row.id,
        project_id: row.project_id,
        title: row.title,
        description: row.description,
        status: status_str_to_proto(&row.status),
        branch: row.branch.unwrap_or_default(),
        worktree_path: row.worktree_path.unwrap_or_default(),
        created_at: parse_timestamp(&row.created_at),
        updated_at: parse_timestamp(&row.updated_at),
        agent,
        status_message,
        agent_session_id: row.agent_session_id.unwrap_or_default(),
    }
}

/// Convert a `ProcessStatus` to a proto `AgentProcessStatus` i32.
pub fn process_status_to_proto(s: ProcessStatus) -> i32 {
    match s {
        ProcessStatus::Starting => herd_proto::AgentProcessStatus::Starting as i32,
        ProcessStatus::Running => herd_proto::AgentProcessStatus::Running as i32,
        ProcessStatus::Exited => herd_proto::AgentProcessStatus::Exited as i32,
        ProcessStatus::Crashed => herd_proto::AgentProcessStatus::Crashed as i32,
        ProcessStatus::Stopped => herd_proto::AgentProcessStatus::Stopped as i32,
    }
}

/// Build a proto `AgentStatus` from a `ManagedProcess`.
pub fn managed_process_to_agent_status(mp: &ManagedProcess) -> herd_proto::AgentStatus {
    herd_proto::AgentStatus {
        agent_id: mp.task_id.clone(),
        task_id: mp.task_id.clone(),
        process_status: process_status_to_proto(mp.status),
        pid: mp.pid,
        restart_count: mp.restart_count,
        started_at: Some(Timestamp {
            seconds: mp.started_at.timestamp(),
            nanos: mp.started_at.timestamp_subsec_nanos() as i32,
        }),
        exit_code: mp.exit_code,
        client_attached: false,
    }
}
