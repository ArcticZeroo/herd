//! View system: trait, routing, and navigation stack.
//!
//! ## Navigation model
//!
//! Views are organized as a **stack with tab-switching**. The bottom of the
//! stack is always one of the "root" views (Dashboard, ProjectBrowser). The
//! user can switch between roots with number keys (1, 2). Overlays like
//! TaskSearch and Help are pushed on top.
//!
//! ```text
//!   ┌─ Help ──────────────────┐   ← pushed overlay (Esc to pop)
//!   │                         │
//!   ├─ Dashboard ─────────────┤   ← root (switch with 1/2)
//!   └─────────────────────────┘
//! ```

pub mod dashboard;
pub mod project_browser;
pub mod task_search;
pub mod agent_attach;
pub mod task_wizard;
pub mod help;

use crossterm::event::KeyEvent;
use ratatui::Frame;
use ratatui::layout::Rect;
use tokio::sync::mpsc;

use super::actions::Action;
use super::state::AppState;
use super::theme::Theme;

// ── ViewId ──────────────────────────────────────────────────────────────

/// Identifies each screen/view. Used for routing and the view stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewId {
    Dashboard,
    ProjectBrowser,
    TaskSearch,
    AgentAttach,
    TaskWizard,
    Help,
}

impl ViewId {
    pub fn is_root(self) -> bool {
        matches!(self, ViewId::Dashboard | ViewId::ProjectBrowser)
    }
}

// ── View trait ──────────────────────────────────────────────────────────

/// Every screen implements this trait.
pub trait View {
    /// Render the view into the given area.
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme);

    /// Handle a key event. Returns `true` if the key was consumed.
    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool;

    /// Whether this view captures all input (text fields, search bars).
    /// When true, global single-char shortcuts (q, 1, 2, /) are suppressed.
    fn captures_input(&self) -> bool {
        false
    }

    /// Optional: called when the view becomes active.
    fn on_enter(&mut self, _state: &mut AppState, _action_tx: &mpsc::UnboundedSender<Action>) {}

    /// Optional: called when the view is backgrounded or popped.
    fn on_leave(&mut self, _state: &mut AppState) {}
}

// ── ViewStack ───────────────────────────────────────────────────────────

/// Navigation stack that owns concrete view instances.
pub struct ViewStack {
    stack: Vec<(ViewId, Box<dyn View>)>,
}

impl ViewStack {
    pub fn new() -> Self {
        let mut stack = Self { stack: vec![] };
        stack.stack.push((
            ViewId::Dashboard,
            Box::new(dashboard::DashboardView::default()),
        ));
        stack
    }

    /// The currently visible view (top of stack).
    pub fn active_view(&self) -> &dyn View {
        self.stack.last().expect("stack never empty").1.as_ref()
    }

    pub fn active_view_mut(&mut self) -> &mut dyn View {
        self.stack.last_mut().expect("stack never empty").1.as_mut()
    }

    pub fn active_id(&self) -> ViewId {
        self.stack.last().expect("stack never empty").0
    }

    /// Push an overlay view on top of the stack.
    pub fn push(&mut self, id: ViewId) {
        // Don't push if already on top
        if self.active_id() == id {
            return;
        }
        self.stack.push((id, Self::create_view(id)));
    }

    /// Pop the top view. Never pops the last (root) view.
    pub fn pop(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }

    pub fn can_pop(&self) -> bool {
        self.stack.len() > 1
    }

    /// Switch to a root view, clearing all overlays.
    pub fn switch_to(&mut self, id: ViewId) {
        // Clear overlays
        while self.stack.len() > 1 {
            self.stack.pop();
        }
        // Replace root if different
        if self.stack[0].0 != id {
            self.stack[0] = (id, Self::create_view(id));
        }
    }

    fn create_view(id: ViewId) -> Box<dyn View> {
        match id {
            ViewId::Dashboard => Box::new(dashboard::DashboardView::default()),
            ViewId::ProjectBrowser => Box::new(project_browser::ProjectBrowserView::default()),
            ViewId::TaskSearch => Box::new(task_search::TaskSearchView::default()),
            ViewId::AgentAttach => Box::new(agent_attach::AgentAttachView::default()),
            ViewId::TaskWizard => Box::new(task_wizard::TaskWizardView::default()),
            ViewId::Help => Box::new(help::HelpView::default()),
        }
    }
}
