use std::sync::Arc;

use parking_lot::Mutex;
use regex::Regex;

/// Watches agent PTY output for session identifiers.
/// Different agents emit session info differently:
/// - GitHub Copilot: prints something like "Session: <uuid>" or stores in a state file
pub struct SessionDetector {
    /// The detected session ID, if any.
    detected_id: Arc<Mutex<Option<String>>>,
    /// Patterns to look for in output.
    patterns: Vec<Regex>,
}

impl std::fmt::Debug for SessionDetector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionDetector")
            .field("detected_id", &self.detected_id)
            .field("patterns_count", &self.patterns.len())
            .finish()
    }
}

impl SessionDetector {
    pub fn new() -> Self {
        let patterns = vec![
            // "Session ID: <uuid>"
            Regex::new(r"(?i)session\s*(?:id)?[:\s]+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})").unwrap(),
            // "Resuming session <uuid>"
            Regex::new(r"(?i)resum(?:ing|ed)\s+session\s+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})").unwrap(),
            // Generic UUID on a line with "session" nearby
            Regex::new(r"(?i)session[^\n]{0,30}([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})").unwrap(),
        ];
        Self {
            detected_id: Arc::new(Mutex::new(None)),
            patterns,
        }
    }

    /// Feed a chunk of output and check for session IDs.
    pub fn feed(&self, data: &[u8]) {
        if self.detected_id.lock().is_some() {
            return; // Already detected
        }
        let text = String::from_utf8_lossy(data);
        for pattern in &self.patterns {
            if let Some(caps) = pattern.captures(&text) {
                if let Some(id) = caps.get(1) {
                    let mut detected = self.detected_id.lock();
                    if detected.is_none() {
                        *detected = Some(id.as_str().to_string());
                        tracing::info!(session_id = %id.as_str(), "detected agent session ID");
                    }
                    return;
                }
            }
        }
    }

    /// Get the detected session ID.
    pub fn session_id(&self) -> Option<String> {
        self.detected_id.lock().clone()
    }

    /// Explicitly set a session ID (e.g., from config or CLI).
    pub fn set_session_id(&self, id: String) {
        *self.detected_id.lock() = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_detector_uuid() {
        let detector = SessionDetector::new();
        detector.feed(b"Starting agent...\nSession ID: 550e8400-e29b-41d4-a716-446655440000\nReady.");
        assert_eq!(
            detector.session_id(),
            Some("550e8400-e29b-41d4-a716-446655440000".to_string())
        );
    }

    #[test]
    fn test_session_detector_no_match() {
        let detector = SessionDetector::new();
        detector.feed(b"Starting agent...\nHello world\nReady.");
        assert_eq!(detector.session_id(), None);
    }

    #[test]
    fn test_session_detector_resume_pattern() {
        let detector = SessionDetector::new();
        detector.feed(b"Resuming session a1b2c3d4-e5f6-7890-abcd-ef1234567890");
        assert_eq!(
            detector.session_id(),
            Some("a1b2c3d4-e5f6-7890-abcd-ef1234567890".to_string())
        );
    }

    #[test]
    fn test_session_detector_only_first() {
        let detector = SessionDetector::new();
        detector.feed(b"Session: 11111111-1111-1111-1111-111111111111");
        detector.feed(b"Session: 22222222-2222-2222-2222-222222222222");
        assert_eq!(
            detector.session_id(),
            Some("11111111-1111-1111-1111-111111111111".to_string())
        );
    }

    #[test]
    fn test_session_detector_set_explicit() {
        let detector = SessionDetector::new();
        detector.set_session_id("manual-id-123".to_string());
        assert_eq!(detector.session_id(), Some("manual-id-123".to_string()));
        // Feed should not overwrite
        detector.feed(b"Session: 33333333-3333-3333-3333-333333333333");
        assert_eq!(detector.session_id(), Some("manual-id-123".to_string()));
    }

    #[test]
    fn test_session_detector_case_insensitive() {
        let detector = SessionDetector::new();
        detector.feed(b"SESSION ID: aabbccdd-eeff-0011-2233-445566778899");
        assert_eq!(
            detector.session_id(),
            Some("aabbccdd-eeff-0011-2233-445566778899".to_string())
        );
    }
}
