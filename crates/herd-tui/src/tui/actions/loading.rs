use herd_core::model::{Project, Task};

use super::{Action, send_or_warn};
use crate::tui::state::AppState;
use crate::tui::views::{ViewId, ViewStack};

pub fn handle_load_dashboard(state: &mut AppState) {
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
                send_or_warn(&tx, Action::DashboardLoaded {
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
                send_or_warn(&tx, Action::DaemonConnectionLost);
            }
        }
    });
}

pub fn handle_load_projects(state: &mut AppState) {
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tokio::spawn(async move {
        let projects: Vec<Project> = client.list_projects().await.unwrap_or_default();
        send_or_warn(&tx, Action::ProjectsLoaded(projects));
    });
}

pub fn handle_search_tasks(state: &mut AppState, query: String) {
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    tokio::spawn(async move {
        let results: Vec<Task> = client.search_tasks(&query).await.unwrap_or_default();
        send_or_warn(&tx, Action::TaskSearchResults(results));
    });
}

pub fn handle_fetch_branches(state: &mut AppState, git_root: std::path::PathBuf) {
    let tx = state.action_tx.clone();
    state.task_wizard.branch_picker.loading = true;
    tokio::spawn(async move {
        let branches = tokio::task::spawn_blocking(move || {
            herd_core::git_detect::git_list_branches(&git_root)
        })
        .await
        .unwrap_or_default();
        send_or_warn(&tx, Action::BranchesLoaded(branches));
    });
}

pub fn handle_dashboard_loaded(
    state: &mut AppState,
    view_stack: &mut ViewStack,
    projects: Vec<Project>,
    tasks: Vec<Task>,
    unmanaged_sessions: Vec<herd_core::copilot_sessions::CopilotSession>,
) {
    let was_disconnected = !state.connected;
    state.connected = true;
    let has_projects = !projects.is_empty();
    state.projects = projects;
    state.tasks = tasks;
    state.loading = false;

    if was_disconnected && state.has_ever_connected {
        tracing::info!("reconnected to daemon");
        send_or_warn(&state.action_tx, Action::ShowNotification(
            "Reconnected to daemon".to_string(),
        ));
    }

    // Start daemon log subscription on first successful connect
    if !state.has_ever_connected {
        let client = state.client.clone();
        let log_buffer = state.daemon_log_buffer.clone();
        tokio::spawn(async move {
            match client.stream_daemon_logs().await {
                Ok(mut stream) => {
                    tracing::debug!("daemon log stream connected");
                    while let Ok(Some(entry)) = stream.message().await {
                        let line = format!(
                            "[{}] {} {}: {}",
                            entry.timestamp, entry.level, entry.target, entry.message,
                        );
                        log_buffer.push(line);
                    }
                    tracing::debug!("daemon log stream ended");
                }
                Err(e) => {
                    tracing::warn!("failed to subscribe to daemon logs: {e}");
                }
            }
        });
    }
    state.has_ever_connected = true;

    // Filter sessions: keep only those not already managed by a task.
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

pub fn handle_projects_loaded(state: &mut AppState, projects: Vec<Project>) {
    state.projects = projects;
}

pub fn handle_task_search_results(state: &mut AppState, results: Vec<Task>) {
    state.search_results = results;
}

pub fn handle_agent_output_loaded(
    state: &mut AppState,
    task_id: herd_core::model::TaskId,
    lines: Vec<String>,
) {
    state.agent_output.entry(task_id).or_default().extend(lines);
}

pub fn handle_branches_loaded(state: &mut AppState, branches: Vec<herd_core::git_detect::BranchInfo>) {
    state.task_wizard.branch_picker.all_branches = branches;
    state.task_wizard.branch_picker.loading = false;
    state.task_wizard.branch_picker.refilter();
}
