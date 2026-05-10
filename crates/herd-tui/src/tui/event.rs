use crossterm::event::{Event as CtEvent, EventStream, KeyEvent};
use futures::StreamExt;
use tokio::time::{Duration, interval};

use crate::client::DaemonEvent;

#[derive(Debug)]
pub enum AppEvent {
    Key(KeyEvent),
    Resize(u16, u16),
    Tick,
    Daemon(DaemonEvent),
}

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

    pub async fn next(&mut self) -> Option<AppEvent> {
        Some(self.next_event().await)
    }

    pub async fn next_event(&mut self) -> AppEvent {
        loop {
            tokio::select! {
                maybe_ct = self.crossterm_events.next() => {
                    match maybe_ct {
                        Some(Ok(CtEvent::Key(key))) if key.kind == crossterm::event::KeyEventKind::Press => return AppEvent::Key(key),
                        Some(Ok(CtEvent::Resize(w, h))) => return AppEvent::Resize(w, h),
                        Some(Ok(_)) => continue,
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
