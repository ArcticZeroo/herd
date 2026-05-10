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
    CloneUrl,
    ClonePickDest,
}

#[derive(Debug)]
pub struct WelcomeView {
    mode: WelcomeMode,
    selected: usize,
    picker: DirPicker,
    url_input: String,
    message: Option<(String, bool)>, // (text, is_error)
}

impl Default for WelcomeView {
    fn default() -> Self {
        Self {
            mode: WelcomeMode::Menu,
            selected: 0,
            picker: DirPicker::new(""),
            url_input: String::new(),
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
            WelcomeMode::PickDirectory | WelcomeMode::ClonePickDest => {
                self.render_pick(frame, content_area, theme);
            }
            WelcomeMode::CloneUrl => self.render_clone_url(frame, content_area, theme),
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
            WelcomeMode::PickDirectory | WelcomeMode::ClonePickDest => Line::from(vec![
                Span::styled(" [Tab]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" complete  ", theme.dimmed()),
                Span::styled("[Ctrl+B]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" browse  ", theme.dimmed()),
                Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" register  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" back", theme.dimmed()),
            ]),
            WelcomeMode::CloneUrl => Line::from(vec![
                Span::styled(" [Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" next  ", theme.dimmed()),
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
            WelcomeMode::CloneUrl => self.handle_clone_url_key(key),
            WelcomeMode::ClonePickDest => self.handle_clone_pick_dest_key(key, action_tx),
        }
    }

    fn captures_input(&self) -> bool {
        matches!(self.mode, WelcomeMode::PickDirectory | WelcomeMode::CloneUrl | WelcomeMode::ClonePickDest)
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
            "Clone from a git URL",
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

        let title = match self.mode {
            WelcomeMode::ClonePickDest => "  Select a destination directory for clone:",
            _ => "  Select a project directory:",
        };
        let mut header_lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                title,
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
                match self.selected {
                    0 => {
                        self.mode = WelcomeMode::PickDirectory;
                        self.picker = DirPicker::new("");
                        self.message = None;
                    }
                    1 => {
                        self.mode = WelcomeMode::CloneUrl;
                        self.url_input.clear();
                        self.message = None;
                    }
                    _ => {}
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
        let action_remote_url = remote_url.clone();
        let action_main_branch = main_branch.clone();
        let project = ProjectConfig {
            name: project_name.clone(),
            remote_url,
            main_branch,
            git_roots: vec![abs_path.clone()],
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
                let worktrees = git_detect::git_detect_worktrees(&abs_path);
                if worktrees.len() > 1 {
                    let wt_count = worktrees.len() - 1;
                    let _ = action_tx.send(Action::ShowNotification(
                        format!("Found {wt_count} existing worktree(s)"),
                    ));
                }
                self.message = Some((
                    format!("✓  Registered '{project_name}'! Loading..."),
                    false,
                ));
                let _ = action_tx.send(Action::RegisterProject {
                    name: project_name,
                    path: abs_path.to_string_lossy().to_string(),
                    remote_url: action_remote_url,
                    main_branch: action_main_branch,
                });
            }
            Err(e) => {
                self.message = Some((format!("Failed: {e}"), true));
            }
        }
    }

    fn render_clone_url(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(6),
                Constraint::Min(5),
            ])
            .split(area);

        let mut lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                "  Enter a git URL to clone:",
                ratatui::style::Style::default()
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
        ];

        if let Some((ref msg, is_error)) = self.message {
            let style = if is_error {
                ratatui::style::Style::default().fg(ratatui::style::Color::Red)
            } else {
                ratatui::style::Style::default().fg(ratatui::style::Color::Green)
            };
            lines.push(Line::from(Span::styled(format!("  {msg}"), style)));
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border_style(true))
            .title(" Clone Repository ");
        frame.render_widget(Paragraph::new(lines).block(block), chunks[0]);

        let input_line = Line::from(vec![
            Span::styled("  URL: ", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(&self.url_input, ratatui::style::Style::default().fg(theme.fg)),
            Span::styled("█", ratatui::style::Style::default().fg(theme.accent)),
        ]);
        frame.render_widget(Paragraph::new(input_line), chunks[1]);
    }

    fn handle_clone_url_key(&mut self, key: KeyEvent) -> bool {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Esc) => {
                self.mode = WelcomeMode::Menu;
                self.message = None;
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                let url = self.url_input.trim().to_string();
                if !is_valid_git_url(&url) {
                    let msg = if url.is_empty() {
                        "Please enter a URL".to_string()
                    } else {
                        "Does not look like a git URL".to_string()
                    };
                    self.message = Some((msg, true));
                    return true;
                }
                self.mode = WelcomeMode::ClonePickDest;
                self.picker = DirPicker::new("");
                self.message = None;
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                self.url_input.pop();
                true
            }
            (KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c)) => {
                self.url_input.push(c);
                true
            }
            _ => false,
        }
    }

    fn handle_clone_pick_dest_key(
        &mut self,
        key: KeyEvent,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match self.picker.handle_key(key) {
            PickerEvent::Selected(dest_dir) => {
                self.try_clone_and_register(&dest_dir, action_tx);
                true
            }
            PickerEvent::Cancelled => {
                self.mode = WelcomeMode::CloneUrl;
                self.message = None;
                true
            }
            PickerEvent::Consumed => true,
            PickerEvent::Ignored => false,
        }
    }

    fn try_clone_and_register(
        &mut self,
        dest_parent: &std::path::Path,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) {
        use herd_core::config::mutation::{add_project_to_config, find_duplicate_project};
        use herd_core::config::schema::{HerdConfig, ProjectConfig};

        let abs_dest = match std::fs::canonicalize(dest_parent) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some((format!("Invalid path: {e}"), true));
                return;
            }
        };

        if !abs_dest.is_dir() {
            self.message = Some(("Destination is not a directory".to_string(), true));
            return;
        }

        let url = self.url_input.trim();

        let repo_name = extract_repo_name(url);

        let clone_path = abs_dest.join(&repo_name);
        if clone_path.exists() {
            self.message = Some((format!("'{}' already exists in destination", repo_name), true));
            return;
        }

        self.message = Some((format!("Cloning '{repo_name}'..."), false));

        let output = std::process::Command::new("git")
            .args(["clone", url, clone_path.to_str().unwrap_or("")])
            .output();

        match output {
            Ok(result) if result.status.success() => {}
            Ok(result) => {
                let stderr = String::from_utf8_lossy(&result.stderr);
                self.message = Some((format!("Clone failed: {stderr}"), true));
                return;
            }
            Err(e) => {
                self.message = Some((format!("Failed to run git: {e}"), true));
                return;
            }
        }

        let config_path = HerdConfig::default_path();
        if !config_path.exists() {
            if let Some(parent) = config_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&config_path, "[defaults]\nmain_branch = \"main\"\n");
        }

        let remote_url = Some(url.to_string());
        let main_branch = herd_core::git_detect::git_detect_main_branch(&clone_path);

        match find_duplicate_project(&config_path, remote_url.as_deref(), Some(&clone_path)) {
            Ok(Some(existing)) => {
                self.message = Some((format!("✓  Cloned! Already registered as '{existing}'"), false));
                let _ = action_tx.send(Action::LoadDashboard);
                return;
            }
            Err(e) => {
                self.message = Some((format!("Cloned but config error: {e}"), true));
                return;
            }
            Ok(None) => {}
        }

        let action_main_branch = main_branch.clone();
        let project = ProjectConfig {
            name: repo_name.clone(),
            remote_url,
            main_branch,
            git_roots: vec![clone_path.clone()],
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
                    format!("✓  Cloned and registered '{repo_name}'! Loading..."),
                    false,
                ));
                let _ = action_tx.send(Action::RegisterProject {
                    name: repo_name,
                    path: clone_path.to_string_lossy().to_string(),
                    remote_url: Some(url.to_string()),
                    main_branch: action_main_branch,
                });
            }
            Err(e) => {
                self.message = Some((format!("Cloned but registration failed: {e}"), true));
            }
        }
    }
}

fn is_valid_git_url(url: &str) -> bool {
    let url = url.trim();
    !url.is_empty() && (url.contains("://") || url.contains('@') || url.ends_with(".git"))
}

fn extract_repo_name(url: &str) -> String {
    url.trim()
        .rsplit('/')
        .next()
        .unwrap_or("repo")
        .trim_end_matches(".git")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_url_validation_empty() {
        assert!(!is_valid_git_url(""));
        assert!(!is_valid_git_url("   "));
    }

    #[test]
    fn test_url_validation_https() {
        assert!(is_valid_git_url("https://github.com/user/repo.git"));
    }

    #[test]
    fn test_url_validation_ssh() {
        assert!(is_valid_git_url("git@github.com:user/repo.git"));
    }

    #[test]
    fn test_url_validation_plain_text() {
        assert!(!is_valid_git_url("not a url"));
    }

    #[test]
    fn test_url_validation_just_dot_git() {
        assert!(is_valid_git_url("something.git"));
    }

    #[test]
    fn test_repo_name_from_clone_url() {
        assert_eq!(extract_repo_name("https://github.com/user/repo.git"), "repo");
        // SSH colon-style: rsplit('/') gives "repo.git", then trim_end_matches removes ".git"
        assert_eq!(extract_repo_name("git@github.com:user/repo.git"), "repo");
        assert_eq!(extract_repo_name("https://github.com/user/myproject"), "myproject");
    }
}