//! Help overlay showing all keyboard shortcuts.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::keybindings::{self, KeyContext};
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct HelpView;

impl View for HelpView {
    fn render(&self, frame: &mut Frame, area: Rect, _state: &AppState, theme: &Theme) {
        let panel = centered_rect(60, 80, area);

        let bindings = keybindings::all_bindings();
        let mut lines: Vec<Line> = Vec::new();
        let mut current_context: Option<KeyContext> = None;

        for binding in &bindings {
            if current_context != Some(binding.context) {
                if current_context.is_some() {
                    lines.push(Line::from(""));
                }
                lines.push(Line::from(Span::styled(
                    format!("  ── {} ──", binding.context.label()),
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )));
                current_context = Some(binding.context);
            }

            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {:<18}", binding.keys),
                    ratatui::style::Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    binding.description,
                    ratatui::style::Style::default().fg(theme.fg),
                ),
            ]));
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Keyboard Shortcuts ")
            .title_bottom(Line::from(" [Esc] close ").right_aligned())
            .border_style(theme.border_style(true));

        frame.render_widget(Paragraph::new(lines).block(block), panel);
    }

    fn handle_key(
        &mut self,
        _key: crossterm::event::KeyEvent,
        _state: &mut AppState,
        _action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        // Help view doesn't handle any keys — global Esc pops it
        false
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
