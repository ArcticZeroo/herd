use super::{Action, send_or_warn};
use crate::tui::state::AppState;
use crate::tui::views::ViewStack;

pub fn handle_push_view(
    state: &mut AppState,
    view_stack: &mut ViewStack,
    id: crate::tui::views::ViewId,
) {
    view_stack.push(id);
    let tx = state.action_tx.clone();
    view_stack.active_view_mut().on_enter(state, &tx);
}

pub fn handle_pop_view(state: &mut AppState, view_stack: &mut ViewStack) {
    view_stack.active_view_mut().on_leave(state);
    view_stack.pop();
}

pub fn handle_switch_view(
    state: &mut AppState,
    view_stack: &mut ViewStack,
    id: crate::tui::views::ViewId,
) {
    view_stack.active_view_mut().on_leave(state);
    view_stack.switch_to(id);
    let tx = state.action_tx.clone();
    view_stack.active_view_mut().on_enter(state, &tx);
}

pub fn handle_show_error(state: &mut AppState, msg: String) {
    state.notification = Some(crate::tui::state::Notification::error(msg));
    // Auto-clear errors after 8 seconds
    let tx = state.action_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        send_or_warn(&tx, Action::ClearNotification);
    });
}

pub fn handle_show_notification(state: &mut AppState, msg: String) {
    state.notification = Some(crate::tui::state::Notification::info(msg));
    // Auto-clear after 3 seconds
    let tx = state.action_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        send_or_warn(&tx, Action::ClearNotification);
    });
}

pub fn handle_clear_notification(state: &mut AppState) {
    state.notification = None;
}

pub fn handle_daemon_connection_lost(state: &mut AppState) {
    let was_connected = state.connected;
    state.connected = false;
    state.loading = false;
    if was_connected {
        tracing::warn!("daemon connection lost, will retry every ~1s");
        state.notification = Some(crate::tui::state::Notification::error(
            "Lost connection to daemon. Attempting to reconnect...".to_string(),
        ));
    }
}

pub fn handle_health_check(state: &mut AppState) {
    if !state.connected {
        tracing::debug!("health check: attempting reconnect");
        // Try to reconnect by loading dashboard
        send_or_warn(&state.action_tx, Action::LoadDashboard);
    }
}

pub fn handle_quit(should_quit: &mut bool) {
    *should_quit = true;
}
