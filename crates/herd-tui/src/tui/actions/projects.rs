use super::{Action, send_or_warn};
use crate::tui::state::AppState;

pub fn handle_register_project(
    state: &mut AppState,
    name: String,
    path: String,
) {
    let client = state.client.clone();
    let tx = state.action_tx.clone();
    let notif_name = name.clone();
    tokio::spawn(async move {
        match client.register_project(name, path).await {
            Ok(_) => {
                send_or_warn(&tx, Action::LoadDashboard);
                send_or_warn(&tx, Action::ShowNotification(
                    format!("✓ Registered '{notif_name}'"),
                ));
            }
            Err(e) => {
                // Config was already written; daemon sync failed
                send_or_warn(&tx, Action::ShowError(
                    format!("Config saved but daemon sync failed: {e}"),
                ));
                // Still try to load — daemon might have it from config
                send_or_warn(&tx, Action::LoadDashboard);
            }
        }
    });
}

pub fn handle_add_git_root(
    state: &mut AppState,
    project_name: String,
    path: String,
) {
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
                    send_or_warn(&tx, Action::LoadDashboard);
                    send_or_warn(&tx, Action::ShowNotification(
                        format!("✓ Added git root to '{project_name}'"),
                    ));
                }
                Err(e) => {
                    send_or_warn(&tx, Action::ShowError(
                        format!("Config saved but daemon sync failed: {e}"),
                    ));
                    send_or_warn(&tx, Action::LoadDashboard);
                }
            }
        });
    } else {
        // Project not in daemon yet — just reload
        send_or_warn(&state.action_tx, Action::LoadDashboard);
    }
}
