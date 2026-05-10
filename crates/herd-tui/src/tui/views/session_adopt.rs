use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use herd_core::copilot_sessions::{self, CopilotSession};

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug)]
enum MainBranchPrompt {
    /// Asking user: continue on main or enter a new branch?
    Choosing { session: CopilotSession, main_branch: String },
    /// User chose to enter a new branch name.
    EnteringBranch { session: CopilotSession, input: String },
}

#[derive(Debug)]
pub struct SessionAdoptView {
    sessions: Vec<CopilotSession>,
    filtered: Vec<usize>,
    query: String,
    selected: usize,
    error: Option<String>,
    /// When set, the user selected a session on the main branch and we're prompting.
    main_branch_prompt: Option<MainBranchPrompt>,
}

impl Default for SessionAdoptView {
    fn default() -> Self {
        Self {
            sessions: Vec::new(),
            filtered: Vec::new(),
            query: String::new(),
            selected: 0,
            error: None,
            main_branch_prompt: None,
        }
    }
}

impl SessionAdoptView {
    fn load_sessions(&mut self) {
        let db_path = match copilot_sessions::copilot_session_store_path() {
            Some(p) => p,
            None => {
                self.error = Some("Copilot session-store.db not found (~/.copilot/session-store.db)".into());
                return;
            }
        };

        if let Err(e) = copilot_sessions::validate_session_store_schema(&db_path) {
            self.error = Some(e);
            return;
        }

        match copilot_sessions::list_copilot_sessions(&db_path, 50, None) {
            Ok(sessions) => {
                self.sessions = sessions;
                self.refilter();
                self.error = None;
            }
            Err(e) => {
                self.error = Some(format!("Failed to load sessions: {e}"));
            }
        }
    }

    fn refilter(&mut self) {
        if self.query.is_empty() {
            self.filtered = (0..self.sessions.len()).collect();
        } else {
            let q = self.query.to_lowercase();
            self.filtered = self
                .sessions
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    s.summary
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&q)
                        || s.cwd.to_lowercase().contains(&q)
                        || s.branch
                            .as_deref()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&q)
                })
                .map(|(i, _)| i)
                .collect();
        }
        // Clamp selection
        if self.filtered.is_empty() {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(self.filtered.len() - 1);
        }
    }

    fn selected_session(&self) -> Option<&CopilotSession> {
        self.filtered
            .get(self.selected)
            .and_then(|&idx| self.sessions.get(idx))
    }

    /// Check whether the session's branch matches the main branch of its project.
    fn is_on_main_branch(session: &CopilotSession, projects: &[herd_core::model::Project]) -> bool {
        let session_branch = match session.branch.as_deref() {
            Some(b) => b,
            None => return false, // unknown branch — don't warn
        };

        // Common main-branch names as fallback if no project matches.
        const COMMON_MAIN: &[&str] = &["main", "master"];

        let matched_project = projects.iter().find(|p| {
            if let Some(ref wd) = p.working_dir {
                let wd_str = wd.to_string_lossy();
                session.cwd.starts_with(wd_str.as_ref())
            } else {
                false
            }
        });

        if let Some(project) = matched_project {
            session_branch == project.main_branch
        } else {
            COMMON_MAIN.contains(&session_branch)
        }
    }

    /// Dispatch the AdoptSession action, optionally overriding the branch.
    fn dispatch_adopt(
        action_tx: &mpsc::UnboundedSender<Action>,
        session: CopilotSession,
        branch_override: Option<String>,
    ) {
        let branch = branch_override.or(session.branch);
        let _ = action_tx.send(Action::AdoptSession {
            session_id: session.id,
            cwd: session.cwd,
            summary: session.summary,
            branch,
        });
    }
}

impl View for SessionAdoptView {
    fn render(&self, frame: &mut Frame, area: Rect, _state: &AppState, theme: &Theme) {
        let panel = centered_rect(80, 70, area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(3), Constraint::Length(1)])
            .split(panel);

        // Search input
        let input_block = Block::default()
            .borders(Borders::ALL)
            .title(" Adopt Copilot Session ")
            .border_style(theme.border_style(true));

        let input_text = format!("  🔍 {}", self.query);
        frame.render_widget(
            Paragraph::new(input_text).block(input_block),
            chunks[0],
        );

        // Session list or error
        if let Some(ref err) = self.error {
            let err_block = Block::default()
                .borders(Borders::ALL)
                .title(" Error ")
                .border_style(theme.border_style(false));
            let msg = vec![
                Line::from(""),
                Line::from(Span::styled(
                    format!("  {err}"),
                    ratatui::style::Style::default().fg(theme.status_failed),
                )),
            ];
            frame.render_widget(Paragraph::new(msg).block(err_block), chunks[1]);
        } else if self.filtered.is_empty() {
            let empty_block = Block::default()
                .borders(Borders::ALL)
                .title(format!(" 0 / {} sessions ", self.sessions.len()))
                .border_style(theme.border_style(false));
            let msg = if self.sessions.is_empty() {
                "  No Copilot sessions found."
            } else {
                "  No matching sessions."
            };
            let lines = vec![
                Line::from(""),
                Line::from(Span::styled(msg, theme.dimmed())),
            ];
            frame.render_widget(Paragraph::new(lines).block(empty_block), chunks[1]);
        } else {
            let mut items: Vec<ListItem> = Vec::new();
            for (i, &session_idx) in self.filtered.iter().enumerate() {
                let session = &self.sessions[session_idx];
                let is_selected = i == self.selected;
                let icon = if is_selected { "▸" } else { " " };
                let style = if is_selected {
                    theme.selected()
                } else {
                    theme.base()
                };

                let branch = session.branch.as_deref().unwrap_or("?");
                let summary = session.summary.as_deref().unwrap_or("(no summary)");
                let cwd_display = shorten_path(&session.cwd, 30);
                let updated = &session.updated_at;
                let date = if updated.len() > 10 { &updated[..10] } else { updated };

                items.push(ListItem::new(Line::from(vec![
                    Span::styled(format!("  {icon} "), style),
                    Span::styled(
                        format!("[{branch}] "),
                        style.fg(theme.accent).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        truncate_str(summary, 40),
                        style.fg(theme.fg),
                    ),
                    Span::styled(
                        format!(" ({cwd_display})"),
                        style.fg(theme.fg_dim),
                    ),
                    Span::styled(
                        format!(" — {date}"),
                        style.fg(theme.fg_dim),
                    ),
                ])));
            }

            let list_block = Block::default()
                .borders(Borders::ALL)
                .title(format!(
                    " {} / {} sessions ",
                    self.filtered.len(),
                    self.sessions.len()
                ))
                .border_style(theme.border_style(false));

            frame.render_widget(List::new(items).block(list_block), chunks[1]);
        }

        // Hint bar (changes when prompt is active)
        if let Some(ref prompt) = self.main_branch_prompt {
            match prompt {
                MainBranchPrompt::Choosing { main_branch, .. } => {
                    let hints = Line::from(vec![
                        Span::styled(
                            format!(" ⚠ Session is on [{main_branch}].  "),
                            ratatui::style::Style::default().fg(theme.status_failed),
                        ),
                        Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                        Span::styled(" keep on main  ", theme.dimmed()),
                        Span::styled("[b]", ratatui::style::Style::default().fg(theme.accent)),
                        Span::styled(" enter branch name  ", theme.dimmed()),
                        Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                        Span::styled(" cancel", theme.dimmed()),
                    ]);
                    frame.render_widget(Paragraph::new(hints).style(theme.base()), chunks[2]);
                }
                MainBranchPrompt::EnteringBranch { input, .. } => {
                    let hints = Line::from(vec![
                        Span::styled(" Branch: ", theme.dimmed()),
                        Span::styled(
                            format!("{input}▏"),
                            ratatui::style::Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled("  [Enter]", ratatui::style::Style::default().fg(theme.accent)),
                        Span::styled(" adopt  ", theme.dimmed()),
                        Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                        Span::styled(" cancel", theme.dimmed()),
                    ]);
                    frame.render_widget(Paragraph::new(hints).style(theme.base()), chunks[2]);
                }
            }
        } else {
            let hints = Line::from(vec![
                Span::styled(" [Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" adopt  ", theme.dimmed()),
                Span::styled("[↑/↓]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" navigate  ", theme.dimmed()),
                Span::styled("[type]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" filter  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" back", theme.dimmed()),
            ]);
            frame.render_widget(Paragraph::new(hints).style(theme.base()), chunks[2]);
        }
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        // If we're in the main-branch prompt, handle that first.
        if let Some(ref mut prompt) = self.main_branch_prompt {
            match prompt {
                MainBranchPrompt::Choosing { session, .. } => {
                    match (key.modifiers, key.code) {
                        (KeyModifiers::NONE, KeyCode::Esc) => {
                            self.main_branch_prompt = None;
                        }
                        (KeyModifiers::NONE, KeyCode::Enter) => {
                            // Keep on main — adopt as-is.
                            let session = session.clone();
                            self.main_branch_prompt = None;
                            Self::dispatch_adopt(action_tx, session, None);
                        }
                        (KeyModifiers::NONE, KeyCode::Char('b')) => {
                            // Switch to branch-name input.
                            let session = session.clone();
                            self.main_branch_prompt = Some(MainBranchPrompt::EnteringBranch {
                                session,
                                input: String::new(),
                            });
                        }
                        _ => {}
                    }
                    return true;
                }
                MainBranchPrompt::EnteringBranch { session, input } => {
                    match (key.modifiers, key.code) {
                        (KeyModifiers::NONE, KeyCode::Esc) => {
                            self.main_branch_prompt = None;
                        }
                        (KeyModifiers::NONE, KeyCode::Enter) => {
                            let branch_override = if input.trim().is_empty() {
                                None
                            } else {
                                Some(input.trim().to_string())
                            };
                            let session = session.clone();
                            self.main_branch_prompt = None;
                            Self::dispatch_adopt(action_tx, session, branch_override);
                        }
                        (KeyModifiers::NONE, KeyCode::Backspace) => {
                            input.pop();
                        }
                        (KeyModifiers::NONE, KeyCode::Char(c)) => {
                            input.push(c);
                        }
                        _ => {}
                    }
                    return true;
                }
            }
        }

        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Esc) => {
                let _ = action_tx.send(Action::PopView);
                true
            }
            (KeyModifiers::NONE, KeyCode::Up) | (KeyModifiers::NONE, KeyCode::Char('k'))
                if self.query.is_empty() =>
            {
                self.selected = self.selected.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Down) | (KeyModifiers::NONE, KeyCode::Char('j'))
                if self.query.is_empty() =>
            {
                if !self.filtered.is_empty() {
                    self.selected = (self.selected + 1).min(self.filtered.len() - 1);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Up) => {
                self.selected = self.selected.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Down) => {
                if !self.filtered.is_empty() {
                    self.selected = (self.selected + 1).min(self.filtered.len() - 1);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                if let Some(session) = self.selected_session().cloned() {
                    // Check if this session is on the project's main branch.
                    let is_main = Self::is_on_main_branch(&session, &state.projects);
                    if is_main {
                        let main_branch = session.branch.clone().unwrap_or_else(|| "main".into());
                        self.main_branch_prompt = Some(MainBranchPrompt::Choosing {
                            session,
                            main_branch,
                        });
                    } else {
                        Self::dispatch_adopt(action_tx, session, None);
                    }
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                self.query.pop();
                self.refilter();
                true
            }
            (KeyModifiers::NONE, KeyCode::Char(c)) => {
                self.query.push(c);
                self.selected = 0;
                self.refilter();
                true
            }
            _ => false,
        }
    }

    fn captures_input(&self) -> bool {
        true
    }

    fn on_enter(&mut self, _state: &mut AppState, _action_tx: &mpsc::UnboundedSender<Action>) {
        self.query.clear();
        self.selected = 0;
        self.error = None;
        self.main_branch_prompt = None;
        self.load_sessions();
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

fn shorten_path(path: &str, max_len: usize) -> String {
    if path.len() <= max_len {
        path.to_string()
    } else {
        format!("...{}", &path[path.len() - (max_len - 3)..])
    }
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}…", &s[..max_len - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use herd_core::copilot_sessions::CopilotSession;

    fn make_session(id: &str, cwd: &str, branch: Option<&str>, summary: Option<&str>) -> CopilotSession {
        CopilotSession {
            id: id.to_string(),
            cwd: cwd.to_string(),
            repository: None,
            branch: branch.map(|s| s.to_string()),
            summary: summary.map(|s| s.to_string()),
            created_at: "2025-01-01T00:00:00Z".to_string(),
            updated_at: "2025-01-01T00:00:00Z".to_string(),
        }
    }

    fn make_view(sessions: Vec<CopilotSession>) -> SessionAdoptView {
        let len = sessions.len();
        SessionAdoptView {
            sessions,
            filtered: (0..len).collect(),
            query: String::new(),
            selected: 0,
            error: None,
            main_branch_prompt: None,
        }
    }

    #[test]
    fn test_shorten_path_short() {
        assert_eq!(shorten_path("/home/user", 20), "/home/user");
    }

    #[test]
    fn test_shorten_path_long() {
        let result = shorten_path("/very/long/path/to/some/project", 15);
        assert!(result.starts_with("..."));
        assert_eq!(result.len(), 15);
    }

    #[test]
    fn test_truncate_str_short() {
        assert_eq!(truncate_str("hello", 10), "hello");
    }

    #[test]
    fn test_truncate_str_long() {
        let result = truncate_str("a]very long summary text here", 10);
        assert!(result.ends_with('…'));
        // 9 chars + "…"
        assert_eq!(result.chars().count(), 10);
    }

    #[test]
    fn test_refilter_empty_query() {
        let mut view = make_view(vec![
            make_session("1", "/a", Some("main"), Some("Fix bug")),
            make_session("2", "/b", Some("dev"), Some("Add feature")),
        ]);
        view.query = String::new();
        view.refilter();
        assert_eq!(view.filtered.len(), 2);
    }

    #[test]
    fn test_refilter_matches_summary() {
        let mut view = make_view(vec![
            make_session("1", "/a", Some("main"), Some("Fix critical bug")),
            make_session("2", "/b", Some("dev"), Some("Add feature")),
        ]);
        view.query = "critical".to_string();
        view.refilter();
        assert_eq!(view.filtered, vec![0]);
    }

    #[test]
    fn test_refilter_matches_branch() {
        let mut view = make_view(vec![
            make_session("1", "/a", Some("main"), Some("Fix bug")),
            make_session("2", "/b", Some("feature-x"), Some("Add stuff")),
        ]);
        view.query = "feature-x".to_string();
        view.refilter();
        assert_eq!(view.filtered, vec![1]);
    }

    #[test]
    fn test_refilter_matches_cwd() {
        let mut view = make_view(vec![
            make_session("1", "/home/user/projectA", Some("main"), None),
            make_session("2", "/home/user/projectB", Some("main"), None),
        ]);
        view.query = "projectB".to_string();
        view.refilter();
        assert_eq!(view.filtered, vec![1]);
    }

    #[test]
    fn test_refilter_no_match() {
        let mut view = make_view(vec![
            make_session("1", "/a", Some("main"), Some("Fix bug")),
        ]);
        view.query = "zzzznotfound".to_string();
        view.refilter();
        assert!(view.filtered.is_empty());
    }

    #[test]
    fn test_refilter_clamps_selection() {
        let mut view = make_view(vec![
            make_session("1", "/a", Some("main"), Some("Fix bug")),
            make_session("2", "/b", Some("dev"), Some("Add feature")),
            make_session("3", "/c", Some("test"), Some("Test thing")),
        ]);
        view.selected = 2; // pointing at last item
        view.query = "Fix".to_string();
        view.refilter();
        // Only one result, selection should be clamped to 0
        assert_eq!(view.filtered.len(), 1);
        assert_eq!(view.selected, 0);
    }

    #[test]
    fn test_selected_session_valid() {
        let view = make_view(vec![
            make_session("1", "/a", Some("main"), Some("Fix bug")),
            make_session("2", "/b", Some("dev"), Some("Add feature")),
        ]);
        let session = view.selected_session().unwrap();
        assert_eq!(session.id, "1");
    }

    #[test]
    fn test_selected_session_empty() {
        let view = SessionAdoptView {
            sessions: vec![],
            filtered: vec![],
            query: String::new(),
            selected: 0,
            error: None,
            main_branch_prompt: None,
        };
        assert!(view.selected_session().is_none());
    }

    #[test]
    fn test_is_on_main_branch_matches_project() {
        use herd_core::model::Project;
        let session = make_session("1", "/home/user/myproject", Some("main"), None);
        let mut p = Project::new("myproject");
        p.working_dir = Some(std::path::PathBuf::from("/home/user/myproject"));
        assert!(SessionAdoptView::is_on_main_branch(&session, &[p]));
    }

    #[test]
    fn test_is_on_main_branch_different_branch() {
        use herd_core::model::Project;
        let session = make_session("1", "/home/user/myproject", Some("feature-x"), None);
        let mut p = Project::new("myproject");
        p.working_dir = Some(std::path::PathBuf::from("/home/user/myproject"));
        assert!(!SessionAdoptView::is_on_main_branch(&session, &[p]));
    }

    #[test]
    fn test_is_on_main_branch_custom_main() {
        use herd_core::model::Project;
        let session = make_session("1", "/work/office", Some("official/hxcore"), None);
        let mut p = Project::new("office");
        p.main_branch = "official/hxcore".into();
        p.working_dir = Some(std::path::PathBuf::from("/work/office"));
        assert!(SessionAdoptView::is_on_main_branch(&session, &[p]));
    }

    #[test]
    fn test_is_on_main_branch_fallback_no_project() {
        let session = make_session("1", "/unknown/path", Some("main"), None);
        assert!(SessionAdoptView::is_on_main_branch(&session, &[]));
    }

    #[test]
    fn test_is_on_main_branch_fallback_master() {
        let session = make_session("1", "/unknown/path", Some("master"), None);
        assert!(SessionAdoptView::is_on_main_branch(&session, &[]));
    }

    #[test]
    fn test_is_on_main_branch_no_branch() {
        let session = make_session("1", "/a", None, None);
        assert!(!SessionAdoptView::is_on_main_branch(&session, &[]));
    }
}
