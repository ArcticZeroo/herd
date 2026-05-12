use bytes::Bytes;
use parking_lot::Mutex;
use std::sync::Arc;
use tokio::sync::broadcast;

use super::buffer::ScrollbackBuffer;

/// A single PTY session with scrollback and live output fan-out.
///
/// In the real implementation this would own a `PtyMaster` and a background
/// read-loop task that feeds data into the scrollback and broadcast channel.
pub struct PtySession {
    pub id: String,
    scrollback: Arc<Mutex<ScrollbackBuffer>>,
    output_tx: broadcast::Sender<Bytes>,
}

impl PtySession {
    pub fn new(id: String, scrollback_size: usize) -> Self {
        let (output_tx, _) = broadcast::channel(256);
        Self {
            id,
            scrollback: Arc::new(Mutex::new(ScrollbackBuffer::new(scrollback_size))),
            output_tx,
        }
    }

    /// Get a snapshot of the scrollback buffer.
    pub fn scrollback_snapshot(&self) -> Vec<Bytes> {
        self.scrollback.lock().snapshot()
    }

    /// Subscribe to live output.
    pub fn subscribe(&self) -> broadcast::Receiver<Bytes> {
        self.output_tx.subscribe()
    }

    /// Push data into the session (simulates PTY output for testing).
    /// Returns the number of subscribers that received the data.
    pub fn push_output(&self, data: Bytes) -> usize {
        self.scrollback.lock().push(data.clone());
        // Ignore send errors — no subscribers is fine.
        self.output_tx.send(data).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_output_and_snapshot() {
        let session = PtySession::new("s1".into(), 4096);
        session.push_output(Bytes::from_static(b"line 1\n"));
        session.push_output(Bytes::from_static(b"line 2\n"));
        let snap = session.scrollback_snapshot();
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[0], &b"line 1\n"[..]);
    }

    #[tokio::test]
    async fn subscribe_receives_live_data() {
        let session = PtySession::new("s2".into(), 4096);
        let mut rx = session.subscribe();
        session.push_output(Bytes::from_static(b"hello"));
        let received = rx.recv().await.unwrap();
        assert_eq!(received, &b"hello"[..]);
    }
}
