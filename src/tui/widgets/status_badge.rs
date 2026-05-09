//! Colored status badge widget.

use ratatui::text::Span;

use crate::model::{AgentStatus, TaskStatus};
use crate::tui::theme::Theme;

pub struct StatusBadge;

impl StatusBadge {
    pub fn task_status<'a>(status: &TaskStatus, theme: &Theme) -> Span<'a> {
        let (label, style) = match status {
            TaskStatus::Active => ("● active", theme.task_status_style(status)),
            TaskStatus::Paused => ("○ paused", theme.task_status_style(status)),
            TaskStatus::Done => ("✓ done", theme.task_status_style(status)),
            TaskStatus::Failed => ("✗ failed", theme.task_status_style(status)),
            TaskStatus::Pending => ("◌ pending", theme.task_status_style(status)),
            TaskStatus::Provisioning => ("⟳ provisioning", theme.task_status_style(status)),
            TaskStatus::Cancelled => ("✗ cancelled", theme.task_status_style(status)),
        };
        Span::styled(label.to_string(), style)
    }

    pub fn agent_status<'a>(status: &AgentStatus, theme: &Theme) -> Span<'a> {
        let (label, style) = match status {
            AgentStatus::Running => ("▶ running", theme.agent_status_style(status)),
            AgentStatus::Idle => ("⏸ idle", theme.agent_status_style(status)),
            AgentStatus::NotStarted => ("◌ not started", theme.agent_status_style(status)),
            AgentStatus::Exited { code } => {
                let l = format!("⏹ exited({})", code.map_or("?".into(), |c: i32| c.to_string()));
                return Span::styled(l, theme.agent_status_style(status));
            }
        };
        Span::styled(label.to_string(), style)
    }
}
