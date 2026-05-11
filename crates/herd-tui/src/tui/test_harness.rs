//! Test harness for simulating keystrokes through the full view → action → state pipeline.
//!
//! Only compiled in test builds.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use tokio::sync::mpsc;

use crate::client::{DaemonClient, DaemonConfig};
use crate::tui::actions::{Action, ActionHandler};
use crate::tui::state::AppState;
use crate::tui::theme::Theme;
use crate::tui::views::{ViewId, ViewStack};

/// A test wrapper around the TUI application that enables keystroke simulation
/// and state inspection without a real terminal or daemon connection.
pub struct TestApp {
    pub state: AppState,
    pub view_stack: ViewStack,
    pub action_tx: mpsc::UnboundedSender<Action>,
    action_rx: mpsc::UnboundedReceiver<Action>,
    pub theme: Theme,
    should_quit: bool,
    /// Actions that were dispatched (recorded for assertions).
    pub dispatched_actions: Vec<Action>,
}

impl TestApp {
    /// Create a new test app starting on the given view.
    /// Uses a stub `DaemonClient` (no real gRPC connection).
    pub fn new(initial_view: ViewId) -> Self {
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let config = DaemonConfig::default();
        let client = DaemonClient::stub(config);
        let mut state = AppState::new(client, action_tx.clone());
        // Mark as connected so navigation works without health-check noise.
        state.connected = true;

        let mut view_stack = ViewStack::new(initial_view);
        // Call on_enter for the initial view.
        view_stack
            .active_view_mut()
            .on_enter(&mut state, &action_tx);

        Self {
            state,
            view_stack,
            action_tx,
            action_rx,
            theme: Theme::default(),
            should_quit: false,
            dispatched_actions: Vec::new(),
        }
    }

    /// Convenience: create a TestApp starting on the Dashboard view.
    pub fn dashboard() -> Self {
        Self::new(ViewId::Dashboard)
    }

    // ── Key simulation ──────────────────────────────────────────

    /// Simulate a keypress with no modifiers.
    pub fn send_key(&mut self, code: KeyCode) {
        self.send_key_mod(KeyModifiers::NONE, code);
    }

    /// Simulate a keypress with the given modifiers.
    pub fn send_key_mod(&mut self, modifiers: KeyModifiers, code: KeyCode) {
        let key = KeyEvent::new(code, modifiers);

        // Mirror the real App::handle_event logic:
        // 1. Try global handler first.
        if !self.handle_global_key(key) {
            // 2. Forward to active view.
            let view = self.view_stack.active_view_mut();
            view.handle_key(key, &mut self.state, &self.action_tx);
        }
    }

    /// Convenience: send a character key.
    pub fn send_char(&mut self, c: char) {
        self.send_key(KeyCode::Char(c));
    }

    // ── Global key handling (mirrors App::handle_global_key) ────

    fn handle_global_key(&mut self, key: KeyEvent) -> bool {
        let captures = self.view_stack.active_view().captures_input();

        match (key.modifiers, key.code) {
            (KeyModifiers::CONTROL, KeyCode::Char('c'))
            | (KeyModifiers::NONE, KeyCode::Char('q'))
                if !captures =>
            {
                self.should_quit = true;
                true
            }
            (KeyModifiers::NONE, KeyCode::Esc) => {
                if self.view_stack.can_pop() {
                    self.view_stack.active_view_mut().on_leave(&mut self.state);
                    self.view_stack.pop();
                    true
                } else {
                    false
                }
            }
            (KeyModifiers::NONE, KeyCode::Char('1')) if !captures => {
                if self.state.projects.is_empty() {
                    self.switch_view_sync(ViewId::Welcome);
                } else {
                    self.switch_view_sync(ViewId::Dashboard);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('2')) if !captures => {
                if self.state.projects.is_empty() {
                    self.switch_view_sync(ViewId::Welcome);
                } else {
                    self.switch_view_sync(ViewId::ProjectBrowser);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('/')) if !captures => {
                if self.state.projects.is_empty() {
                    let _ = self.action_tx.send(Action::ShowNotification(
                        "Register a project first to search tasks".to_string(),
                    ));
                } else {
                    self.push_view_sync(ViewId::TaskSearch);
                }
                true
            }
            (_, KeyCode::Char('?')) if !captures => {
                self.push_view_sync(ViewId::Help);
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('l')) if !captures => {
                self.push_view_sync(ViewId::LogViewer);
                true
            }
            (KeyModifiers::NONE, KeyCode::Left)
                if !captures && !self.view_stack.can_pop() =>
            {
                if !self.state.projects.is_empty()
                    && self.view_stack.active_id() == ViewId::ProjectBrowser
                {
                    self.switch_view_sync(ViewId::Dashboard);
                    true
                } else {
                    false
                }
            }
            (KeyModifiers::NONE, KeyCode::Right)
                if !captures && !self.view_stack.can_pop() =>
            {
                if !self.state.projects.is_empty()
                    && self.view_stack.active_id() == ViewId::Dashboard
                {
                    self.switch_view_sync(ViewId::ProjectBrowser);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn push_view_sync(&mut self, id: ViewId) {
        self.view_stack.push(id);
        let tx = self.action_tx.clone();
        self.view_stack
            .active_view_mut()
            .on_enter(&mut self.state, &tx);
    }

    fn switch_view_sync(&mut self, id: ViewId) {
        self.view_stack.active_view_mut().on_leave(&mut self.state);
        self.view_stack.switch_to(id);
        let tx = self.action_tx.clone();
        self.view_stack
            .active_view_mut()
            .on_enter(&mut self.state, &tx);
    }

    // ── Action processing ───────────────────────────────────────

    /// Drain and process all pending actions through `ActionHandler::handle`.
    /// Actions that spawn async tasks (e.g. LoadDashboard calling gRPC) will
    /// fail silently with the stub client — which is fine for UI testing.
    pub async fn drain_actions(&mut self) {
        // Collect pending actions from the channel.
        let mut pending = Vec::new();
        while let Ok(action) = self.action_rx.try_recv() {
            pending.push(action);
        }
        for action in pending {
            self.dispatched_actions.push(action.clone());
            ActionHandler::handle(
                action,
                &mut self.state,
                &mut self.view_stack,
                &mut self.should_quit,
            )
            .await;
        }
    }

    /// Drain pending actions, recording them but *not* executing them through
    /// ActionHandler. Useful when you only want to inspect what was sent.
    pub fn collect_actions(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        while let Ok(action) = self.action_rx.try_recv() {
            actions.push(action);
        }
        self.dispatched_actions.extend(actions.clone());
        actions
    }

    // ── State inspection ────────────────────────────────────────

    /// Return the currently active ViewId.
    pub fn active_view(&self) -> ViewId {
        self.view_stack.active_id()
    }

    /// Whether the app wants to quit.
    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// Check if a specific action type was dispatched (by Debug string match).
    pub fn has_action(&self, needle: &str) -> bool {
        self.dispatched_actions
            .iter()
            .any(|a| format!("{:?}", a).contains(needle))
    }

    // ── Render inspection ───────────────────────────────────────

    /// Render the current view to an in-memory buffer and return it.
    pub fn render(&self) -> Buffer {
        let area = Rect::new(0, 0, 120, 40);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height))
            .expect("TestBackend should never fail");

        let view = self.view_stack.active_view();
        let state = &self.state;
        let theme = &self.theme;

        terminal
            .draw(|frame| {
                view.render(frame, frame.area(), state, theme);
            })
            .expect("render should not fail");

        terminal.backend().buffer().clone()
    }

    /// Render and check if the given string appears anywhere in the buffer.
    pub fn rendered_contains(&self, needle: &str) -> bool {
        let buf = self.render();
        buffer_contains(&buf, needle)
    }
}

/// Search a ratatui Buffer for a substring across all cells in row-major order.
pub fn buffer_contains(buf: &Buffer, needle: &str) -> bool {
    let area = buf.area;
    for y in area.top()..area.bottom() {
        let mut row_text = String::new();
        for x in area.left()..area.right() {
            row_text.push_str(buf.cell((x, y)).map_or("", |c| c.symbol()));
        }
        if row_text.contains(needle) {
            return true;
        }
    }
    false
}

// ── Test helper factories (shared with state/mod.rs tests) ──────

use chrono::Utc;
use herd_core::model::{AgentStatus, Project, Task, TaskStatus};
use uuid::Uuid;

/// Create a test project with the given name.
pub fn make_project(name: &str) -> Project {
    let now = Utc::now();
    Project {
        id: Uuid::new_v4(),
        name: name.to_string(),
        remote_url: None,
        main_branch: "main".to_string(),
        setup_commands: vec![],
        agent_command: vec!["copilot".to_string()],
        working_dir: None,
        admin_required: false,
        max_worktrees: None,
        git_root_ids: vec![],
        created_at: now,
        updated_at: now,
    }
}

/// Create a test task belonging to the given project.
pub fn make_task(name: &str, project_id: Uuid, status: TaskStatus) -> Task {
    let now = Utc::now();
    Task {
        id: Uuid::new_v4(),
        project_id,
        name: name.to_string(),
        description: None,
        branch: format!("feature/{name}"),
        source_branch: None,
        worktree_id: None,
            worktree_path: None,
        agent_pid: None,
        status,
        agent_status: AgentStatus::NotStarted,
        initial_prompt: None,
        agent_session_id: None,
        agent_type: None,
        status_message: None,
        created_at: now,
        updated_at: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::state::WizardStep;
    use crate::tui::views::ViewId;
    use crossterm::event::{KeyCode, KeyModifiers};
    use herd_core::model::TaskStatus;

    /// Set up a TestApp on the Dashboard with one project and some tasks.
    fn dashboard_with_tasks() -> TestApp {
        let mut app = TestApp::dashboard();
        let proj = make_project("my-project");
        let t1 = make_task("task-alpha", proj.id, TaskStatus::Active);
        let t2 = make_task("task-beta", proj.id, TaskStatus::Paused);
        let t3 = make_task("task-gamma", proj.id, TaskStatus::Done);
        app.state.projects = vec![proj];
        app.state.tasks = vec![t1, t2, t3];
        app
    }

    // ── 1. Dashboard navigation (j/k) ──────────────────────────

    #[test]
    fn dashboard_j_k_navigation() {
        let mut app = dashboard_with_tasks();
        assert_eq!(app.state.dashboard.selected_index, 0);

        app.send_char('j');
        assert_eq!(app.state.dashboard.selected_index, 1);

        app.send_char('j');
        assert_eq!(app.state.dashboard.selected_index, 2);

        // j at the end stays clamped
        app.send_char('j');
        assert_eq!(app.state.dashboard.selected_index, 2);

        app.send_char('k');
        assert_eq!(app.state.dashboard.selected_index, 1);

        app.send_char('k');
        assert_eq!(app.state.dashboard.selected_index, 0);

        // k at the top stays at 0
        app.send_char('k');
        assert_eq!(app.state.dashboard.selected_index, 0);
    }

    // ── 2. Tab switching (1/2) ──────────────────────────────────

    #[test]
    fn tab_switching_1_2() {
        let mut app = dashboard_with_tasks();
        assert_eq!(app.active_view(), ViewId::Dashboard);

        app.send_char('2');
        assert_eq!(app.active_view(), ViewId::ProjectBrowser);

        app.send_char('1');
        assert_eq!(app.active_view(), ViewId::Dashboard);
    }

    #[test]
    fn tab_switching_arrow_keys() {
        let mut app = dashboard_with_tasks();
        assert_eq!(app.active_view(), ViewId::Dashboard);

        app.send_key(KeyCode::Right);
        assert_eq!(app.active_view(), ViewId::ProjectBrowser);

        app.send_key(KeyCode::Left);
        assert_eq!(app.active_view(), ViewId::Dashboard);
    }

    // ── 3. New task wizard flow ─────────────────────────────────

    #[test]
    fn wizard_opens_on_t() {
        let mut app = dashboard_with_tasks();

        // Collect the action that 't' sends.
        app.send_char('t');
        let actions = app.collect_actions();
        assert!(
            actions.iter().any(|a| matches!(a, Action::PushView(ViewId::TaskWizard))),
            "pressing 't' should send PushView(TaskWizard)"
        );
    }

    #[tokio::test]
    async fn wizard_flow_advance_steps() {
        let mut app = dashboard_with_tasks();

        // Open wizard via action pipeline.
        app.send_char('t');
        app.drain_actions().await;

        assert_eq!(app.active_view(), ViewId::TaskWizard);
        assert_eq!(app.state.task_wizard.step, WizardStep::SelectProject);
        // on_enter sets selected_project to Some(0) when projects exist
        assert_eq!(app.state.task_wizard.selected_project, Some(0));

        // Press Enter to confirm project selection.
        // Since the test project has no working_dir, branch fetch returns empty →
        // wizard goes to BranchPicker.
        app.send_key(KeyCode::Enter);
        assert_eq!(app.state.task_wizard.step, WizardStep::BranchPicker);

        // Type a branch name into the picker input.
        for c in "my-feature".chars() {
            app.send_char(c);
        }
        assert_eq!(app.state.task_wizard.branch_picker.input, "my-feature");

        // Advance to InitialPrompt (Enter uses typed text).
        app.send_key(KeyCode::Enter);
        assert_eq!(app.state.task_wizard.step, WizardStep::InitialPrompt);

        // Type a prompt.
        for c in "fix the bug".chars() {
            app.send_char(c);
        }
        assert_eq!(app.state.task_wizard.initial_prompt, "fix the bug");

        // Submit the task (Enter on the last step).
        app.send_key(KeyCode::Enter);
        let actions = app.collect_actions();
        assert!(
            actions.iter().any(|a| matches!(a, Action::CreateTask(_))),
            "pressing Enter on the last wizard step should send CreateTask"
        );
        assert!(
            actions.iter().any(|a| matches!(a, Action::PopView)),
            "wizard should auto-close after submitting"
        );
    }

    // ── 4. Esc closes views ─────────────────────────────────────

    #[tokio::test]
    async fn esc_closes_wizard() {
        let mut app = dashboard_with_tasks();

        // Open wizard.
        app.send_char('t');
        app.drain_actions().await;
        assert_eq!(app.active_view(), ViewId::TaskWizard);

        // TaskWizard captures_input, but its handle_key handles Esc itself
        // by sending PopView. We need to drain that action.
        app.send_key(KeyCode::Esc);
        // The wizard's own Esc handler sends PopView.
        app.drain_actions().await;

        assert_eq!(app.active_view(), ViewId::Dashboard);
    }

    #[test]
    fn esc_pops_help_view() {
        let mut app = dashboard_with_tasks();

        // Open help.
        app.send_char('?');
        assert_eq!(app.active_view(), ViewId::Help);

        // Esc pops back to dashboard (global handler).
        app.send_key(KeyCode::Esc);
        assert_eq!(app.active_view(), ViewId::Dashboard);
    }

    // ── 5. Shift+Tab goes back in wizard ────────────────────────

    #[tokio::test]
    async fn shift_tab_goes_back_in_wizard() {
        let mut app = dashboard_with_tasks();

        app.send_char('t');
        app.drain_actions().await;
        assert_eq!(app.state.task_wizard.step, WizardStep::SelectProject);

        // Advance to BranchPicker (project has no working_dir → empty branch list).
        app.send_key(KeyCode::Enter);
        assert_eq!(app.state.task_wizard.step, WizardStep::BranchPicker);

        // Shift+Tab goes back to SelectProject.
        app.send_key_mod(KeyModifiers::SHIFT, KeyCode::BackTab);
        assert_eq!(app.state.task_wizard.step, WizardStep::SelectProject);
    }

    // ── 6. Delete task ──────────────────────────────────────────

    #[test]
    fn delete_task_sends_action() {
        let mut app = dashboard_with_tasks();
        let task_id = app.state.tasks[0].id;

        // First 'x' sets confirm_delete, second 'y' confirms.
        app.send_char('x');
        assert!(app.state.dashboard.confirm_delete.is_some(), "should be in confirm mode");
        app.send_char('y');
        let actions = app.collect_actions();

        assert!(
            actions.iter().any(|a| matches!(a, Action::DeleteTask(id) if *id == task_id)),
            "pressing 'x' then 'y' should send DeleteTask for the selected task"
        );
    }

    #[test]
    fn delete_key_also_deletes() {
        let mut app = dashboard_with_tasks();
        let task_id = app.state.tasks[0].id;

        app.send_key(KeyCode::Delete);
        assert!(app.state.dashboard.confirm_delete.is_some());
        app.send_char('y');
        let actions = app.collect_actions();

        assert!(
            actions.iter().any(|a| matches!(a, Action::DeleteTask(id) if *id == task_id)),
            "pressing Delete then 'y' should send DeleteTask"
        );
    }

    // ── 7. Search opens ─────────────────────────────────────────

    #[test]
    fn search_opens_on_slash() {
        let mut app = dashboard_with_tasks();
        assert_eq!(app.active_view(), ViewId::Dashboard);

        app.send_char('/');
        assert_eq!(app.active_view(), ViewId::TaskSearch);
    }

    #[test]
    fn search_shows_notification_when_no_projects() {
        let mut app = TestApp::dashboard();
        // No projects set → slash should send a notification instead of opening search.
        app.send_char('/');
        let actions = app.collect_actions();
        assert!(
            actions.iter().any(|a| matches!(a, Action::ShowNotification(_))),
            "should show notification when no projects exist"
        );
        // View should NOT have changed.
        assert_eq!(app.active_view(), ViewId::Dashboard);
    }

    // ── Extra: quit handling ────────────────────────────────────

    #[test]
    fn q_quits() {
        let mut app = dashboard_with_tasks();
        assert!(!app.should_quit());

        app.send_char('q');
        assert!(app.should_quit());
    }

    #[test]
    fn ctrl_c_quits() {
        let mut app = dashboard_with_tasks();
        app.send_key_mod(KeyModifiers::CONTROL, KeyCode::Char('c'));
        assert!(app.should_quit());
    }

    // ── Render inspection ───────────────────────────────────────

    #[test]
    fn dashboard_renders_task_names() {
        let app = dashboard_with_tasks();
        assert!(app.rendered_contains("task-alpha"));
        assert!(app.rendered_contains("task-beta"));
    }

    #[test]
    fn dashboard_renders_project_name() {
        let app = dashboard_with_tasks();
        assert!(app.rendered_contains("my-project"));
    }

    // ── Tab switching: no projects → Welcome ────────────────────

    #[test]
    fn tab_1_with_no_projects_goes_to_welcome() {
        let mut app = TestApp::new(ViewId::Welcome);
        // No projects.
        app.send_char('1');
        assert_eq!(app.active_view(), ViewId::Welcome);
    }

    // ── Navigate then delete ────────────────────────────────────

    #[test]
    fn navigate_then_delete_second_task() {
        let mut app = dashboard_with_tasks();
        let second_task_id = app.state.tasks[1].id;

        app.send_char('j'); // move to index 1
        assert_eq!(app.state.dashboard.selected_index, 1);

        app.send_char('x');
        assert!(app.state.dashboard.confirm_delete.is_some());
        app.send_char('y');
        let actions = app.collect_actions();
        assert!(
            actions.iter().any(|a| matches!(a, Action::DeleteTask(id) if *id == second_task_id)),
            "should delete the second task after navigating to it"
        );
    }
}
