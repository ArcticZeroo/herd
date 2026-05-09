//! Animated spinner for loading states.

use ratatui::text::Span;

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct Spinner;

impl Spinner {
    /// Get the current spinner frame based on elapsed time.
    pub fn frame(tick: u64) -> &'static str {
        FRAMES[(tick as usize) % FRAMES.len()]
    }

    pub fn span<'a>(tick: u64, style: ratatui::style::Style) -> Span<'a> {
        Span::styled(Self::frame(tick), style)
    }
}
