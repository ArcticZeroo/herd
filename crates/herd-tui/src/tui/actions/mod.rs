mod loading;
mod tasks;
mod sessions;
mod projects;
mod ui;

use tokio::sync::mpsc;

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

impl Action {
    /// Construct an `AdoptSession` action from a Copilot session reference.
    pub fn adopt_session(session: &CopilotSession) -> Self {
        Action::AdoptSession {
            session_id: session.id.clone(),
            cwd: session.cwd.clone(),
            summary: session.summary.clone(),
            branch: session.branch.clone(),
        }
    }
}

/// Send an action on the channel, logging a warning if the channel is closed.
fn send_or_warn(tx: &mpsc::UnboundedSender<Action>, action: Action) {
    if tx.send(action).is_err() {
        tracing::warn!("action channel closed");
    }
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
            Action::PushView(id) => ui::handle_push_view(state, view_stack, id),
            Action::PopView => ui::handle_pop_view(state, view_stack),
            Action::SwitchView(id) => ui::handle_switch_view(state, view_stack, id),

            Action::LoadDashboard => loading::handle_load_dashboard(state),
            Action::LoadProjects => loading::handle_load_projects(state),
            Action::SearchTasks(query) => loading::handle_search_tasks(state, query),
            Action::FetchBranches { git_root } => loading::handle_fetch_branches(state, git_root),

            Action::DashboardLoaded { projects, tasks, unmanaged_sessions } => {
                loading::handle_dashboard_loaded(state, view_stack, projects, tasks, unmanaged_sessions);
            }
            Action::ProjectsLoaded(projects) => loading::handle_projects_loaded(state, projects),
            Action::TaskSearchResults(results) => loading::handle_task_search_results(state, results),
            Action::AgentOutputLoaded { task_id, lines } => {
                loading::handle_agent_output_loaded(state, task_id, lines);
            }
            Action::BranchesLoaded(branches) => loading::handle_branches_loaded(state, branches),

            Action::CreateTask(req) => tasks::handle_create_task(state, req),
            Action::SetTaskStatus(id, status) => tasks::handle_set_task_status(state, id, status),
            Action::DeleteTask(id) => tasks::handle_delete_task(state, id),
            Action::AttachToTask(task_id) => tasks::handle_attach_to_task(state, view_stack, task_id),
            Action::OpenAgentTerminal(task_id) => tasks::handle_open_agent_terminal(state, task_id),

            Action::AdoptSession { session_id, cwd, summary, branch } => {
                sessions::handle_adopt_session(state, session_id, cwd, summary, branch);
            }

            Action::RegisterProject { name, path, remote_url: _, main_branch: _ } => {
                projects::handle_register_project(state, name, path);
            }
            Action::AddGitRootToProject { project_name, path } => {
                projects::handle_add_git_root(state, project_name, path);
            }

            Action::ShowError(msg) => ui::handle_show_error(state, msg),
            Action::ShowNotification(msg) => ui::handle_show_notification(state, msg),
            Action::ClearNotification => ui::handle_clear_notification(state),
            Action::DaemonConnectionLost => ui::handle_daemon_connection_lost(state),
            Action::HealthCheck => ui::handle_health_check(state),
            Action::Quit => ui::handle_quit(should_quit),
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
