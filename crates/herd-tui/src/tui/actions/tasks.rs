use herd_core::model::{TaskId, TaskStatus};

use crate::client::CreateTaskRequest;
use super::{Action, send_or_warn};
use crate::tui::state::AppState;
use crate::tui::views::{ViewId, ViewStack};

/// Strip ANSI escape sequences from raw PTY output and split into lines.
fn strip_ansi_lines(raw: &[u8]) -> Vec<String> {
    let stripped = strip_ansi_escapes::strip(raw);
    let text = String::from_utf8_lossy(&stripped);
    text.lines()
        .map(|l| l.to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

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
    // Clear previous output
    state.agent_output.remove(&task_id);
    view_stack.push(ViewId::AgentAttach);
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tokio::spawn(async move {
        match client.attach_agent_stream(task_id).await {
            Ok((scrollback, mut stream)) => {
                // Convert scrollback bytes to lines (strip ANSI escapes)
                let initial_lines = strip_ansi_lines(&scrollback);
                if !initial_lines.is_empty() {
                    send_or_warn(&tx, Action::AgentOutputLoaded { task_id, lines: initial_lines });
                }

                // Stream live output
                loop {
                    match stream.message().await {
                        Ok(Some(msg)) => {
                            use herd_proto::agent_output::Payload;
                            match msg.payload {
                                Some(Payload::StdoutData(data)) => {
                                    let lines = strip_ansi_lines(&data);
                                    if !lines.is_empty() {
                                        send_or_warn(&tx, Action::AgentOutputLoaded { task_id, lines });
                                    }
                                }
                                Some(Payload::Detached(_)) => {
                                    tracing::info!(task_id = %task_id, "detached from agent stream");
                                    break;
                                }
                                _ => {}
                            }
                        }
                        Ok(None) => {
                            tracing::info!(task_id = %task_id, "agent stream closed");
                            break;
                        }
                        Err(e) => {
                            tracing::warn!(task_id = %task_id, error = %e, "agent stream error");
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                tracing::warn!(task_id = %task_id, error = %e, "failed to attach to agent");
                send_or_warn(&tx, Action::AgentOutputLoaded {
                    task_id,
                    lines: vec![format!("Failed to attach: {e}")],
                });
            }
        }
    });
}

pub fn handle_open_agent_terminal(state: &mut AppState, task_id: TaskId) {
    let tx = state.action_tx.clone();
    // Find the task to get worktree path and title
    let task_info = state.tasks.iter().find(|t| t.id == task_id).map(|t| {
        (t.name.clone(), t.branch.clone(), t.worktree_path.clone())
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
        let (title, _branch, worktree_path) = task_info.unwrap_or_else(|| (task_id.to_string(), String::new(), None));
        let cwd = worktree_path.as_deref().unwrap_or(".");
        let endpoint = "http://127.0.0.1:50051";
        tracing::info!(task_id = %task_id, cwd = %cwd, "opening terminal");
        if let Err(e) = crate::terminal::open_in_wt(
            &task_id.to_string(),
            cwd,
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
