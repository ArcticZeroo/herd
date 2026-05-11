//! A tracing layer that broadcasts log events to gRPC subscribers.

use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::Layer;

/// A cloneable handle that gRPC handlers use to subscribe to log events.
#[derive(Clone)]
pub struct LogBroadcast {
    sender: Arc<broadcast::Sender<LogLine>>,
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub timestamp: String,
    pub level: String,
    pub target: String,
    pub message: String,
}

impl LogBroadcast {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self {
            sender: Arc::new(sender),
        }
    }

    /// Subscribe to the log stream. Returns a broadcast receiver.
    pub fn subscribe(&self) -> broadcast::Receiver<LogLine> {
        self.sender.subscribe()
    }
}

/// Tracing layer that pushes formatted events into the broadcast channel.
pub struct BroadcastLogLayer {
    sender: Arc<broadcast::Sender<LogLine>>,
}

impl BroadcastLogLayer {
    pub fn new(broadcast: &LogBroadcast) -> Self {
        Self {
            sender: broadcast.sender.clone(),
        }
    }
}

impl<S: Subscriber> Layer<S> for BroadcastLogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let level = meta.level();
        let target = meta.target().to_string();

        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);

        let now = chrono::Local::now().format("%H:%M:%S%.3f").to_string();
        let level_str = match *level {
            Level::ERROR => "ERROR",
            Level::WARN => "WARN",
            Level::INFO => "INFO",
            Level::DEBUG => "DEBUG",
            Level::TRACE => "TRACE",
        };

        let line = LogLine {
            timestamp: now,
            level: level_str.to_string(),
            target,
            message: visitor.message,
        };

        // Ignore send errors (no subscribers connected)
        let _ = self.sender.send(line);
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
