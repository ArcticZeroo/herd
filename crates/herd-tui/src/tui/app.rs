use std::io;

use anyhow::Result;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

use crate::client::DaemonClient;

use super::actions::{Action, ActionHandler};
use super::event::{AppEvent, EventLoop};
use super::log_layer::LogBuffer;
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
    tick_count: u64,
    log_buffer: LogBuffer,
}

impl App {
    pub fn new(client: DaemonClient, log_buffer: LogBuffer) -> Self {
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        Self {
            state: AppState::new(client, action_tx.clone()),
            view_stack: ViewStack::new(ViewId::Loading),
            action_tx,
            action_rx,
            theme: Theme::default(),
            should_quit: false,
            tick_count: 0,
            log_buffer,
        }
    }

    pub async fn run(&mut self) -> Result<()> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        crossterm::execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;

        // Enable keyboard enhancement if the terminal supports it.
        // This prevents ghost key events from escape sequences (e.g. Enter → '[' '2' ';' 'R').
        let keyboard_enhanced = crossterm::execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::all())
        ).is_ok();

        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.clear()?;

        let mut event_loop = EventLoop::new(250);

        tracing::info!("TUI started, keyboard_enhanced={keyboard_enhanced}");

        self.action_tx.send(Action::LoadDashboard)?;

        loop {
            // Drain tracing log buffer every iteration
            self.state.log_viewer.drain_from(&self.log_buffer);
            // Drain daemon log buffer (received via gRPC streaming)
            self.state.log_viewer.drain_from(&self.state.daemon_log_buffer);

            let theme = &self.theme;
            let state = &self.state;
            let view = self.view_stack.active_view();
            terminal.draw(|frame| {
                view.render(frame, frame.area(), state, theme);
            })?;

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

        if keyboard_enhanced {
            let _ = crossterm::execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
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
                let active_view = self.view_stack.active_id();
                let global_handled = self.handle_global_key(key);
                tracing::debug!(
                    key = ?key.code,
                    view = ?active_view,
                    global_handled,
                    "key event"
                );
                if !global_handled {
                    let view = self.view_stack.active_view_mut();
                    let view_handled = view.handle_key(key, &mut self.state, &self.action_tx);
                    tracing::debug!(
                        view_handled,
                        new_active = ?self.view_stack.active_id(),
                        "view handle_key"
                    );
                }
            }
            AppEvent::Resize(w, h) => {
                self.state.terminal_size = (w, h);
            }
            AppEvent::Tick => {
                // Health check: if disconnected, try to reconnect every tick (~250ms)
                // If connected, do a periodic check every ~30s (120 ticks)
                self.tick_count += 1;
                if !self.state.connected {
                    // Retry every 4 ticks (~1s) when disconnected
                    if self.tick_count % 4 == 0 {
                        let _ = self.action_tx.send(Action::HealthCheck);
                    }
                } else if self.tick_count % 120 == 0 {
                    // Periodic liveness check when connected
                    let client = self.state.client.clone();
                    let tx = self.action_tx.clone();
                    tokio::spawn(async move {
                        if client.list_projects().await.is_err() {
                            if tx.send(Action::DaemonConnectionLost).is_err() {
                                tracing::warn!("action channel closed");
                            }
                        }
                    });
                }
            }
            AppEvent::Daemon(daemon_event) => {
                self.state.apply_daemon_event(daemon_event);
            }
        }
    }

    fn handle_global_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};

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
                tracing::info!("global handler: switching to ProjectBrowser via '2' key");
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
            // ? is Shift+/ on most keyboards
            (_, KeyCode::Char('?')) if !captures => {
                self.push_view_sync(ViewId::Help);
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('l')) if !captures => {
                self.push_view_sync(ViewId::LogViewer);
                true
            }
            // Arrow keys to switch between root views (Dashboard ↔ Projects)
            (KeyModifiers::NONE, KeyCode::Left) if !captures && !self.view_stack.can_pop() => {
                if self.state.projects.is_empty() {
                    false
                } else {
                    match self.view_stack.active_id() {
                        ViewId::ProjectBrowser => {
                            self.switch_view_sync(ViewId::Dashboard);
                            true
                        }
                        _ => false,
                    }
                }
            }
            (KeyModifiers::NONE, KeyCode::Right) if !captures && !self.view_stack.can_pop() => {
                tracing::info!("global handler: switching to ProjectBrowser via Right arrow");
                if self.state.projects.is_empty() {
                    false
                } else {
                    match self.view_stack.active_id() {
                        ViewId::Dashboard => {
                            self.switch_view_sync(ViewId::ProjectBrowser);
                            true
                        }
                        _ => false,
                    }
                }
            }
            _ => false,
        }
    }

    /// Push a view synchronously so it takes effect before the next key event.
    fn push_view_sync(&mut self, id: ViewId) {
        self.view_stack.push(id);
        let tx = self.action_tx.clone();
        self.view_stack.active_view_mut().on_enter(&mut self.state, &tx);
    }

    /// Switch root view synchronously.
    fn switch_view_sync(&mut self, id: ViewId) {
        self.view_stack.active_view_mut().on_leave(&mut self.state);
        self.view_stack.switch_to(id);
        let tx = self.action_tx.clone();
        self.view_stack.active_view_mut().on_enter(&mut self.state, &tx);
    }
}
