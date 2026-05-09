//! Notification toast bar rendered at the top of the screen.

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::tui::state::{Notification, NotificationLevel};
use crate::tui::theme::Theme;

pub struct NotificationBar;

impl NotificationBar {
    pub fn render(frame: &mut Frame, area: Rect, notification: &Notification, theme: &Theme) {
        let (icon, color) = match notification.level {
            NotificationLevel::Info => ("ℹ ", theme.notification_info),
            NotificationLevel::Warning => ("⚠ ", theme.notification_warning),
            NotificationLevel::Error => ("✗ ", theme.notification_error),
        };

        let line = Line::from(vec![
            Span::styled(
                icon,
                ratatui::style::Style::default()
                    .fg(color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                &notification.message,
                ratatui::style::Style::default().fg(color),
            ),
        ]);

        frame.render_widget(
            Paragraph::new(line).style(ratatui::style::Style::default().bg(theme.header_bg)),
            area,
        );
    }
}
