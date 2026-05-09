use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct LogViewerView;

impl View for LogViewerView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let log_state = &state.log_viewer;
        let total = log_state.lines.len();
        let visible_height = area.height.saturating_sub(2) as usize; // borders top+bottom

        let start = log_state.scroll_offset;
        let end = total.min(start + visible_height);

        let lines: Vec<Line> = log_state.lines[start..end]
            .iter()
            .map(|l| Line::from(Span::raw(l.as_str())))
            .collect();

        let title = format!(" Logs ({total} lines) ");
        let block = Block::default()
            .borders(Borders::ALL)
            .title(Span::styled(
                title,
                ratatui::style::Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .title_bottom(Line::from(" [Esc] close  [j/k] scroll  [G] bottom ").right_aligned())
            .border_style(theme.border_style(true));

        frame.render_widget(Paragraph::new(lines).block(block), area);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        _action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        let log_state = &mut state.log_viewer;
        let total = log_state.lines.len();

        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down) => {
                if total > 0 {
                    log_state.scroll_offset = (log_state.scroll_offset + 1).min(total.saturating_sub(1));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('k') | KeyCode::Up) => {
                log_state.scroll_offset = log_state.scroll_offset.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::PageDown) => {
                if total > 0 {
                    log_state.scroll_offset = (log_state.scroll_offset + 20).min(total.saturating_sub(1));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::PageUp) => {
                log_state.scroll_offset = log_state.scroll_offset.saturating_sub(20);
                true
            }
            (KeyModifiers::SHIFT, KeyCode::Char('G')) => {
                if total > 0 {
                    log_state.scroll_offset = total.saturating_sub(1);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('g')) => {
                log_state.scroll_offset = 0;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    use crate::client::{DaemonClient, DaemonConfig};
    use crate::tui::state::LogState;
    use crate::tui::state::AppState;
    use crate::tui::theme::Theme;
    use crate::tui::views::View;

    use super::LogViewerView;

    fn make_test_state() -> (AppState, tokio::sync::mpsc::UnboundedSender<crate::tui::actions::Action>) {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let client = DaemonClient::stub(DaemonConfig::default());
        let state = AppState::new(client, tx.clone());
        (state, tx)
    }

    #[test]
    fn test_log_state_push() {
        let mut log = LogState::new();
        assert_eq!(log.lines.len(), 0);

        for i in 0..1500 {
            log.push_line(format!("line {i}"));
        }
        assert_eq!(log.lines.len(), log.max_lines);
        assert_eq!(log.lines[0], "line 500");
        assert_eq!(log.lines[log.max_lines - 1], "line 1499");
    }

    #[test]
    fn test_log_state_scroll() {
        let mut log = LogState::new();
        assert_eq!(log.scroll_offset, 0);

        log.scroll_offset = log.scroll_offset.saturating_sub(1);
        assert_eq!(log.scroll_offset, 0);

        for i in 0..50 {
            log.push_line(format!("line {i}"));
        }

        log.scroll_offset = (log.scroll_offset + 10).min(log.lines.len().saturating_sub(1));
        assert_eq!(log.scroll_offset, 10);

        log.scroll_offset = log.scroll_offset.saturating_sub(5);
        assert_eq!(log.scroll_offset, 5);

        log.scroll_offset = (log.scroll_offset + 1000).min(log.lines.len().saturating_sub(1));
        assert_eq!(log.scroll_offset, 49);
    }

    #[test]
    fn test_log_viewer_render() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::default();

        let (mut state, _tx) = make_test_state();

        for i in 0..30 {
            state.log_viewer.push_line(format!("log line {i}"));
        }

        let view = LogViewerView;

        terminal
            .draw(|frame| {
                view.render(frame, frame.area(), &state, &theme);
            })
            .unwrap();
    }

    #[test]
    fn test_log_viewer_keybindings() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let (mut state, tx) = make_test_state();

        for i in 0..100 {
            state.log_viewer.push_line(format!("line {i}"));
        }

        let mut view = LogViewerView;

        // j scrolls down
        let key_j = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        view.handle_key(key_j, &mut state, &tx);
        assert_eq!(state.log_viewer.scroll_offset, 1);

        // k scrolls up
        let key_k = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE);
        view.handle_key(key_k, &mut state, &tx);
        assert_eq!(state.log_viewer.scroll_offset, 0);

        // G jumps to bottom
        let key_g = KeyEvent::new(KeyCode::Char('G'), KeyModifiers::SHIFT);
        view.handle_key(key_g, &mut state, &tx);
        assert_eq!(state.log_viewer.scroll_offset, 99);

        // g jumps to top
        let key_g_lower = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        view.handle_key(key_g_lower, &mut state, &tx);
        assert_eq!(state.log_viewer.scroll_offset, 0);
    }
}
