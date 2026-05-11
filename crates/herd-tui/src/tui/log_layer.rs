//! A tracing layer that writes formatted log lines to a shared in-memory buffer.
//! The TUI drains this buffer each tick and appends lines to LogState.

use std::sync::{Arc, Mutex};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::Layer;

/// Shared buffer that the tracing layer writes to and the TUI drains from.
#[derive(Clone, Default)]
pub struct LogBuffer {
    inner: Arc<Mutex<Vec<String>>>,
}

impl LogBuffer {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Drain all buffered lines (non-blocking).
    pub fn drain(&self) -> Vec<String> {
        let mut buf = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *buf)
    }

    fn push(&self, line: String) {
        let mut buf = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        buf.push(line);
    }
}

/// Tracing layer that formats events and pushes them into a LogBuffer.
pub struct InMemoryLogLayer {
    buffer: LogBuffer,
}

impl InMemoryLogLayer {
    pub fn new(buffer: LogBuffer) -> Self {
        Self { buffer }
    }
}

impl<S: Subscriber> Layer<S> for InMemoryLogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let level = meta.level();
        let target = meta.target();

        // Collect the message field
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);

        let now = chrono::Local::now().format("%H:%M:%S");
        let level_str = match *level {
            Level::ERROR => "ERROR",
            Level::WARN => "WARN ",
            Level::INFO => "INFO ",
            Level::DEBUG => "DEBUG",
            Level::TRACE => "TRACE",
        };

        let line = format!("[{now}] {level_str} {target}: {}", visitor.message);
        self.buffer.push(line);
    }
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else if self.message.is_empty() {
            self.message = format!("{} = {value:?}", field.name());
        } else {
            self.message.push_str(&format!(" {} = {value:?}", field.name()));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        } else if self.message.is_empty() {
            self.message = format!("{} = {value}", field.name());
        } else {
            self.message.push_str(&format!(" {} = {value}", field.name()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    #[test]
    fn test_in_memory_layer_captures_events() {
        let buf = LogBuffer::new();
        let layer = InMemoryLogLayer::new(buf.clone());

        // Use a thread-local subscriber so we don't conflict with other tests
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("herd_tui=debug"))
            .with(layer);

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("hello from test");
            tracing::debug!(key = "Enter", "key event");
        });

        let lines = buf.drain();
        assert!(
            lines.len() == 2,
            "expected 2 lines, got {}: {:?}",
            lines.len(),
            lines
        );
        assert!(lines[0].contains("hello from test"), "line 0: {}", lines[0]);
        assert!(lines[1].contains("key event"), "line 1: {}", lines[1]);
    }
}
