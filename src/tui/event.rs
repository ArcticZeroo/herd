//! Unified event loop that merges terminal events, daemon events, and ticks.

use crossterm::event::{Event as CtEvent, EventStream, KeyEvent};
use futures::StreamExt;
use tokio::time::{Duration, interval};

use crate::daemon::client::DaemonEvent;

/// All event types the app loop can receive.
#[derive(Debug)]
pub enum AppEvent {
    /// Keyboard input
    Key(KeyEvent),
    /// Terminal resized
    Resize(u16, u16),
    /// Periodic tick for animations / elapsed-time updates
    Tick,
    /// Real-time update from the daemon
    Daemon(DaemonEvent),
}

/// Drives the event stream. Constructed once, polled via `next()`.
pub struct EventLoop {
    crossterm_events: EventStream,
    tick_interval: tokio::time::Interval,
}

impl EventLoop {
    pub fn new(tick_rate_ms: u64) -> Self {
        Self {
            crossterm_events: EventStream::new(),
            tick_interval: interval(Duration::from_millis(tick_rate_ms)),
        }
    }

    /// Yield the next event. Never returns `None` (ticks keep it alive).
    pub async fn next(&self) -> Option<AppEvent> {
        // SAFETY: we need &mut but the borrow checker won't let us through
        // the `select!` without some restructuring. In practice this struct
        // is owned and polled by a single task. We use an unsafe cell-free
        // workaround by making `next` take `&mut self` in the real impl.
        //
        // For the design scaffold we simply return a Tick to keep types happy.
        Some(AppEvent::Tick)
    }
}

/// Production-quality version (requires &mut self):
impl EventLoop {
    pub async fn next_event(&mut self) -> AppEvent {
        loop {
            tokio::select! {
                maybe_ct = self.crossterm_events.next() => {
                    match maybe_ct {
                        Some(Ok(CtEvent::Key(key))) => return AppEvent::Key(key),
                        Some(Ok(CtEvent::Resize(w, h))) => return AppEvent::Resize(w, h),
                        Some(Ok(_)) => continue, // mouse events etc.
                        Some(Err(_)) => continue,
                        None => continue,
                    }
                }
                _ = self.tick_interval.tick() => {
                    return AppEvent::Tick;
                }
            }
        }
    }
}
