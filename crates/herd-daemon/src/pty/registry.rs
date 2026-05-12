use bytes::Bytes;
use dashmap::DashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

use herd_core::error::PtyError;

use super::session::PtySession;

pub type ClientId = String;

/// Manages all PTY sessions and client attach/detach.
pub struct PtyRegistry {
    sessions: DashMap<String, Arc<PtySession>>,
    attached: DashMap<String, ClientId>,
    /// PTY master writers keyed by session ID — for forwarding stdin.
    writers: DashMap<String, Arc<Mutex<Box<dyn std::io::Write + Send>>>>,
    /// PTY master handles for resize — portable-pty MasterPty.
    masters: DashMap<String, Arc<Mutex<Box<dyn portable_pty::MasterPty + Send>>>>,
}

/// Returned on successful attach — contains scrollback replay data and a live stream.
pub struct AttachHandle {
    pub scrollback: Vec<Bytes>,
    pub live_stream: broadcast::Receiver<Bytes>,
}

impl std::fmt::Debug for AttachHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachHandle")
            .field("scrollback_len", &self.scrollback.len())
            .finish()
    }
}

impl PtyRegistry {
    pub fn new() -> Self {
        Self {
            sessions: DashMap::new(),
            attached: DashMap::new(),
            writers: DashMap::new(),
            masters: DashMap::new(),
        }
    }

    /// Create a new PTY session and register it.
    pub fn create_session(&self, id: String, scrollback_size: usize) -> Arc<PtySession> {
        let session = Arc::new(PtySession::new(id.clone(), scrollback_size));
        self.sessions.insert(id, Arc::clone(&session));
        session
    }

    /// Attach a client to a session. Returns scrollback + live stream.
    pub fn attach(
        &self,
        session_id: &str,
        client_id: ClientId,
    ) -> Result<AttachHandle, PtyError> {
        tracing::info!(session_id, client_id = %client_id, "PtyRegistry::attach called");

        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| {
                tracing::warn!(session_id, "attach: session not found in registry");
                let known: Vec<_> = self.sessions.iter().map(|e| e.key().clone()).collect();
                tracing::info!(session_id, ?known, "known sessions");
                PtyError::SessionNotFound {
                    session_id: session_id.to_string(),
                }
            })?;

        // Exclusive attach: only one client per session.
        if self.attached.contains_key(session_id) {
            let existing = self.attached.get(session_id).map(|e| e.value().clone());
            tracing::warn!(session_id, ?existing, "attach: already attached");
            return Err(PtyError::AlreadyAttached {
                session_id: session_id.to_string(),
            });
        }

        let scrollback = session.scrollback_snapshot();
        let live_stream = session.subscribe();
        self.attached.insert(session_id.to_string(), client_id.clone());

        tracing::info!(
            session_id,
            client_id = %client_id,
            scrollback_chunks = scrollback.len(),
            scrollback_bytes = scrollback.iter().map(|b| b.len()).sum::<usize>(),
            "attach successful"
        );

        Ok(AttachHandle {
            scrollback,
            live_stream,
        })
    }

    /// Detach a client from a session.
    pub fn detach(&self, session_id: &str, client_id: &ClientId) {
        tracing::info!(session_id, client_id = %client_id, "PtyRegistry::detach");
        self.attached.remove(session_id);
    }

    /// Check if a session has a client attached.
    pub fn is_attached(&self, session_id: &str) -> bool {
        self.attached.contains_key(session_id)
    }

    /// Remove a session entirely.
    pub fn remove_session(&self, session_id: &str) {
        self.sessions.remove(session_id);
        self.attached.remove(session_id);
        self.writers.remove(session_id);
        self.masters.remove(session_id);
    }

    /// Store a PTY master and its writer for a session (for stdin forwarding and resize).
    pub fn set_master(
        &self,
        session_id: &str,
        master: Box<dyn portable_pty::MasterPty + Send>,
        writer: Box<dyn std::io::Write + Send>,
    ) {
        self.writers.insert(session_id.to_string(), Arc::new(Mutex::new(writer)));
        self.masters.insert(session_id.to_string(), Arc::new(Mutex::new(master)));
    }

    /// Get a clone of the writer Arc for a session (for DSR responses in read loop).
    pub fn get_writer(&self, session_id: &str) -> Option<Arc<Mutex<Box<dyn std::io::Write + Send>>>> {
        self.writers.get(session_id).map(|r| Arc::clone(r.value()))
    }

    /// Write data to a session's PTY stdin.
    pub fn write_to_session(&self, session_id: &str, data: &[u8]) -> Result<(), PtyError> {
        let writer = self.writers.get(session_id).ok_or_else(|| PtyError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        let mut w = writer.lock().map_err(|_| PtyError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        use std::io::Write;
        w.write_all(data).map_err(PtyError::Io)?;
        Ok(())
    }

    /// Resize a session's PTY.
    pub fn resize_session(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), PtyError> {
        let master = self.masters.get(session_id).ok_or_else(|| PtyError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        let m = master.lock().map_err(|_| PtyError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        m.resize(portable_pty::PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| PtyError::Io(std::io::Error::new(std::io::ErrorKind::Other, e)))?;
        Ok(())
    }

    /// List all session IDs.
    pub fn session_ids(&self) -> Vec<String> {
        self.sessions
            .iter()
            .map(|entry| entry.key().clone())
            .collect::<Vec<String>>()
    }
}

impl Default for PtyRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_remove_session() {
        let reg = PtyRegistry::new();
        reg.create_session("s1".into(), 1024);
        assert_eq!(reg.session_ids().len(), 1);
        reg.remove_session("s1");
        assert!(reg.session_ids().is_empty());
    }

    #[test]
    fn attach_and_detach() {
        let reg = PtyRegistry::new();
        reg.create_session("s1".into(), 1024);
        let handle = reg.attach("s1", "c1".into()).unwrap();
        assert!(handle.scrollback.is_empty());
        assert!(reg.is_attached("s1"));
        reg.detach("s1", &"c1".into());
        assert!(!reg.is_attached("s1"));
    }

    #[test]
    fn exclusive_attach() {
        let reg = PtyRegistry::new();
        reg.create_session("s1".into(), 1024);
        reg.attach("s1", "c1".into()).unwrap();
        let err = reg.attach("s1", "c2".into()).unwrap_err();
        assert!(matches!(err, PtyError::AlreadyAttached { .. }));
    }

    #[test]
    fn detach_allows_reattach() {
        let reg = PtyRegistry::new();
        reg.create_session("s1".into(), 1024);
        reg.attach("s1", "c1".into()).unwrap();
        reg.detach("s1", &"c1".into());
        reg.attach("s1", "c2".into()).unwrap();
        assert!(reg.is_attached("s1"));
    }

    #[test]
    fn attach_nonexistent_session() {
        let reg = PtyRegistry::new();
        let err = reg.attach("nope", "c1".into()).unwrap_err();
        assert!(matches!(err, PtyError::SessionNotFound { .. }));
    }

    #[test]
    fn session_ids_listing() {
        let reg = PtyRegistry::new();
        reg.create_session("a".into(), 1024);
        reg.create_session("b".into(), 1024);
        reg.create_session("c".into(), 1024);
        let mut ids = reg.session_ids();
        ids.sort();
        assert_eq!(ids, vec!["a", "b", "c"]);
    }
}
