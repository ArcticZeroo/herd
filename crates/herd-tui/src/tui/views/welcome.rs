use crossterm::event::KeyEvent;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct WelcomeView;

impl View for WelcomeView {
    fn render(&self, frame: &mut Frame, area: Rect, _state: &AppState, theme: &Theme) {
        // Center the content vertically and horizontally
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage(20),
                Constraint::Min(15),
                Constraint::Length(1),
            ])
            .split(area);

        let inner = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(15),
                Constraint::Min(40),
                Constraint::Percentage(15),
            ])
            .split(outer[1]);

        let content_area = inner[1];

        let lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                "Welcome to Herd 🐑",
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
            Line::from(""),
            Line::from(Span::styled(
                "  Getting Started",
                ratatui::style::Style::default()
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled("  1. ", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled("Register a project from a checkout:", theme.dimmed()),
            ]),
            Line::from(Span::styled(
                "     $ herd register [name] [path]",
                ratatui::style::Style::default().fg(theme.fg),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled("  2. ", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled("Or initialize a config file:", theme.dimmed()),
            ]),
            Line::from(Span::styled(
                "     $ herd init",
                ratatui::style::Style::default().fg(theme.fg),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled("  3. ", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled("Or edit config directly:", theme.dimmed()),
            ]),
            Line::from(Span::styled(
                "     ~/.config/herd/config.toml",
                ratatui::style::Style::default().fg(theme.fg),
            )),
            Line::from(""),
            Line::from(""),
            Line::from(Span::styled(
                "  After registering a project, restart herd to begin.",
                theme.dimmed(),
            )),
        ];

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border_style(true))
            .title(" Herd ");

        frame.render_widget(
            Paragraph::new(lines).block(block).wrap(Wrap { trim: false }),
            content_area,
        );

        // Hint bar at bottom
        let hints = Line::from(vec![
            Span::styled(" [q]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" quit  ", theme.dimmed()),
            Span::styled("[Ctrl+C]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" quit", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(hints).style(theme.base()), outer[2]);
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
