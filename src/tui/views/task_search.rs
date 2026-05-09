//! Fuzzy task search (fzf-style overlay).
//!
//! Layout:
//! ```text
//! ┌─ Search Tasks ─────────────────────────────────────────────────┐
//! │  🔍 fix-au▎                                                    │
//! ├────────────────────────────────────────────────────────────────┤
//! │  ▸ fix-auth          my-project    active   running   2m ago  │
//! │    fix-auth-tests    my-project    done     exited    3d ago  │
//! │                                                                │
//! └──────────────────────────────────────── 2 / 14 ───────────────┘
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
pub struct TaskSearchView;

impl View for TaskSearchView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        // Center the search panel
        let panel = centered_rect(70, 60, area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(3)])
            .split(panel);

        // Search input
        let input_block = Block::default()
            .borders(Borders::ALL)
            .title(" Search Tasks ")
            .border_style(theme.border_style(true));

        let input_text = format!("  🔍 {}", state.task_search.query);
        frame.render_widget(
            Paragraph::new(input_text).block(input_block),
            chunks[0],
        );

        // Results list
        let results = &state.search_results;
        let total_tasks = state.tasks.len();
        let mut items: Vec<ListItem> = Vec::new();

        for (i, task) in results.iter().enumerate() {
            let selected = i == state.task_search.selected_index;
            let icon = if selected { "▸" } else { " " };

            let project_name = state
                .projects
                .iter()
                .find(|p| p.id == task.project_id)
                .map(|p| p.name.as_str())
                .unwrap_or("?");

            let style = if selected {
                theme.selected()
            } else {
                theme.base()
            };

            items.push(ListItem::new(Line::from(vec![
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

        let result_block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} / {} ", results.len(), total_tasks))
            .border_style(theme.border_style(false));

        frame.render_widget(List::new(items).block(result_block), chunks[1]);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Up) => {
                state.task_search.selected_index =
                    state.task_search.selected_index.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Down) => {
                let max = state.search_results.len().saturating_sub(1);
                state.task_search.selected_index =
                    (state.task_search.selected_index + 1).min(max);
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                if let Some(task) = state.search_results.get(state.task_search.selected_index) {
                    let _ = action_tx.send(Action::AttachToTask(task.id));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                state.task_search.query.pop();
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
        true // Text input active — suppress global char shortcuts
    }

    fn on_enter(
        &mut self,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) {
        state.task_search.query.clear();
        state.task_search.selected_index = 0;
        let _ = action_tx.send(Action::SearchTasks(String::new()));
    }
}

/// Create a centered rectangle within `area`.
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
