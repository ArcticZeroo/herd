use ratatui::text::Span;

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct Spinner;

impl Spinner {
    pub fn frame(tick: u64) -> &'static str {
        FRAMES[(tick as usize) % FRAMES.len()]
    }

    pub fn span<'a>(tick: u64, style: ratatui::style::Style) -> Span<'a> {
        Span::styled(Self::frame(tick), style)
    }
}
