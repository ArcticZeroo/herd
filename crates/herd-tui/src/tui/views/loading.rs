use crossterm::event::KeyEvent;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct LoadingView;

impl View for LoadingView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage(40),
                Constraint::Length(5),
                Constraint::Min(0),
            ])
            .split(area);

        let status_msg = if state.connected {
            Span::styled("Loading...", theme.dimmed())
        } else if state.loading {
            Span::styled("Connecting to daemon...", theme.dimmed())
        } else {
            Span::styled(
                "⚠ Cannot reach daemon. Retrying...",
                ratatui::style::Style::default().fg(theme.status_failed),
            )
        };

        let lines = vec![
            Line::from(Span::styled(
                "Herd 🐑",
                ratatui::style::Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .alignment(Alignment::Center),
            Line::from(""),
            Line::from(status_msg).alignment(Alignment::Center),
        ];

        frame.render_widget(Paragraph::new(lines), chunks[1]);
    }

    fn handle_key(
        &mut self,
        _key: KeyEvent,
        _state: &mut AppState,
        _action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        false
    }
}
