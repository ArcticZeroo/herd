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

        let tab_line = Line::from(vec![
            Span::styled("  [1] Dashboard ", theme.dimmed()),
            Span::styled(" [2] Projects ", theme.header().add_modifier(Modifier::UNDERLINED)),
            Span::styled("  [/] Search ", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(tab_line).style(theme.header()), chunks[0]);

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
                            herd_core::model::TaskStatus::Active => "●",
                            herd_core::model::TaskStatus::Paused => "○",
                            herd_core::model::TaskStatus::Done => "✓",
                            herd_core::model::TaskStatus::Failed => "✗",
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

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Projects ")
            .border_style(theme.border_style(true));

        if items.is_empty() {
            let empty_lines = vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  No projects registered.",
                    ratatui::style::Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  To add projects, edit your config file:",
                    theme.dimmed(),
                )),
                Line::from(Span::styled(
                    "    ~/.config/herd/config.toml",
                    ratatui::style::Style::default().fg(theme.fg),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Run 'herd init' to create a starter config, then add:",
                    theme.dimmed(),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "    [[projects]]",
                    ratatui::style::Style::default().fg(theme.accent),
                )),
                Line::from(Span::styled(
                    "    name = \"my-project\"",
                    ratatui::style::Style::default().fg(theme.accent),
                )),
                Line::from(Span::styled(
                    "    checkouts = [\"C:\\\\path\\\\to\\\\repo\"]",
                    ratatui::style::Style::default().fg(theme.accent),
                )),
            ];
            frame.render_widget(
                Paragraph::new(empty_lines).block(block),
                chunks[1],
            );
        } else {
            let list = List::new(items)
                .block(block)
                .highlight_style(theme.selected());
            frame.render_widget(list, chunks[1]);
        }

        if let Some(ref notif) = state.notification {
            crate::tui::widgets::NotificationBar::render(frame, chunks[2], notif, theme);
        } else {
            let hints = Line::from(vec![
                Span::styled(" [t]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" new task  ", theme.dimmed()),
                Span::styled("[n]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" new project  ", theme.dimmed()),
                Span::styled("[a]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" add checkout  ", theme.dimmed()),
                Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" expand  ", theme.dimmed()),
                Span::styled("[?]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" help  ", theme.dimmed()),
                Span::styled("[Ctrl+C]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" quit", theme.dimmed()),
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
            (KeyModifiers::NONE, KeyCode::Char('t')) => {
                let _ = action_tx.send(Action::PushView(super::ViewId::TaskWizard));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('n')) => {
                let _ = action_tx.send(Action::ShowNotification(
                    "Use 'herd register [name] [path]' to add a project".to_string(),
                ));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('a')) => {
                if state.projects.is_empty() {
                    let _ = action_tx.send(Action::ShowNotification(
                        "No projects to add checkout to. Register a project first.".to_string(),
                    ));
                } else {
                    let _ = action_tx.send(Action::ShowNotification(
                        "Use 'herd register [path]' in the project directory to add a checkout".to_string(),
                    ));
                }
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
