use ratatui::style::{Color, Modifier, Style};

use herd_core::model::{AgentStatus, TaskStatus};

#[derive(Debug, Clone)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub fg_dim: Color,
    pub border: Color,
    pub border_focused: Color,
    pub accent: Color,
    pub accent_secondary: Color,
    pub status_active: Color,
    pub status_paused: Color,
    pub status_done: Color,
    pub status_failed: Color,
    pub status_running: Color,
    pub status_idle: Color,
    pub status_exited: Color,
    pub selection_bg: Color,
    pub selection_fg: Color,
    pub header_bg: Color,
    pub header_fg: Color,
    pub notification_info: Color,
    pub notification_error: Color,
    pub notification_warning: Color,
    pub search_match: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self::tokyo_night()
    }
}

impl Theme {
    pub fn tokyo_night() -> Self {
        Self {
            bg: Color::Rgb(26, 27, 38),
            fg: Color::Rgb(192, 202, 245),
            fg_dim: Color::Rgb(86, 95, 137),
            border: Color::Rgb(59, 66, 97),
            border_focused: Color::Rgb(122, 162, 247),
            accent: Color::Rgb(122, 162, 247),
            accent_secondary: Color::Rgb(187, 154, 247),
            status_active: Color::Rgb(158, 206, 106),
            status_paused: Color::Rgb(224, 175, 104),
            status_done: Color::Rgb(86, 95, 137),
            status_failed: Color::Rgb(247, 118, 142),
            status_running: Color::Rgb(158, 206, 106),
            status_idle: Color::Rgb(224, 175, 104),
            status_exited: Color::Rgb(86, 95, 137),
            selection_bg: Color::Rgb(41, 46, 66),
            selection_fg: Color::Rgb(192, 202, 245),
            header_bg: Color::Rgb(36, 40, 59),
            header_fg: Color::Rgb(122, 162, 247),
            notification_info: Color::Rgb(122, 162, 247),
            notification_error: Color::Rgb(247, 118, 142),
            notification_warning: Color::Rgb(224, 175, 104),
            search_match: Color::Rgb(255, 158, 100),
        }
    }

    pub fn high_contrast() -> Self {
        Self {
            bg: Color::Black,
            fg: Color::White,
            fg_dim: Color::DarkGray,
            border: Color::Gray,
            border_focused: Color::Cyan,
            accent: Color::Cyan,
            accent_secondary: Color::Magenta,
            status_active: Color::Green,
            status_paused: Color::Yellow,
            status_done: Color::DarkGray,
            status_failed: Color::Red,
            status_running: Color::Green,
            status_idle: Color::Yellow,
            status_exited: Color::DarkGray,
            selection_bg: Color::DarkGray,
            selection_fg: Color::White,
            header_bg: Color::DarkGray,
            header_fg: Color::Cyan,
            notification_info: Color::Cyan,
            notification_error: Color::Red,
            notification_warning: Color::Yellow,
            search_match: Color::LightYellow,
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.fg).bg(self.bg)
    }

    pub fn dimmed(&self) -> Style {
        Style::default().fg(self.fg_dim)
    }

    pub fn selected(&self) -> Style {
        Style::default()
            .fg(self.selection_fg)
            .bg(self.selection_bg)
            .add_modifier(Modifier::BOLD)
    }

    pub fn header(&self) -> Style {
        Style::default()
            .fg(self.header_fg)
            .bg(self.header_bg)
            .add_modifier(Modifier::BOLD)
    }

    pub fn border_style(&self, focused: bool) -> Style {
        Style::default().fg(if focused {
            self.border_focused
        } else {
            self.border
        })
    }

    pub fn task_status_style(&self, status: &TaskStatus) -> Style {
        let color = match status {
            TaskStatus::Active => self.status_active,
            TaskStatus::Paused => self.status_paused,
            TaskStatus::Done => self.status_done,
            TaskStatus::Failed => self.status_failed,
            TaskStatus::Pending | TaskStatus::Provisioning => self.status_idle,
            TaskStatus::Cancelled => self.status_done,
        };
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    }

    pub fn agent_status_style(&self, status: &AgentStatus) -> Style {
        let color = match status {
            AgentStatus::Running => self.status_running,
            AgentStatus::Idle => self.status_idle,
            AgentStatus::Exited { .. } => self.status_exited,
            AgentStatus::NotStarted => self.status_idle,
        };
        Style::default().fg(color)
    }
}
