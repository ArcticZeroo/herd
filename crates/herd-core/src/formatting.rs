use chrono::{DateTime, Utc};

/// Format a timestamp string as a human-readable relative time (e.g. "5m ago").
///
/// Accepts ISO 8601 (`2024-01-01T12:00:00.000Z`) and SQLite-style
/// (`2024-01-01 12:00:00`) timestamps.  Returns the raw string on parse failure.
pub fn relative_time(timestamp: &str) -> String {
    let parsed = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%dT%H:%M:%S%.fZ")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%d %H:%M:%S"));
    match parsed {
        Ok(dt) => relative_time_from_chrono(dt.and_utc()),
        Err(_) => timestamp.to_string(),
    }
}

/// Format a `chrono::DateTime<Utc>` as a human-readable relative time.
pub fn relative_time_from_chrono(dt: DateTime<Utc>) -> String {
    let elapsed = Utc::now() - dt;
    if elapsed.num_minutes() < 1 {
        "just now".to_string()
    } else if elapsed.num_minutes() < 60 {
        format!("{}m ago", elapsed.num_minutes())
    } else if elapsed.num_hours() < 24 {
        format!("{}h ago", elapsed.num_hours())
    } else {
        format!("{}d ago", elapsed.num_days())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn test_relative_time_from_chrono_just_now() {
        let dt = Utc::now() - Duration::seconds(10);
        assert_eq!(relative_time_from_chrono(dt), "just now");
    }

    #[test]
    fn test_relative_time_from_chrono_minutes() {
        let dt = Utc::now() - Duration::minutes(5);
        assert_eq!(relative_time_from_chrono(dt), "5m ago");
    }

    #[test]
    fn test_relative_time_from_chrono_hours() {
        let dt = Utc::now() - Duration::hours(3);
        assert_eq!(relative_time_from_chrono(dt), "3h ago");
    }

    #[test]
    fn test_relative_time_from_chrono_days() {
        let dt = Utc::now() - Duration::days(7);
        assert_eq!(relative_time_from_chrono(dt), "7d ago");
    }

    #[test]
    fn test_relative_time_iso_format() {
        // A timestamp far in the past
        let result = relative_time("2020-01-01T00:00:00.000Z");
        assert!(result.ends_with("d ago"));
    }

    #[test]
    fn test_relative_time_sqlite_format() {
        let result = relative_time("2020-01-01 00:00:00");
        assert!(result.ends_with("d ago"));
    }

    #[test]
    fn test_relative_time_invalid() {
        assert_eq!(relative_time("not-a-date"), "not-a-date");
    }
}
