use ratatui::layout::{Constraint, Direction, Layout, Rect};

/// Center a rectangle within `area` using percentage-based sizing.
pub fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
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

/// Truncate a string to `max_len` characters, appending '…' if truncated.
pub fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}…", &s[..max_len.saturating_sub(1)])
    }
}

/// Format a timestamp string into a human-friendly relative time (e.g. "5m ago").
pub fn format_relative_time(timestamp: &str) -> String {
    let parsed = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%dT%H:%M:%S%.fZ")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%d %H:%M:%S"));
    match parsed {
        Ok(dt) => {
            let updated = dt.and_utc();
            let ago = chrono::Utc::now() - updated;
            if ago.num_minutes() < 1 {
                "just now".to_string()
            } else if ago.num_minutes() < 60 {
                format!("{}m ago", ago.num_minutes())
            } else if ago.num_hours() < 24 {
                format!("{}h ago", ago.num_hours())
            } else {
                format!("{}d ago", ago.num_days())
            }
        }
        Err(_) => timestamp.to_string(),
    }
}
