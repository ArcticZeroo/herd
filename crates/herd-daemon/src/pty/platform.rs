use std::io;

/// Platform-abstracted PTY master handle.
///
/// The real implementation will use `windows-rs` ConPTY on Windows
/// and `nix::pty::openpty` on Unix. For now only a mock is provided.
pub trait PtyMaster: Send + 'static {
    /// Read bytes from the PTY slave's output.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    /// Write bytes to the PTY slave's input.
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    /// Resize the PTY to the given dimensions.
    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()>;
}

#[cfg(test)]
pub struct MockPtyMaster {
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    written: Vec<u8>,
    size: (u16, u16),
}

#[cfg(test)]
impl MockPtyMaster {
    /// Create a mock PTY master. Returns `(master, sender)` where `sender` can
    /// feed data that `master.read()` will return.
    pub fn new() -> (Self, std::sync::mpsc::Sender<Vec<u8>>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let master = Self {
            rx,
            written: Vec::new(),
            size: (80, 24),
        };
        (master, tx)
    }

    pub fn written(&self) -> &[u8] {
        &self.written
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }
}

#[cfg(test)]
impl PtyMaster for MockPtyMaster {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.rx.recv() {
            Ok(data) => {
                let n = data.len().min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
            Err(_) => Ok(0),
        }
    }

    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.written.extend_from_slice(data);
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.size = (cols, rows);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_read_write_resize() {
        let (mut master, tx) = MockPtyMaster::new();
        tx.send(b"hello".to_vec()).unwrap();

        let mut buf = [0u8; 64];
        let n = master.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"hello");

        master.write_all(b"input").unwrap();
        assert_eq!(master.written(), b"input");

        master.resize(120, 40).unwrap();
        assert_eq!(master.size(), (120, 40));
    }
}
