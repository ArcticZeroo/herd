use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use herd_core::copilot_sessions::CopilotSession;

use crate::tui::actions::Action;
use crate::tui::state::app_state::SearchFilter;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::dashboard::format_session_relative_time;
use super::View;

/// An item in the unified search result list.
#[derive(Debug, Clone)]
enum SearchItem {
    Task(usize),    // index into state.search_results
    Session(usize), // index into the filtered sessions vec
}

#[derive(Debug, Default)]
pub struct TaskSearchView;

/// Client-side fuzzy filter for discovered sessions.
fn filter_sessions<'a>(sessions: &'a [CopilotSession], query: &str) -> Vec<&'a CopilotSession> {
    if query.is_empty() {
        return sessions.iter().collect();
    }
    let q = query.to_lowercase();
    sessions
        .iter()
        .filter(|s| {
            s.branch
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .contains(&q)
                || s.summary
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
                || s.cwd.to_lowercase().contains(&q)
        })
        .collect()
}

/// Build unified item list based on filter and current state.
fn build_items(state: &AppState, filtered_sessions: &[&CopilotSession]) -> Vec<SearchItem> {
    let filter = state.task_search.filter;
    let mut items = Vec::new();
    match filter {
        SearchFilter::All => {
            for i in 0..state.search_results.len() {
                items.push(SearchItem::Task(i));
            }
            for i in 0..filtered_sessions.len() {
                items.push(SearchItem::Session(i));
            }
        }
        SearchFilter::Mine => {
            for i in 0..state.search_results.len() {
                items.push(SearchItem::Task(i));
            }
        }
        SearchFilter::Discovered => {
            for i in 0..filtered_sessions.len() {
                items.push(SearchItem::Session(i));
            }
        }
    }
    items
}

impl View for TaskSearchView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let panel = centered_rect(70, 60, area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Length(1),
                Constraint::Min(3),
            ])
            .split(panel);

        // Search input
        let input_block = Block::default()
            .borders(Borders::ALL)
            .title(" Search ")
            .border_style(theme.border_style(true));

        let input_text = format!("  🔍 {}", state.task_search.query);
        frame.render_widget(
            Paragraph::new(input_text).block(input_block),
            chunks[0],
        );

        // Filter tab bar
        let filter = state.task_search.filter;
        let tab_line = Line::from(vec![
            Span::raw("  "),
            render_tab("All", filter == SearchFilter::All, theme),
            Span::raw("  "),
            render_tab("Mine", filter == SearchFilter::Mine, theme),
            Span::raw("  "),
            render_tab("Discovered", filter == SearchFilter::Discovered, theme),
            Span::raw("        "),
            Span::styled("Tab to switch", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(tab_line), chunks[1]);

        // Build filtered sessions and unified item list
        let filtered_sessions = filter_sessions(&state.unmanaged_sessions, &state.task_search.query);
        let search_items = build_items(state, &filtered_sessions);
        let total_count = match filter {
            SearchFilter::All => state.tasks.len() + state.unmanaged_sessions.len(),
            SearchFilter::Mine => state.tasks.len(),
            SearchFilter::Discovered => state.unmanaged_sessions.len(),
        };

        let mut list_items: Vec<ListItem> = Vec::new();
        let mut prev_was_task = true; // track section transitions

        for (i, item) in search_items.iter().enumerate() {
            let selected = i == state.task_search.selected_index;

            // Section headers in All mode
            if filter == SearchFilter::All {
                if i == 0 && matches!(item, SearchItem::Task(_)) && !state.search_results.is_empty() {
                    list_items.push(ListItem::new(Line::from(Span::styled(
                        "  ── Mine ──",
                        theme.dimmed().add_modifier(Modifier::BOLD),
                    ))));
                }
                if matches!(item, SearchItem::Session(_)) && prev_was_task {
                    list_items.push(ListItem::new(Line::from(Span::styled(
                        "  ── Discovered ──",
                        theme.dimmed().add_modifier(Modifier::BOLD),
                    ))));
                }
            }

            let style = if selected {
                theme.selected()
            } else {
                theme.base()
            };
            let icon = if selected { "▸" } else { " " };

            match item {
                SearchItem::Task(idx) => {
                    prev_was_task = true;
                    if let Some(task) = state.search_results.get(*idx) {
                        let project_name = state
                            .projects
                            .iter()
                            .find(|p| p.id == task.project_id)
                            .map(|p| p.name.as_str())
                            .unwrap_or("?");

                        list_items.push(ListItem::new(Line::from(vec![
                            Span::styled(format!("  {icon} "), style),
                            Span::styled(
                                format!("{:<18}", task.name),
                                style.fg(theme.fg).add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(format!("{:<14}", project_name), style.fg(theme.fg_dim)),
                            Span::styled(
                                format!("{:<10}", format!("{:?}", task.status).to_lowercase()),
                                theme.task_status_style(&task.status),
                            ),
                            Span::styled(task.time_since_activity(), style.fg(theme.fg_dim)),
                        ])));
                    }
                }
                SearchItem::Session(idx) => {
                    prev_was_task = false;
                    if let Some(session) = filtered_sessions.get(*idx) {
                        let branch_str = session
                            .branch
                            .as_deref()
                            .unwrap_or("no branch");
                        let summary_str: String = session
                            .summary
                            .as_deref()
                            .unwrap_or("no summary")
                            .chars()
                            .take(35)
                            .collect();
                        let relative_time = format_session_relative_time(&session.updated_at);

                        list_items.push(ListItem::new(Line::from(vec![
                            Span::styled(format!("  {icon} "), style),
                            Span::styled("📋 ", style),
                            Span::styled(
                                format!("{:<18}", truncate_str(branch_str, 17)),
                                style.fg(theme.fg).add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!("{:<36}", summary_str),
                                style.fg(theme.fg_dim),
                            ),
                            Span::styled(relative_time, style.fg(theme.fg_dim)),
                        ])));
                    }
                }
            }
        }

        let result_block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} / {} ", search_items.len(), total_count))
            .border_style(theme.border_style(false));

        if search_items.is_empty() && state.task_search.query.is_empty() && total_count == 0 {
            let empty_msg = vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  No items yet.",
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Press Esc and then 'n' to create your first task.",
                    theme.dimmed(),
                )),
            ];
            frame.render_widget(
                Paragraph::new(empty_msg).block(result_block),
                chunks[2],
            );
        } else if search_items.is_empty() && !state.task_search.query.is_empty() {
            let no_match = vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  No matching items found.",
                    theme.dimmed(),
                )),
            ];
            frame.render_widget(
                Paragraph::new(no_match).block(result_block),
                chunks[2],
            );
        } else {
            frame.render_widget(List::new(list_items).block(result_block), chunks[2]);
        }
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Tab) => {
                state.task_search.filter = state.task_search.filter.next();
                state.task_search.selected_index = 0;
                true
            }
            (KeyModifiers::NONE, KeyCode::Up) => {
                state.task_search.selected_index =
                    state.task_search.selected_index.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Down) => {
                let filtered_sessions =
                    filter_sessions(&state.unmanaged_sessions, &state.task_search.query);
                let items = build_items(state, &filtered_sessions);
                let max = items.len().saturating_sub(1);
                state.task_search.selected_index =
                    (state.task_search.selected_index + 1).min(max);
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                let filtered_sessions =
                    filter_sessions(&state.unmanaged_sessions, &state.task_search.query);
                let items = build_items(state, &filtered_sessions);
                if let Some(item) = items.get(state.task_search.selected_index) {
                    match item {
                        SearchItem::Task(idx) => {
                            if let Some(task) = state.search_results.get(*idx) {
                                let _ = action_tx.send(Action::AttachToTask(task.id));
                            }
                        }
                        SearchItem::Session(idx) => {
                            if let Some(session) = filtered_sessions.get(*idx) {
                                let _ = action_tx.send(Action::AdoptSession {
                                    session_id: session.id.clone(),
                                    cwd: session.cwd.clone(),
                                    summary: session.summary.clone(),
                                    branch: session.branch.clone(),
                                });
                            }
                        }
                    }
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                state.task_search.query.pop();
                state.task_search.selected_index = 0;
                let _ = action_tx.send(Action::SearchTasks(state.task_search.query.clone()));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char(c)) => {
                state.task_search.query.push(c);
                state.task_search.selected_index = 0;
                let _ = action_tx.send(Action::SearchTasks(state.task_search.query.clone()));
                true
            }
            _ => false,
        }
    }

    fn captures_input(&self) -> bool {
        true
    }

    fn on_enter(&mut self, state: &mut AppState, action_tx: &mpsc::UnboundedSender<Action>) {
        state.task_search.query.clear();
        state.task_search.selected_index = 0;
        state.task_search.filter = SearchFilter::default();
        let _ = action_tx.send(Action::SearchTasks(String::new()));
    }
}

fn render_tab<'a>(label: &'a str, active: bool, theme: &Theme) -> Span<'a> {
    if active {
        Span::styled(
            format!("[{label}]"),
            ratatui::style::Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(format!("[{label}]"), theme.dimmed())
    }
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}…", &s[..max_len.saturating_sub(1)])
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
