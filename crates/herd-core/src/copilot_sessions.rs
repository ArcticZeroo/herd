use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::error::CopilotSessionError;

/// A session discovered from Copilot CLI's session-store.db.
#[derive(Debug, Clone)]
pub struct CopilotSession {
    pub id: String,
    pub cwd: String,
    pub repository: Option<String>,
    pub branch: Option<String>,
    pub summary: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Discover the path to Copilot's session-store.db.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn copilot_session_store_path() -> Option<PathBuf> {
    let home = dirs_home()?;
    let db_path = home.join(".copilot").join("session-store.db");
    if db_path.exists() {
        Some(db_path)
    } else {
        None
    }
}

/// Validate that the DB has the expected schema (sessions table with required columns).
/// Returns Err with a descriptive message if schema is incompatible.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn validate_session_store_schema(db_path: &Path) -> Result<(), CopilotSessionError> {
    let conn = open_readonly(db_path)?;

    // Check that the sessions table exists
    let table_exists: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='sessions'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|count| count > 0)
        .map_err(|e| CopilotSessionError::QueryFailed(format!("Failed to query sqlite_master: {e}")))?;

    if !table_exists {
        return Err(CopilotSessionError::IncompatibleSchema(
            "'sessions' table not found".into(),
        ));
    }

    // Check required columns exist
    let required_columns = ["id", "cwd", "summary", "created_at", "updated_at"];
    let mut stmt = conn
        .prepare("PRAGMA table_info(sessions)")
        .map_err(|e| CopilotSessionError::QueryFailed(format!("Failed to read table info: {e}")))?;

    let columns: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| CopilotSessionError::QueryFailed(format!("Failed to read columns: {e}")))?
        .filter_map(|r| r.ok())
        .collect();

    for required in &required_columns {
        if !columns.iter().any(|c| c == required) {
            return Err(CopilotSessionError::IncompatibleSchema(
                format!("missing column '{required}'"),
            ));
        }
    }

    Ok(())
}

/// List recent sessions, ordered by updated_at desc.
/// Optional filter by search string matching summary, cwd, or branch.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn list_copilot_sessions(
    db_path: &Path,
    limit: usize,
    search: Option<&str>,
) -> Result<Vec<CopilotSession>, CopilotSessionError> {
    let conn = open_readonly(db_path)?;

    let (sql, params): (String, Vec<Box<dyn rusqlite::types::ToSql>>) = match search {
        Some(term) if !term.is_empty() => {
            let pattern = format!("%{term}%");
            (
                "SELECT id, cwd, repository, branch, summary, created_at, updated_at \
                 FROM sessions \
                 WHERE summary LIKE ?1 OR cwd LIKE ?1 OR branch LIKE ?1 \
                 ORDER BY updated_at DESC LIMIT ?2"
                    .into(),
                vec![Box::new(pattern), Box::new(limit as i64)],
            )
        }
        _ => (
            "SELECT id, cwd, repository, branch, summary, created_at, updated_at \
             FROM sessions ORDER BY updated_at DESC LIMIT ?1"
                .into(),
            vec![Box::new(limit as i64)],
        ),
    };

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| CopilotSessionError::QueryFailed(format!("Failed to prepare query: {e}")))?;

    let param_refs: Vec<&dyn rusqlite::types::ToSql> = params.iter().map(|p| p.as_ref()).collect();

    let rows = stmt
        .query_map(param_refs.as_slice(), |row| {
            Ok(CopilotSession {
                id: row.get(0)?,
                cwd: row.get(1)?,
                repository: row.get(2)?,
                branch: row.get(3)?,
                summary: row.get(4)?,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        })
        .map_err(|e| CopilotSessionError::QueryFailed(format!("Query failed: {e}")))?;

    let mut sessions = Vec::new();
    for row in rows {
        sessions.push(row.map_err(|e| CopilotSessionError::QueryFailed(format!("Row read error: {e}")))?);
    }
    Ok(sessions)
}

/// Get a single session by ID.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn get_copilot_session(
    db_path: &Path,
    session_id: &str,
) -> Result<Option<CopilotSession>, CopilotSessionError> {
    let conn = open_readonly(db_path)?;

    let mut stmt = conn
        .prepare(
            "SELECT id, cwd, repository, branch, summary, created_at, updated_at \
             FROM sessions WHERE id = ?1",
        )
        .map_err(|e| CopilotSessionError::QueryFailed(format!("Failed to prepare query: {e}")))?;

    let result = stmt
        .query_row([session_id], |row| {
            Ok(CopilotSession {
                id: row.get(0)?,
                cwd: row.get(1)?,
                repository: row.get(2)?,
                branch: row.get(3)?,
                summary: row.get(4)?,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        });

    match result {
        Ok(session) => Ok(Some(session)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(CopilotSessionError::QueryFailed(format!("Query failed: {e}"))),
    }
}

// ── Helpers ──────────────────────────────────────────────────────────

fn dirs_home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())
}

fn open_readonly(db_path: &Path) -> Result<Connection, CopilotSessionError> {
    Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| CopilotSessionError::DatabaseOpen(e.to_string()))
}

// ── Tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_copilot_session_store_path() {
        // On a dev machine with Copilot CLI installed this returns Some.
        // If not installed, the test still passes—just confirms the function works.
        let path = copilot_session_store_path();
        if let Some(ref p) = path {
            assert!(p.ends_with("session-store.db"));
        }
    }

    fn create_test_db(path: &Path, with_sessions_table: bool) {
        let conn = Connection::open(path).expect("create test db");
        if with_sessions_table {
            conn.execute_batch(
                "CREATE TABLE sessions (
                    id TEXT PRIMARY KEY,
                    cwd TEXT NOT NULL,
                    repository TEXT,
                    host_type TEXT,
                    branch TEXT,
                    summary TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                )",
            )
            .expect("create table");
        }
    }

    fn insert_session(
        path: &Path,
        id: &str,
        cwd: &str,
        branch: Option<&str>,
        summary: Option<&str>,
    ) {
        let conn = Connection::open(path).expect("open test db");
        conn.execute(
            "INSERT INTO sessions (id, cwd, repository, branch, summary, created_at, updated_at)
             VALUES (?1, ?2, NULL, ?3, ?4, datetime('now', '-1 hour'), datetime('now'))",
            rusqlite::params![id, cwd, branch, summary],
        )
        .expect("insert session");
    }

    #[test]
    fn test_validate_schema_missing_table() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let db_path = dir.path().join("test.db");
        create_test_db(&db_path, false);
        // Create an empty DB (no sessions table)
        Connection::open(&db_path).expect("ensure db exists");

        let result = validate_session_store_schema(&db_path);
        assert!(result.is_err());
        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("sessions"));
    }

    #[test]
    fn test_validate_schema_success() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let db_path = dir.path().join("test.db");
        create_test_db(&db_path, true);

        let result = validate_session_store_schema(&db_path);
        assert!(result.is_ok(), "Expected Ok, got: {:?}", result);
    }

    #[test]
    fn test_list_sessions() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let db_path = dir.path().join("test.db");
        create_test_db(&db_path, true);

        insert_session(&db_path, "s1", "/home/user/project-a", Some("main"), Some("Fix bug"));
        insert_session(&db_path, "s2", "/home/user/project-b", Some("dev"), Some("Add feature"));
        insert_session(&db_path, "s3", "/home/user/project-a", None, None);

        let sessions = list_copilot_sessions(&db_path, 10, None).expect("list");
        assert_eq!(sessions.len(), 3);
        // Ordered by updated_at DESC — all have same updated_at so just check we got them all
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.contains(&"s1"));
        assert!(ids.contains(&"s2"));
        assert!(ids.contains(&"s3"));
    }

    #[test]
    fn test_list_sessions_with_search() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let db_path = dir.path().join("test.db");
        create_test_db(&db_path, true);

        insert_session(&db_path, "s1", "/home/user/project-a", Some("main"), Some("Fix bug"));
        insert_session(&db_path, "s2", "/home/user/project-b", Some("dev"), Some("Add feature"));
        insert_session(&db_path, "s3", "/home/user/project-c", Some("main"), Some("Refactor tests"));

        let sessions = list_copilot_sessions(&db_path, 10, Some("bug")).expect("search");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "s1");

        let sessions = list_copilot_sessions(&db_path, 10, Some("project-b")).expect("search cwd");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "s2");

        let sessions = list_copilot_sessions(&db_path, 10, Some("main")).expect("search branch");
        assert_eq!(sessions.len(), 2);
    }

    #[test]
    fn test_get_session() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let db_path = dir.path().join("test.db");
        create_test_db(&db_path, true);

        insert_session(&db_path, "abc-123", "/home/user/myproject", Some("feat"), Some("Hello"));

        let found = get_copilot_session(&db_path, "abc-123").expect("get");
        assert!(found.is_some());
        let s = found.unwrap();
        assert_eq!(s.id, "abc-123");
        assert_eq!(s.cwd, "/home/user/myproject");
        assert_eq!(s.branch.as_deref(), Some("feat"));
        assert_eq!(s.summary.as_deref(), Some("Hello"));

        let not_found = get_copilot_session(&db_path, "nonexistent").expect("get missing");
        assert!(not_found.is_none());
    }
}
