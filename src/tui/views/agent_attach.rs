//! Agent attach view — tail agent output with option to open native terminal.
//!
//! Rather than embedding a full PTY, we show the last N lines of agent
//! output in a scrollable view, with a prominent [o] shortcut to open
//! the agent in a real Windows Terminal tab/pane.
//!
//! Layout:
//! ```text
//! ┌─ Agent: fix-auth (my-project) ─── running ────────────────────┐
//! │  [10:42:01] Analyzing codebase...                              │
//! │  [10:42:03] Found 14 files to modify                           │
//! │  [10:42:05] Editing src/auth/mod.rs                            │
//! │  [10:42:08] Running tests...                                   │
//! │  [10:42:12] All tests passed ✓                                 │
//! │  █                                                 ↓ following │
//! ├────────────────────────────────────────────────────────────────┤
//! │ [o]pen terminal  [f]ollow  [g/G] top/bottom  [Esc] back       │
//! └────────────────────────────────────────────────────────────────┘
//! ```

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::model::AgentStatus;
use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct AgentAttachView {
    scroll_offset: usize,
    follow: bool, // auto-scroll to bottom
}

impl View for AgentAttachView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(1)])
            .split(area);

        // Resolve attached task
        let (task_name, project_name, agent_status_label, lines) =
            if let Some(task_id) = state.attached_task {
                let task = state.tasks.iter().find(|t| t.id == task_id);
                let name = task.map(|t| t.name.as_str()).unwrap_or("?");
                let project = task.and_then(|t| {
                    state.projects.iter().find(|p| p.id == t.project_id)
                });
                let proj_name = project.map(|p| p.name.as_str()).unwrap_or("?");
                let agent = task
                    .map(|t| match &t.agent_status {
                        AgentStatus::Running => "running",
                        AgentStatus::Idle => "idle",
                        AgentStatus::NotStarted => "not started",
                        AgentStatus::Exited { .. } => "exited",
                    })
                    .unwrap_or("?");
                let output = state.agent_output.get(&task_id);
                (name, proj_name, agent, output)
            } else {
                ("?", "?", "?", None)
            };

        // Title with status
        let title = format!(" Agent: {task_name} ({project_name}) ─── {agent_status_label} ");
        let follow_indicator = if self.follow { "↓ following" } else { "" };

        let block = Block::default()
            .borders(Borders::ALL)
            .title(title)
            .title_bottom(Line::from(follow_indicator).right_aligned())
            .border_style(theme.border_style(true));

        let output_lines: Vec<Line> = lines
            .map(|l: &Vec<String>| l.iter().map(|s| Line::from(s.as_str())).collect::<Vec<_>>())
            .unwrap_or_else(|| vec![Line::from(Span::styled("  Waiting for output...", theme.dimmed()))]);

        let visible_height = chunks[0].height.saturating_sub(2) as usize;
        let scroll = if self.follow {
            output_lines.len().saturating_sub(visible_height)
        } else {
            self.scroll_offset
        };

        frame.render_widget(
            Paragraph::new(output_lines)
                .block(block)
                .wrap(Wrap { trim: false })
                .scroll((scroll as u16, 0)),
            chunks[0],
        );

        // Hint bar
        let hints = Line::from(vec![
            Span::styled(" [o]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("pen terminal  ", theme.dimmed()),
            Span::styled("[f]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("ollow  ", theme.dimmed()),
            Span::styled("[g/G]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" top/bottom  ", theme.dimmed()),
            Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" back", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(hints).style(theme.base()), chunks[1]);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('o')) => {
                if let Some(task_id) = state.attached_task {
                    let _ = action_tx.send(Action::OpenAgentTerminal(task_id));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('f')) => {
                self.follow = !self.follow;
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down) => {
                self.follow = false;
                self.scroll_offset += 1;
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('k') | KeyCode::Up) => {
                self.follow = false;
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
                true
            }
            (KeyModifiers::SHIFT, KeyCode::Char('G')) => {
                self.follow = true;
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('g')) => {
                self.follow = false;
                self.scroll_offset = 0;
                true
            }
            _ => false,
        }
    }
}
