//! Project browser view.
//!
//! Layout:
//! ```text
//! ┌─ Projects ─────────────────────────────────────────────────────┐
//! │  ▾ my-project          /home/user/code/my-project              │
//! │    ├─ main (worktree)  ● fix-auth task attached                │
//! │    └─ dev  (worktree)  ○ no task                               │
//! │  ▸ other-proj          /home/user/code/other                   │
//! │                                                                │
//! ├────────────────────────────────────────────────────────────────┤
//! │ [n]ew project  [t] new task  [Enter] expand  [Esc] back       │
//! └────────────────────────────────────────────────────────────────┘
//! ```

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct ProjectBrowserView;

impl View for ProjectBrowserView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(5),
                Constraint::Length(1),
            ])
            .split(area);

        // Tab bar (same style, different highlight)
        let tab_line = Line::from(vec![
            Span::styled("  [1] Dashboard ", theme.dimmed()),
            Span::styled(" [2] Projects ", theme.header().add_modifier(Modifier::UNDERLINED)),
            Span::styled("  [/] Search ", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(tab_line).style(theme.header()), chunks[0]);

        // Project list
        let mut items: Vec<ListItem> = Vec::new();
        for (i, project) in state.projects.iter().enumerate() {
            let expanded = state.project_browser.expanded.get(&i).copied().unwrap_or(false);
            let icon = if expanded { "▾" } else { "▸" };

            items.push(ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  {icon} {} ", project.name),
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    project.remote_url.as_deref().unwrap_or("(local)"),
                    theme.dimmed(),
                ),
            ])));

            if expanded {
                // Show tasks associated with this project
                let project_tasks: Vec<_> = state
                    .tasks
                    .iter()
                    .filter(|t| t.project_id == project.id)
                    .collect();

                if project_tasks.is_empty() {
                    items.push(ListItem::new(Line::from(vec![
                        Span::raw("    "),
                        Span::styled("No tasks", theme.dimmed()),
                    ])));
                } else {
                    for task in &project_tasks {
                        let status_icon = match task.status {
                            crate::model::TaskStatus::Active => "●",
                            crate::model::TaskStatus::Paused => "○",
                            crate::model::TaskStatus::Done => "✓",
                            crate::model::TaskStatus::Failed => "✗",
                            _ => "◌",
                        };
                        items.push(ListItem::new(Line::from(vec![
                            Span::raw("    ├─ "),
                            Span::styled(
                                format!("{:<12}", task.branch),
                                ratatui::style::Style::default().fg(theme.fg),
                            ),
                            Span::styled(
                                format!("{status_icon} {}", task.name),
                                ratatui::style::Style::default().fg(theme.fg_dim),
                            ),
                        ])));
                    }
                }
            }
        }

        if items.is_empty() {
            items.push(ListItem::new(Span::styled(
                "  No projects registered. Press [n] to add one.",
                theme.dimmed(),
            )));
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Projects ")
            .border_style(theme.border_style(true));

        let list = List::new(items)
            .block(block)
            .highlight_style(theme.selected());

        frame.render_widget(list, chunks[1]);

        // Hint bar
        let hints = Line::from(vec![
            Span::styled(" [n]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("ew project  ", theme.dimmed()),
            Span::styled("[t]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" new task  ", theme.dimmed()),
            Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" expand  ", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(hints).style(theme.base()), chunks[2]);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down) => {
                if !state.projects.is_empty() {
                    state.project_browser.selected_project =
                        (state.project_browser.selected_project + 1)
                            .min(state.projects.len() - 1);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('k') | KeyCode::Up) => {
                state.project_browser.selected_project =
                    state.project_browser.selected_project.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                let idx = state.project_browser.selected_project;
                let expanded = state.project_browser.expanded.entry(idx).or_insert(false);
                *expanded = !*expanded;
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('n')) => {
                // TODO: open project registration dialog
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('t')) => {
                let _ = action_tx.send(Action::PushView(super::ViewId::TaskWizard));
                true
            }
            _ => false,
        }
    }

    fn on_enter(
        &mut self,
        _state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) {
        let _ = action_tx.send(Action::LoadProjects);
    }
}
