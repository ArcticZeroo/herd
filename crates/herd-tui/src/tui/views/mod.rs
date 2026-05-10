pub mod dashboard;
pub mod project_browser;
pub mod session_adopt;
pub mod task_search;
pub mod agent_attach;
pub mod task_wizard;
pub mod help;
pub mod log_viewer;
pub mod welcome;
pub mod loading;

use crossterm::event::KeyEvent;
use ratatui::Frame;
use ratatui::layout::Rect;
use tokio::sync::mpsc;

use super::actions::Action;
use super::state::AppState;
use super::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewId {
    Loading,
    Dashboard,
    ProjectBrowser,
    TaskSearch,
    SessionAdopt,
    AgentAttach,
    TaskWizard,
    Help,
    LogViewer,
    Welcome,
}

impl ViewId {
    pub fn is_root(self) -> bool {
        matches!(self, ViewId::Dashboard | ViewId::ProjectBrowser)
    }
}

pub trait View {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme);

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool;

    fn captures_input(&self) -> bool {
        false
    }

    fn on_enter(&mut self, _state: &mut AppState, _action_tx: &mpsc::UnboundedSender<Action>) {}
    fn on_leave(&mut self, _state: &mut AppState) {}
}

pub struct ViewStack {
    stack: Vec<(ViewId, Box<dyn View>)>,
}

impl ViewStack {
    pub fn new(initial: ViewId) -> Self {
        let mut stack = Self { stack: vec![] };
        stack.stack.push((initial, Self::create_view(initial)));
        stack
    }

    pub fn active_view(&self) -> &dyn View {
        self.stack.last().expect("stack never empty").1.as_ref()
    }

    pub fn active_view_mut(&mut self) -> &mut dyn View {
        self.stack.last_mut().expect("stack never empty").1.as_mut()
    }

    pub fn active_id(&self) -> ViewId {
        self.stack.last().expect("stack never empty").0
    }

    pub fn push(&mut self, id: ViewId) {
        if self.active_id() == id {
            return;
        }
        self.stack.push((id, Self::create_view(id)));
    }

    pub fn pop(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }

    pub fn can_pop(&self) -> bool {
        self.stack.len() > 1
    }

    pub fn switch_to(&mut self, id: ViewId) {
        while self.stack.len() > 1 {
            self.stack.pop();
        }
        if self.stack[0].0 != id {
            self.stack[0] = (id, Self::create_view(id));
        }
    }

    fn create_view(id: ViewId) -> Box<dyn View> {
        match id {
            ViewId::Loading => Box::new(loading::LoadingView::default()),
            ViewId::Dashboard => Box::new(dashboard::DashboardView::default()),
            ViewId::ProjectBrowser => Box::new(project_browser::ProjectBrowserView::default()),
            ViewId::TaskSearch => Box::new(task_search::TaskSearchView::default()),
            ViewId::SessionAdopt => Box::new(session_adopt::SessionAdoptView::default()),
            ViewId::AgentAttach => Box::new(agent_attach::AgentAttachView::default()),
            ViewId::TaskWizard => Box::new(task_wizard::TaskWizardView::default()),
            ViewId::Help => Box::new(help::HelpView::default()),
            ViewId::LogViewer => Box::new(log_viewer::LogViewerView::default()),
            ViewId::Welcome => Box::new(welcome::WelcomeView::default()),
        }
    }
}
