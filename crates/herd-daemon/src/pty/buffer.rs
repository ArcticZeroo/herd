use bytes::Bytes;
use std::collections::VecDeque;

/// Ring buffer of recent PTY output for "instant replay" on attach.
pub struct ScrollbackBuffer {
    buf: VecDeque<Bytes>,
    max_bytes: usize,
    current_bytes: usize,
}

impl ScrollbackBuffer {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            buf: VecDeque::new(),
            max_bytes,
            current_bytes: 0,
        }
    }

    /// Append data to the buffer, evicting oldest chunks if over capacity.
    pub fn push(&mut self, data: Bytes) {
        let len = data.len();
        if len == 0 {
            return;
        }
        self.buf.push_back(data);
        self.current_bytes += len;
        while self.current_bytes > self.max_bytes {
            if let Some(evicted) = self.buf.pop_front() {
                let evicted_len: usize = evicted.len();
                self.current_bytes -= evicted_len;
            } else {
                break;
            }
        }
    }

    /// Return a snapshot of all buffered chunks (oldest first).
    pub fn snapshot(&self) -> Vec<Bytes> {
        self.buf.iter().cloned().collect()
    }

    /// Clear all buffered data.
    pub fn clear(&mut self) {
        self.buf.clear();
        self.current_bytes = 0;
    }

    /// Current total bytes stored.
    pub fn current_bytes(&self) -> usize {
        self.current_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_and_snapshot() {
        let mut buf = ScrollbackBuffer::new(1024);
        buf.push(Bytes::from_static(b"hello "));
        buf.push(Bytes::from_static(b"world"));
        let snap = buf.snapshot();
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[0], &b"hello "[..]);
        assert_eq!(snap[1], &b"world"[..]);
        assert_eq!(buf.current_bytes(), 11);
    }

    #[test]
    fn overflow_evicts_oldest() {
        let mut buf = ScrollbackBuffer::new(10);
        buf.push(Bytes::from_static(b"aaaa")); // 4
        buf.push(Bytes::from_static(b"bbbb")); // 4 → total 8
        buf.push(Bytes::from_static(b"cccc")); // 4 → total 12, evict "aaaa" → 8
        assert!(buf.current_bytes() <= 10);
        let snap = buf.snapshot();
        assert_eq!(snap[0], &b"bbbb"[..]);
        assert_eq!(snap[1], &b"cccc"[..]);
    }

    #[test]
    fn clear_resets() {
        let mut buf = ScrollbackBuffer::new(1024);
        buf.push(Bytes::from_static(b"data"));
        buf.clear();
        assert_eq!(buf.current_bytes(), 0);
        assert!(buf.snapshot().is_empty());
    }

    #[test]
    fn empty_snapshot() {
        let buf = ScrollbackBuffer::new(1024);
        assert!(buf.snapshot().is_empty());
        assert_eq!(buf.current_bytes(), 0);
    }
}
