use herd_core::model::{TaskId, TaskStatus};

use crate::client::CreateTaskRequest;
use super::{Action, send_or_warn};
use crate::tui::state::AppState;
use crate::tui::views::{ViewId, ViewStack};

pub fn handle_create_task(state: &mut AppState, req: CreateTaskRequest) {
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tracing::info!(project = %req.project_id, name = %req.name, "creating task");
    tokio::spawn(async move {
        match client.create_task(req).await {
            Ok(task) => {
                tracing::info!(task_id = %task.id, status = ?task.status, "task created");
                let task_id = task.id;
                // Daemon handles full lifecycle (provision worktree + spawn agent)
                // so we just need to refresh and attach.
                if let Some(ref msg) = task.status_message {
                    if !msg.is_empty() {
                        send_or_warn(&tx, Action::ShowError(format!("Task started with warning: {msg}")));
                    }
                }
                send_or_warn(&tx, Action::LoadDashboard);
                send_or_warn(&tx, Action::ShowNotification("Task created and started".into()));
                // Auto-attach to the new task
                send_or_warn(&tx, Action::AttachToTask(task_id));
            }
            Err(e) => {
                tracing::error!(error = %e, "task creation failed");
                send_or_warn(&tx, Action::ShowError(format!("Create failed: {e}")));
            }
        }
    });
}

pub fn handle_set_task_status(state: &mut AppState, id: TaskId, status: TaskStatus) {
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tracing::info!(task_id = %id, status = ?status, "setting task status");
    tokio::spawn(async move {
        match client.set_task_status(id, status).await {
            Ok(task) => {
                // Surface status_message warnings (e.g. agent spawn failures)
                if let Some(ref msg) = task.status_message {
                    if !msg.is_empty() {
                        send_or_warn(&tx, Action::ShowError(format!("⚠  {msg}")));
                    }
                }
                send_or_warn(&tx, Action::LoadDashboard);
            }
            Err(e) => {
                tracing::error!(task_id = %id, error = %e, "status update failed");
                send_or_warn(&tx, Action::ShowError(format!("Status update failed: {e}")));
            }
        }
    });
}

pub fn handle_delete_task(state: &mut AppState, id: TaskId) {
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tracing::info!(task_id = %id, "deleting task");
    tokio::spawn(async move {
        if let Err(e) = client.delete_task(id).await {
            tracing::error!(task_id = %id, error = %e, "delete failed");
            send_or_warn(&tx, Action::ShowError(format!("Delete failed: {e}")));
        } else {
            send_or_warn(&tx, Action::LoadDashboard);
            send_or_warn(&tx, Action::ShowNotification("Task deleted".into()));
        }
    });
}

pub fn handle_attach_to_task(
    state: &mut AppState,
    view_stack: &mut ViewStack,
    task_id: TaskId,
) {
    tracing::info!(task_id = %task_id, "attaching to task");
    state.attached_task = Some(task_id);
    view_stack.push(ViewId::AgentAttach);
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tokio::spawn(async move {
        let lines: Vec<String> = client.get_agent_output(task_id, 200).await.unwrap_or_default();
        send_or_warn(&tx, Action::AgentOutputLoaded { task_id, lines });
    });
}

pub fn handle_open_agent_terminal(state: &mut AppState, task_id: TaskId) {
    let tx = state.action_tx.clone();
    // Find the task to get worktree path and title
    let task_info = state.tasks.iter().find(|t| t.id == task_id).map(|t| {
        (t.name.clone(), t.branch.clone())
    });
    tokio::spawn(async move {
        let herd_exe = match crate::terminal::herd_exe_path() {
            Ok(p) => p,
            Err(e) => {
                send_or_warn(&tx, Action::ShowError(format!("Failed to find herd exe: {e}")));
                return;
            }
        };
        let herd_exe_str = herd_exe.to_string_lossy().to_string();
        let (title, _branch) = task_info.unwrap_or_else(|| (task_id.to_string(), String::new()));
        let endpoint = "http://127.0.0.1:50051";
        if let Err(e) = crate::terminal::open_in_wt(
            &task_id.to_string(),
            ".",
            &title,
            &herd_exe_str,
            endpoint,
        ) {
            send_or_warn(&tx, Action::ShowError(format!("Terminal open failed: {e}")));
        } else {
            send_or_warn(&tx, Action::ShowNotification("Opened in Windows Terminal".into()));
        }
    });
}
