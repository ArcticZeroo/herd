use crate::client::CreateTaskRequest;
use herd_core::copilot_sessions::CopilotSession;
use herd_core::model::{Project, Task, TaskId, TaskStatus};

use super::state::AppState;
use super::views::{ViewId, ViewStack};

#[derive(Debug, Clone)]
pub enum Action {
    // Navigation
    PushView(ViewId),
    PopView,
    SwitchView(ViewId),

    // Data loading
    LoadDashboard,
    LoadProjects,
    SearchTasks(String),
    /// Async branch fetch for the wizard's branch picker.
    FetchBranches {
        git_root: std::path::PathBuf,
    },

    // Data results
    DashboardLoaded {
        projects: Vec<Project>,
        tasks: Vec<Task>,
        unmanaged_sessions: Vec<CopilotSession>,
    },
    ProjectsLoaded(Vec<Project>),
    TaskSearchResults(Vec<Task>),
    AgentOutputLoaded {
        task_id: TaskId,
        lines: Vec<String>,
    },
    BranchesLoaded(Vec<herd_core::git_detect::BranchInfo>),

    // Task mutations
    CreateTask(CreateTaskRequest),
    SetTaskStatus(TaskId, TaskStatus),
    DeleteTask(TaskId),
    AttachToTask(TaskId),
    OpenAgentTerminal(TaskId),

    // Session adoption
    AdoptSession {
        session_id: String,
        cwd: String,
        summary: Option<String>,
        branch: Option<String>,
    },

    // Project mutations
    RegisterProject {
        name: String,
        path: String,
        remote_url: Option<String>,
        main_branch: Option<String>,
    },
    AddGitRootToProject {
        project_name: String,
        path: String,
    },

    // UI feedback
    ShowError(String),
    ShowNotification(String),
    ClearNotification,

    // Daemon health
    DaemonConnectionLost,
    HealthCheck,

    // Lifecycle
    Quit,
}

pub struct ActionHandler;

impl ActionHandler {
    pub async fn handle(
        action: Action,
        state: &mut AppState,
        view_stack: &mut ViewStack,
        should_quit: &mut bool,
    ) {
        // Log actions (skip noisy ones)
        match &action {
            Action::HealthCheck | Action::ClearNotification => {}
            other => {
                let now = chrono::Local::now().format("%H:%M:%S");
                state.log_viewer.push_line(format!("[{now}] {:?}", summary(other)));
            }
        }

        match action {
            Action::PushView(id) => {
                view_stack.push(id);
                let tx = state.action_tx.clone();
                view_stack.active_view_mut().on_enter(state, &tx);
            }
            Action::PopView => {
                view_stack.active_view_mut().on_leave(state);
                view_stack.pop();
            }
            Action::SwitchView(id) => {
                view_stack.active_view_mut().on_leave(state);
                view_stack.switch_to(id);
                let tx = state.action_tx.clone();
                view_stack.active_view_mut().on_enter(state, &tx);
            }

            Action::LoadDashboard => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    let projects_fut = client.list_projects();
                    let tasks_fut = client.list_tasks(None);
                    let sessions_fut = tokio::task::spawn_blocking(|| {
                        let db_path = herd_core::copilot_sessions::copilot_session_store_path();
                        match db_path {
                            Some(p) => herd_core::copilot_sessions::list_copilot_sessions(&p, 50, None)
                                .unwrap_or_default(),
                            None => vec![],
                        }
                    });

                    let (projects, tasks, sessions) = tokio::join!(
                        projects_fut,
                        tasks_fut,
                        sessions_fut,
                    );
                    let sessions = sessions.unwrap_or_default();

                    match (projects, tasks) {
                        (Ok(projects), Ok(tasks)) => {
                            let _ = tx.send(Action::DashboardLoaded {
                                projects,
                                tasks,
                                unmanaged_sessions: sessions,
                            });
                        }
                        (p_res, t_res) => {
                            tracing::warn!(
                                "LoadDashboard failed: projects={:?}, tasks={:?}",
                                p_res.as_ref().err(),
                                t_res.as_ref().err(),
                            );
                            let _ = tx.send(Action::DaemonConnectionLost);
                        }
                    }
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

            Action::DashboardLoaded { projects, tasks, unmanaged_sessions } => {
                state.connected = true;
                let has_projects = !projects.is_empty();
                state.projects = projects;
                state.tasks = tasks;
                state.loading = false;

                // Filter sessions: keep only those not already managed by a task.
                // A session is "managed" if any task's agent_session_id matches,
                // or if its description contains "Adopted from Copilot session".
                let managed_session_ids: std::collections::HashSet<&str> = state
                    .tasks
                    .iter()
                    .filter_map(|t| t.agent_session_id.as_deref())
                    .collect();
                state.unmanaged_sessions = unmanaged_sessions
                    .into_iter()
                    .filter(|s| !managed_session_ids.contains(s.id.as_str()))
                    .filter(|s| {
                        // Only keep sessions updated in the last 7 days
                        chrono::NaiveDateTime::parse_from_str(&s.updated_at, "%Y-%m-%dT%H:%M:%S%.fZ")
                            .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s.updated_at, "%Y-%m-%d %H:%M:%S"))
                            .map(|dt| {
                                let updated = dt.and_utc();
                                (chrono::Utc::now() - updated).num_days() <= 7
                            })
                            .unwrap_or(true)
                    })
                    .collect();

                // Transition from Loading to the appropriate initial view
                let target = if has_projects {
                    ViewId::Dashboard
                } else {
                    ViewId::Welcome
                };
                if matches!(view_stack.active_id(), ViewId::Loading | ViewId::Welcome) {
                    view_stack.switch_to(target);
                    let tx = state.action_tx.clone();
                    view_stack.active_view_mut().on_enter(state, &tx);
                }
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
            Action::BranchesLoaded(branches) => {
                state.task_wizard.branch_picker.all_branches = branches;
                state.task_wizard.branch_picker.loading = false;
                state.task_wizard.branch_picker.refilter();
            }
            Action::FetchBranches { git_root } => {
                let tx = state.action_tx.clone();
                state.task_wizard.branch_picker.loading = true;
                tokio::spawn(async move {
                    let branches = tokio::task::spawn_blocking(move || {
                        herd_core::git_detect::git_list_branches(&git_root)
                    })
                    .await
                    .unwrap_or_default();
                    let _ = tx.send(Action::BranchesLoaded(branches));
                });
            }

            Action::CreateTask(req) => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    match client.create_task(req).await {
                        Ok(task) => {
                            let task_id = task.id;
                            // Start the task (transitions from pending → active, spawns agent)
                            if let Err(e) = client.set_task_status(task_id, TaskStatus::Active).await {
                                tracing::warn!("Task created but failed to start: {e}");
                                let _ = tx.send(Action::ShowError(format!("Task created but failed to start: {e}")));
                            }
                            let _ = tx.send(Action::LoadDashboard);
                            let _ = tx.send(Action::ShowNotification("Task created and started".into()));
                            // Auto-attach to the new task
                            let _ = tx.send(Action::AttachToTask(task_id));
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
            Action::DeleteTask(id) => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    if let Err(e) = client.delete_task(id).await {
                        let _ = tx.send(Action::ShowError(format!("Delete failed: {e}")));
                    } else {
                        let _ = tx.send(Action::LoadDashboard);
                        let _ = tx.send(Action::ShowNotification("Task deleted".into()));
                    }
                });
            }
            Action::RegisterProject { name, path, remote_url: _, main_branch: _ } => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                let notif_name = name.clone();
                tokio::spawn(async move {
                    match client.register_project(name, path).await {
                        Ok(_) => {
                            let _ = tx.send(Action::LoadDashboard);
                            let _ = tx.send(Action::ShowNotification(
                                format!("✓ Registered '{notif_name}'"),
                            ));
                        }
                        Err(e) => {
                            // Config was already written; daemon sync failed
                            let _ = tx.send(Action::ShowError(
                                format!("Config saved but daemon sync failed: {e}"),
                            ));
                            // Still try to load — daemon might have it from config
                            let _ = tx.send(Action::LoadDashboard);
                        }
                    }
                });
            }
            Action::AddGitRootToProject { project_name, path } => {
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                // Find the project ID from current state
                let project_id = state.projects.iter()
                    .find(|p| p.name == project_name)
                    .map(|p| p.id);
                if let Some(pid) = project_id {
                    tokio::spawn(async move {
                        match client.add_git_root(pid, path).await {
                            Ok(_) => {
                                let _ = tx.send(Action::LoadDashboard);
                                let _ = tx.send(Action::ShowNotification(
                                    format!("✓ Added git root to '{project_name}'"),
                                ));
                            }
                            Err(e) => {
                                let _ = tx.send(Action::ShowError(
                                    format!("Config saved but daemon sync failed: {e}"),
                                ));
                                let _ = tx.send(Action::LoadDashboard);
                            }
                        }
                    });
                } else {
                    // Project not in daemon yet — just reload
                    let _ = state.action_tx.send(Action::LoadDashboard);
                }
            }
            Action::AttachToTask(task_id) => {
                state.attached_task = Some(task_id);
                view_stack.push(ViewId::AgentAttach);
                let client = state.client.clone();
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    let lines: Vec<String> = client.get_agent_output(task_id, 200).await.unwrap_or_default();
                    let _ = tx.send(Action::AgentOutputLoaded { task_id, lines });
                });
            }
            Action::OpenAgentTerminal(task_id) => {
                let tx = state.action_tx.clone();
                // Find the task to get worktree path and title
                let task_info = state.tasks.iter().find(|t| t.id == task_id).map(|t| {
                    (t.name.clone(), t.branch.clone())
                });
                tokio::spawn(async move {
                    let herd_exe = match crate::terminal::herd_exe_path() {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = tx.send(Action::ShowError(format!("Failed to find herd exe: {e}")));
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
                        let _ = tx.send(Action::ShowError(format!("Terminal open failed: {e}")));
                    } else {
                        let _ = tx.send(Action::ShowNotification("Opened in Windows Terminal".into()));
                    }
                });
            }

            Action::AdoptSession { session_id, cwd, summary, branch } => {
                // Try to match cwd to an existing project
                let matched_project = state.projects.iter().find(|p| {
                    if let Some(ref wd) = p.working_dir {
                        let wd_str = wd.to_string_lossy();
                        cwd.starts_with(wd_str.as_ref())
                    } else {
                        false
                    }
                });

                if let Some(project) = matched_project {
                    let task_name = summary
                        .as_deref()
                        .unwrap_or("adopted-session")
                        .chars()
                        .take(40)
                        .collect::<String>();
                    let task_branch = branch.unwrap_or_else(|| "main".to_string());
                    // Adoption is just creating a task with extra context
                    let req = CreateTaskRequest {
                        project_id: project.id,
                        name: task_name,
                        description: Some(format!("Adopted from Copilot session {session_id}")),
                        branch: task_branch,
                        agent_command: None,
                        worktree_path: Some(cwd),
                        agent_session_id: Some(session_id),
                    };
                    let _ = state.action_tx.send(Action::CreateTask(req));
                } else {
                    let _ = state.action_tx.send(Action::ShowError(
                        format!(
                            "No registered project matches cwd '{}'. Register the project first.",
                            cwd
                        ),
                    ));
                }
            }

            Action::ShowError(msg) => {
                state.notification = Some(super::state::Notification::error(msg));
            }
            Action::ShowNotification(msg) => {
                state.notification = Some(super::state::Notification::info(msg));
                // Auto-clear after 3 seconds
                let tx = state.action_tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    let _ = tx.send(Action::ClearNotification);
                });
            }
            Action::ClearNotification => {
                state.notification = None;
            }

            Action::DaemonConnectionLost => {
                let was_connected = state.connected;
                state.connected = false;
                state.loading = false;
                if was_connected {
                    state.notification = Some(super::state::Notification::error(
                        "Lost connection to daemon. Attempting to reconnect...".to_string(),
                    ));
                }
                // If we're on the Loading screen, stay there — don't go to Welcome
                // The HealthCheck tick will retry
            }
            Action::HealthCheck => {
                if !state.connected {
                    // Try to reconnect by loading dashboard
                    let _ = state.action_tx.send(Action::LoadDashboard);
                }
            }

            Action::Quit => {
                *should_quit = true;
            }
        }
    }
}

/// Produce a short human-readable summary of an action for the log viewer.
fn summary(action: &Action) -> String {
    match action {
        Action::PushView(id) => format!("PushView({id:?})"),
        Action::PopView => "PopView".into(),
        Action::SwitchView(id) => format!("SwitchView({id:?})"),
        Action::LoadDashboard => "LoadDashboard".into(),
        Action::LoadProjects => "LoadProjects".into(),
        Action::SearchTasks(q) => format!("SearchTasks({q})"),
        Action::FetchBranches { git_root } => format!("FetchBranches({})", git_root.display()),
        Action::DashboardLoaded { projects, tasks, unmanaged_sessions } => {
            format!("DashboardLoaded({} projects, {} tasks, {} sessions)", projects.len(), tasks.len(), unmanaged_sessions.len())
        }
        Action::ProjectsLoaded(p) => format!("ProjectsLoaded({})", p.len()),
        Action::TaskSearchResults(t) => format!("TaskSearchResults({})", t.len()),
        Action::AgentOutputLoaded { task_id, lines } => {
            format!("AgentOutput({task_id}, {} lines)", lines.len())
        }
        Action::BranchesLoaded(b) => format!("BranchesLoaded({} branches)", b.len()),
        Action::CreateTask(req) => format!("CreateTask({})", req.name),
        Action::SetTaskStatus(id, s) => format!("SetTaskStatus({id}, {s:?})"),
        Action::DeleteTask(id) => format!("DeleteTask({id})"),
        Action::AttachToTask(id) => format!("AttachToTask({id})"),
        Action::OpenAgentTerminal(id) => format!("OpenAgentTerminal({id})"),
        Action::AdoptSession { session_id, .. } => {
            format!("AdoptSession({}…)", &session_id[..8.min(session_id.len())])
        }
        Action::RegisterProject { name, .. } => format!("RegisterProject({name})"),
        Action::AddGitRootToProject { project_name, path } => {
            format!("AddGitRoot({project_name}, {path})")
        }
        Action::ShowError(msg) => format!("ERROR: {msg}"),
        Action::ShowNotification(msg) => format!("Notification: {msg}"),
        Action::DaemonConnectionLost => "DaemonConnectionLost".into(),
        Action::Quit => "Quit".into(),
        Action::HealthCheck | Action::ClearNotification => unreachable!(),
    }
}
