use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;
use crate::tui::widgets::dir_picker::{DirPicker, PickerEvent};

use super::View;

#[derive(Debug, Clone, Copy, PartialEq)]
enum WelcomeMode {
    Menu,
    PickDirectory,
}

#[derive(Debug)]
pub struct WelcomeView {
    mode: WelcomeMode,
    selected: usize,
    picker: DirPicker,
    message: Option<(String, bool)>, // (text, is_error)
}

impl Default for WelcomeView {
    fn default() -> Self {
        Self {
            mode: WelcomeMode::Menu,
            selected: 0,
            picker: DirPicker::new(""),
            message: None,
        }
    }
}

impl View for WelcomeView {
    fn render(&self, frame: &mut Frame, area: Rect, _state: &AppState, theme: &Theme) {
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage(10),
                Constraint::Min(20),
                Constraint::Length(1),
            ])
            .split(area);

        let inner = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(10),
                Constraint::Min(50),
                Constraint::Percentage(10),
            ])
            .split(outer[1]);

        let content_area = inner[1];

        match self.mode {
            WelcomeMode::Menu => self.render_menu(frame, content_area, theme),
            WelcomeMode::PickDirectory => self.render_pick(frame, content_area, theme),
        }

        // Hint bar
        let hints = match self.mode {
            WelcomeMode::Menu => Line::from(vec![
                Span::styled(" [↑↓]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" select  ", theme.dimmed()),
                Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" confirm  ", theme.dimmed()),
                Span::styled("[q]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" quit  ", theme.dimmed()),
                Span::styled("[Ctrl+C]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" quit", theme.dimmed()),
            ]),
            WelcomeMode::PickDirectory => Line::from(vec![
                Span::styled(" [Tab]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" complete  ", theme.dimmed()),
                Span::styled("[Ctrl+B]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" browse  ", theme.dimmed()),
                Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" register  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" back", theme.dimmed()),
            ]),
        };
        frame.render_widget(Paragraph::new(hints).style(theme.base()), outer[2]);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        _state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match self.mode {
            WelcomeMode::Menu => self.handle_menu_key(key),
            WelcomeMode::PickDirectory => self.handle_pick_key(key, action_tx),
        }
    }

    fn captures_input(&self) -> bool {
        self.mode == WelcomeMode::PickDirectory
    }
}

impl WelcomeView {
    fn render_menu(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(6), // header
                Constraint::Min(8),   // menu
            ])
            .split(area);

        // Header
        let header = vec![
            Line::from(""),
            Line::from(Span::styled(
                "Welcome to Herd 🐑 ",
                ratatui::style::Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .alignment(Alignment::Center),
            Line::from(""),
            Line::from(Span::styled(
                "Multi-agent task manager for AI-assisted development",
                theme.dimmed(),
            ))
            .alignment(Alignment::Center),
            Line::from(""),
        ];
        frame.render_widget(Paragraph::new(header), chunks[0]);

        // Menu
        let mut lines = vec![
            Line::from(Span::styled(
                "  Register your first project:",
                ratatui::style::Style::default()
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
        ];

        let options = [
            "Register a local directory",
            "Clone from a git URL (coming soon)",
        ];
        for (i, opt) in options.iter().enumerate() {
            let (icon, style) = if i == self.selected {
                ("▸ ", ratatui::style::Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD))
            } else {
                ("  ", theme.dimmed())
            };
            lines.push(Line::from(vec![
                Span::styled(format!("    {icon}"), style),
                Span::styled(*opt, style),
            ]));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Or from CLI: herd register [name] [path]",
            theme.dimmed(),
        )));

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border_style(true))
            .title(" Herd ");
        frame.render_widget(Paragraph::new(lines).block(block), chunks[1]);
    }

    fn render_pick(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(4),  // title + message
                Constraint::Min(10),   // picker
            ])
            .split(area);

        // Title + message
        let mut header_lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                "  Select a project directory:",
                ratatui::style::Style::default()
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD),
            )),
        ];

        if let Some((ref msg, is_error)) = self.message {
            let style = if is_error {
                ratatui::style::Style::default().fg(ratatui::style::Color::Red)
            } else {
                ratatui::style::Style::default().fg(ratatui::style::Color::Green)
            };
            header_lines.push(Line::from(Span::styled(format!("  {msg}"), style)));
        } else {
            header_lines.push(Line::from(""));
        }

        frame.render_widget(Paragraph::new(header_lines), chunks[0]);

        // Dir picker
        self.picker.render(frame, chunks[1], theme);
    }

    fn handle_menu_key(&mut self, key: KeyEvent) -> bool {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Up | KeyCode::Char('k')) => {
                self.selected = self.selected.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Down | KeyCode::Char('j')) => {
                self.selected = (self.selected + 1).min(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                if self.selected == 0 {
                    self.mode = WelcomeMode::PickDirectory;
                    self.picker = DirPicker::new("");
                    self.message = None;
                }
                true
            }
            _ => false,
        }
    }

    fn handle_pick_key(
        &mut self,
        key: KeyEvent,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match self.picker.handle_key(key) {
            PickerEvent::Selected(path) => {
                self.try_register(&path, action_tx);
                true
            }
            PickerEvent::Cancelled => {
                self.mode = WelcomeMode::Menu;
                true
            }
            PickerEvent::Consumed => true,
            PickerEvent::Ignored => false,
        }
    }

    fn try_register(
        &mut self,
        raw_path: &std::path::Path,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) {
        use herd_core::config::mutation::{add_project_to_config, find_duplicate_project};
        use herd_core::config::schema::{HerdConfig, ProjectConfig};
        use herd_core::git_detect;

        // Resolve path
        let abs_path = match std::fs::canonicalize(raw_path) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some((format!("Invalid path: {e}"), true));
                return;
            }
        };

        if !abs_path.is_dir() {
            self.message = Some(("Path is not a directory".to_string(), true));
            return;
        }

        // Ensure config exists
        let config_path = HerdConfig::default_path();
        if !config_path.exists() {
            if let Some(parent) = config_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&config_path, "[defaults]\nmain_branch = \"main\"\n");
        }

        // Detect git info
        let is_git = git_detect::is_git_repo(&abs_path);
        let remote_url = if is_git { git_detect::git_detect_remote(&abs_path) } else { None };
        let main_branch = if is_git { git_detect::git_detect_main_branch(&abs_path) } else { None };
        let auto_name = if is_git {
            git_detect::git_detect_repo_name(&abs_path)
        } else {
            abs_path.file_name().and_then(|n| n.to_str()).map(|s| s.to_string())
        };

        let project_name = auto_name.unwrap_or_else(|| "my-project".to_string());

        // Check duplicates
        match find_duplicate_project(&config_path, remote_url.as_deref(), Some(&abs_path)) {
            Ok(Some(existing)) => {
                self.message = Some((format!("Already registered as '{existing}'"), true));
                return;
            }
            Err(e) => {
                self.message = Some((format!("Config error: {e}"), true));
                return;
            }
            Ok(None) => {}
        }

        // Register
        let project = ProjectConfig {
            name: project_name.clone(),
            remote_url,
            main_branch,
            checkouts: vec![abs_path],
            setup_commands: vec![],
            agent_command: None,
            agent_type: None,
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            worktree_create_command: None,
            worktree_remove_command: None,
            cleanup_commands: vec![],
            auto_cleanup: None,
        };

        match add_project_to_config(&config_path, &project) {
            Ok(()) => {
                self.message = Some((
                    format!("✓  Registered '{project_name}'! Loading..."),
                    false,
                ));
                let _ = action_tx.send(Action::LoadDashboard);
            }
            Err(e) => {
                self.message = Some((format!("Failed: {e}"), true));
            }
        }
    }
}

