use crate::client::CreateTaskRequest;
use super::{Action, send_or_warn};
use crate::tui::state::AppState;

pub fn handle_adopt_session(
    state: &mut AppState,
    session_id: String,
    cwd: String,
    summary: Option<String>,
    branch: Option<String>,
) {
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
        send_or_warn(&state.action_tx, Action::CreateTask(req));
    } else {
        send_or_warn(
            &state.action_tx,
            Action::ShowError(format!(
                "No registered project matches cwd '{}'. Register the project first.",
                cwd
            )),
        );
    }
}
