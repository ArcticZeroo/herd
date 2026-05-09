use std::sync::Arc;

use parking_lot::Mutex;
use regex::Regex;

/// Known built-in agent types with baked-in session detection patterns.
const COPILOT_PATTERNS: &[&str] = &[
    // "Session ID: <uuid>"
    r"(?i)session\s*(?:id)?[:\s]+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})",
    // "Resuming session <uuid>"
    r"(?i)resum(?:ing|ed)\s+session\s+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})",
    // Generic UUID on a line with "session" nearby
    r"(?i)session[^\n]{0,30}([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})",
];

const CLAUDE_PATTERNS: &[&str] = &[
    // Claude Code session patterns
    r"(?i)session\s*(?:id)?[:\s]+([a-zA-Z0-9_-]{20,})",
    r"(?i)continu(?:ing|ed)\s+session\s+([a-zA-Z0-9_-]{20,})",
    r"(?i)resum(?:ing|ed)\s+(?:from\s+)?([a-zA-Z0-9_-]{20,})",
];

/// Watches agent PTY output for session identifiers.
/// Patterns are selected based on agent type (built-in or custom).
pub struct SessionDetector {
    /// The detected session ID, if any.
    detected_id: Arc<Mutex<Option<String>>>,
    /// Patterns to look for in output.
    patterns: Vec<Regex>,
    /// The agent type this detector is configured for.
    agent_type: Option<String>,
}

impl std::fmt::Debug for SessionDetector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionDetector")
            .field("detected_id", &self.detected_id)
            .field("agent_type", &self.agent_type)
            .field("patterns_count", &self.patterns.len())
            .finish()
    }
}

impl SessionDetector {
    /// Create a detector with default (Copilot) patterns.
    /// Used when no agent type is specified.
    pub fn new() -> Self {
        Self::for_agent_type(None, None)
    }

    /// Create a detector configured for a specific agent type.
    ///
    /// Built-in types ("copilot", "claude") use known patterns.
    /// Custom types use the provided `custom_pattern` if any.
    /// If no patterns apply, the detector won't detect anything
    /// (resumption disabled for that agent type).
    pub fn for_agent_type(
        agent_type: Option<&str>,
        custom_pattern: Option<&str>,
    ) -> Self {
        let mut patterns = Vec::new();

        match agent_type.map(|s| s.to_lowercase()).as_deref() {
            Some("copilot") | None => {
                // Default to Copilot patterns
                for p in COPILOT_PATTERNS {
                    if let Ok(re) = Regex::new(p) {
                        patterns.push(re);
                    }
                }
            }
            Some("claude") => {
                for p in CLAUDE_PATTERNS {
                    if let Ok(re) = Regex::new(p) {
                        patterns.push(re);
                    }
                }
            }
            Some(_) => {
                // Unknown agent type — only use custom pattern if provided
            }
        }

        // Custom pattern always appended (can augment built-in or be sole pattern)
        if let Some(pat) = custom_pattern {
            match Regex::new(pat) {
                Ok(re) => patterns.push(re),
                Err(e) => {
                    tracing::warn!(
                        pattern = pat,
                        error = %e,
                        "invalid custom session_id_pattern, ignoring"
                    );
                }
            }
        }

        Self {
            detected_id: Arc::new(Mutex::new(None)),
            patterns,
            agent_type: agent_type.map(|s| s.to_string()),
        }
    }

    /// Whether this detector has any patterns configured (i.e., can detect sessions).
    pub fn can_detect(&self) -> bool {
        !self.patterns.is_empty()
    }

    /// The agent type this detector is configured for.
    pub fn agent_type(&self) -> Option<&str> {
        self.agent_type.as_deref()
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
                        tracing::info!(
                            session_id = %id.as_str(),
                            agent_type = ?self.agent_type,
                            "detected agent session ID"
                        );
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
    fn test_copilot_detector_uuid() {
        let detector = SessionDetector::for_agent_type(Some("copilot"), None);
        detector.feed(b"Starting agent...\nSession ID: 550e8400-e29b-41d4-a716-446655440000\nReady.");
        assert_eq!(
            detector.session_id(),
            Some("550e8400-e29b-41d4-a716-446655440000".to_string())
        );
    }

    #[test]
    fn test_default_detector_is_copilot() {
        let detector = SessionDetector::new();
        detector.feed(b"Session ID: 550e8400-e29b-41d4-a716-446655440000");
        assert!(detector.session_id().is_some());
    }

    #[test]
    fn test_claude_detector() {
        let detector = SessionDetector::for_agent_type(Some("claude"), None);
        detector.feed(b"Continuing session abc123_def456-ghi789xyz");
        assert_eq!(
            detector.session_id(),
            Some("abc123_def456-ghi789xyz".to_string())
        );
    }

    #[test]
    fn test_custom_pattern() {
        let detector = SessionDetector::for_agent_type(
            Some("my-agent"),
            Some(r"MyAgent session: (\S+)"),
        );
        assert!(detector.can_detect());
        detector.feed(b"MyAgent session: custom-sess-42");
        assert_eq!(
            detector.session_id(),
            Some("custom-sess-42".to_string())
        );
    }

    #[test]
    fn test_unknown_type_no_pattern() {
        let detector = SessionDetector::for_agent_type(Some("unknown-agent"), None);
        assert!(!detector.can_detect());
        detector.feed(b"Session: 550e8400-e29b-41d4-a716-446655440000");
        assert_eq!(detector.session_id(), None);
    }

    #[test]
    fn test_invalid_custom_pattern_ignored() {
        let detector = SessionDetector::for_agent_type(
            Some("bad"),
            Some(r"[invalid(regex"),
        );
        assert!(!detector.can_detect());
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

    #[test]
    fn test_agent_type_stored() {
        let detector = SessionDetector::for_agent_type(Some("claude"), None);
        assert_eq!(detector.agent_type(), Some("claude"));

        let detector = SessionDetector::new();
        assert_eq!(detector.agent_type(), None);
    }
}
