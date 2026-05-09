//! Actions decouple intent from execution.
//!
//! Views emit `Action`s into a channel. The `ActionHandler` processes them,
//! often spawning async work that writes results back via further actions.
//! This keeps views pure (no async, no I/O) and the data flow unidirectional:
//!
//! ```text
//!   View ──▶ Action ──▶ Handler ──▶ gRPC call ──▶ Action::DataLoaded ──▶ State
//! ```

use crate::daemon::client::CreateTaskRequest;
use crate::model::{Project, Task, TaskId, TaskStatus};

use super::state::AppState;
use super::views::{ViewId, ViewStack};

/// Every user intent or async result is modeled as an Action.
#[derive(Debug, Clone)]
pub enum Action {
    // ── Navigation ──
    PushView(ViewId),
    PopView,
    SwitchView(ViewId),

    // ── Data loading ──
    LoadDashboard,
    LoadProjects,
    SearchTasks(String),

    // ── Data results (from async handlers) ──
    DashboardLoaded {
        projects: Vec<Project>,
        tasks: Vec<Task>,
    },
    ProjectsLoaded(Vec<Project>),
    TaskSearchResults(Vec<Task>),
    AgentOutputLoaded {
        task_id: TaskId,
        lines: Vec<String>,
    },

    // ── Task mutations ──
    CreateTask(CreateTaskRequest),
    SetTaskStatus(TaskId, TaskStatus),
    AttachToTask(TaskId),
    OpenAgentTerminal(TaskId),

    // ── UI feedback ──
    ShowError(String),
    ShowNotification(String),
    ClearNotification,

    // ── Lifecycle ──
    Quit,
}

/// Processes actions, updating state and optionally spawning async work.
pub struct ActionHandler;

impl ActionHandler {
    pub async fn handle(
        action: Action,
        state: &mut AppState,
        view_stack: &mut ViewStack,
        should_quit: &mut bool,
    ) {
        match action {
            // ── Navigation ──────────────────────────────────────
            Action::PushView(id) => view_stack.push(id),
            Action::PopView => {
                view_stack.pop();
            }
            Action::SwitchView(id) => view_stack.switch_to(id),

            // ── Data loading ────────────────────────────────────
            Action::LoadDashboard => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    let projects: Vec<Project> = client.list_projects().await.unwrap_or_default();
                    let tasks: Vec<Task> = client.list_tasks(None).await.unwrap_or_default();
                    let _ = tx.send(Action::DashboardLoaded { projects, tasks });
                });
            }
            Action::LoadProjects => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    let projects: Vec<Project> = client.list_projects().await.unwrap_or_default();
                    let _ = tx.send(Action::ProjectsLoaded(projects));
                });
            }
            Action::SearchTasks(query) => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    let results: Vec<Task> = client.search_tasks(&query).await.unwrap_or_default();
                    let _ = tx.send(Action::TaskSearchResults(results));
                });
            }

            // ── Data results ────────────────────────────────────
            Action::DashboardLoaded { projects, tasks } => {
                state.projects = projects;
                state.tasks = tasks;
                state.loading = false;
            }
            Action::ProjectsLoaded(projects) => {
                state.projects = projects;
            }
            Action::TaskSearchResults(results) => {
                state.search_results = results;
            }
            Action::AgentOutputLoaded { task_id, lines } => {
                state.agent_output.insert(task_id, lines);
            }

            // ── Task mutations ──────────────────────────────────
            Action::CreateTask(req) => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    match client.create_task(req).await {
                        Ok(_task) => {
                            let _ = tx.send(Action::LoadDashboard);
                            let _ = tx.send(Action::ShowNotification("Task created".into()));
                        }
                        Err(e) => {
                            let _ = tx.send(Action::ShowError(format!("Create failed: {e}")));
                        }
                    }
                });
            }
            Action::SetTaskStatus(id, status) => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    if let Err(e) = client.set_task_status(id, status).await {
                        let _ = tx.send(Action::ShowError(format!("Status update failed: {e}")));
                    } else {
                        let _ = tx.send(Action::LoadDashboard);
                    }
                });
            }
            Action::AttachToTask(task_id) => {
                state.attached_task = Some(task_id);
                view_stack.push(ViewId::AgentAttach);
                // Load recent output
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    let lines: Vec<String> = client.get_agent_output(task_id, 200).await.unwrap_or_default();
                    let _ = tx.send(Action::AgentOutputLoaded { task_id, lines });
                });
            }
            Action::OpenAgentTerminal(task_id) => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    if let Err(e) = client.open_agent_terminal(task_id).await {
                        let _ = tx.send(Action::ShowError(format!("Terminal open failed: {e}")));
                    }
                });
            }

            // ── UI feedback ─────────────────────────────────────
            Action::ShowError(msg) => {
                state.notification = Some(super::state::Notification::error(msg));
            }
            Action::ShowNotification(msg) => {
                state.notification = Some(super::state::Notification::info(msg));
            }
            Action::ClearNotification => {
                state.notification = None;
            }

            // ── Lifecycle ───────────────────────────────────────
            Action::Quit => {
                *should_quit = true;
            }
        }
    }
}
