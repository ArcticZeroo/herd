//! Application-level state and the root render/update loop.
//!
//! ## Architecture
//!
//! ```text
//!  ┌──────────────────────────────────────────────────────┐
//!  │                    Terminal (crossterm)               │
//!  └────────────────────────┬─────────────────────────────┘
//!                           │ raw key/mouse/resize events
//!                           ▼
//!  ┌──────────────────────────────────────────────────────┐
//!  │                  EventLoop (event.rs)                 │
//!  │  merges: terminal events + daemon events + ticks      │
//!  └────────────────────────┬─────────────────────────────┘
//!                           │ AppEvent
//!                           ▼
//!  ┌──────────────────────────────────────────────────────┐
//!  │                   App (app.rs)                        │
//!  │  ┌────────────┐  ┌────────────┐  ┌───────────────┐   │
//!  │  │  ViewStack  │  │  AppState  │  │ ActionSender  │   │
//!  │  │ (nav model) │  │ (data)     │  │ (async cmds)  │   │
//!  │  └────────────┘  └────────────┘  └───────────────┘   │
//!  └──────────────────────────────────────────────────────┘
//!                           │
//!           ┌───────────────┼──────────────────┐
//!           ▼               ▼                  ▼
//!     DashboardView   ProjectBrowser   TaskSearchView ...
//! ```

use std::io;

use anyhow::Result;
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

use crate::daemon::DaemonClient;

use super::actions::{Action, ActionHandler};
use super::event::{AppEvent, EventLoop};
use super::state::AppState;
use super::theme::Theme;
use super::views::{ViewId, ViewStack};

pub struct App {
    state: AppState,
    view_stack: ViewStack,
    action_tx: mpsc::UnboundedSender<Action>,
    action_rx: mpsc::UnboundedReceiver<Action>,
    theme: Theme,
    should_quit: bool,
}

impl App {
    pub fn new(client: DaemonClient) -> Self {
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        Self {
            state: AppState::new(client, action_tx.clone()),
            view_stack: ViewStack::new(),
            action_tx,
            action_rx,
            theme: Theme::default(),
            should_quit: false,
        }
    }

    /// Run the main TUI loop. Owns the terminal for its lifetime.
    pub async fn run(&mut self) -> Result<()> {
        // Terminal setup
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        crossterm::execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.clear()?;

        let event_loop = EventLoop::new(250); // 4 Hz tick

        // Kick off initial data load
        self.action_tx.send(Action::LoadDashboard)?;

        // ── Main loop ────────────────────────────────────────────────
        loop {
            // Draw
            let theme = &self.theme;
            let state = &self.state;
            let view = self.view_stack.active_view();
            terminal.draw(|frame| {
                view.render(frame, frame.area(), state, theme);
            })?;

            // Handle events (non-blocking select across sources)
            tokio::select! {
                Some(event) = event_loop.next() => {
                    self.handle_event(event);
                }
                Some(action) = self.action_rx.recv() => {
                    ActionHandler::handle(action, &mut self.state, &mut self.view_stack, &mut self.should_quit).await;
                }
            }

            if self.should_quit {
                break;
            }
        }

        // Teardown
        disable_raw_mode()?;
        crossterm::execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        )?;
        terminal.show_cursor()?;

        Ok(())
    }

    fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Key(key) => {
                // Global keys first, then delegate to active view
                if !self.handle_global_key(key) {
                    let view = self.view_stack.active_view_mut();
                    view.handle_key(key, &mut self.state, &self.action_tx);
                }
            }
            AppEvent::Resize(w, h) => {
                self.state.terminal_size = (w, h);
            }
            AppEvent::Tick => {
                // Opportunity for animations, spinners, elapsed timers
            }
            AppEvent::Daemon(daemon_event) => {
                self.state.apply_daemon_event(daemon_event);
            }
        }
    }

    /// Global keybindings that work in every view.
    /// Returns `true` if the key was consumed.
    fn handle_global_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};

        match (key.modifiers, key.code) {
            (KeyModifiers::CONTROL, KeyCode::Char('c'))
            | (KeyModifiers::NONE, KeyCode::Char('q'))
                if !self.view_stack.active_view().captures_input() =>
            {
                self.should_quit = true;
                true
            }
            (KeyModifiers::NONE, KeyCode::Esc) => {
                if self.view_stack.can_pop() {
                    self.view_stack.pop();
                    true
                } else {
                    false
                }
            }
            // Global navigation shortcuts
            (KeyModifiers::NONE, KeyCode::Char('1')) if !self.view_stack.active_view().captures_input() => {
                self.view_stack.switch_to(ViewId::Dashboard);
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('2')) if !self.view_stack.active_view().captures_input() => {
                self.view_stack.switch_to(ViewId::ProjectBrowser);
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('/')) if !self.view_stack.active_view().captures_input() => {
                self.view_stack.push(ViewId::TaskSearch);
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('?')) if !self.view_stack.active_view().captures_input() => {
                self.view_stack.push(ViewId::Help);
                true
            }
            _ => false,
        }
    }
}
