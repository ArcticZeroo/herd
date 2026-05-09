//! SQLite database layer.
//!
//! Provides a connection-pooled interface to the herd daemon's SQLite database
//! with CRUD operations for projects, tasks, and worktrees.

pub mod notes;
pub mod project;
pub mod schema;
pub mod task;
pub mod worktree;

pub use notes::NoteRow;
pub use project::ProjectRow;
pub use task::TaskRow;
pub use worktree::WorktreeRow;

use std::path::Path;

use herd_core::error::{DatabaseError, HerdError};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;

/// Thread-safe database handle backed by a connection pool.
pub struct Database {
    pool: Pool<SqliteConnectionManager>,
}

impl Database {
    /// Open (or create) a database at the given file path.
    pub fn new(path: &Path) -> Result<Self, HerdError> {
        let manager = SqliteConnectionManager::file(path);
        let pool = Pool::builder()
            .max_size(4)
            .build(manager)
            .map_err(|e| {
                HerdError::Database(DatabaseError::ConnectionFailed {
                    reason: format!("pool build failed: {e}"),
                })
            })?;

        // Enable WAL mode and initialize schema
        {
            let conn = pool.get().map_err(|e| {
                HerdError::Database(DatabaseError::ConnectionFailed {
                    reason: format!("get conn for init: {e}"),
                })
            })?;
            Self::enable_wal(&conn)?;
            Self::enable_fk(&conn)?;
            schema::init_schema(&conn)?;
        }

        Ok(Self { pool })
    }

    /// Create an in-memory database (for tests).
    pub fn in_memory() -> Result<Self, HerdError> {
        let manager = SqliteConnectionManager::memory();
        let pool = Pool::builder()
            .max_size(1) // single connection for in-memory to share state
            .build(manager)
            .map_err(|e| {
                HerdError::Database(DatabaseError::ConnectionFailed {
                    reason: format!("pool build failed: {e}"),
                })
            })?;

        {
            let conn = pool.get().map_err(|e| {
                HerdError::Database(DatabaseError::ConnectionFailed {
                    reason: format!("get conn for init: {e}"),
                })
            })?;
            Self::enable_fk(&conn)?;
            schema::init_schema(&conn)?;
        }

        Ok(Self { pool })
    }

    /// Get a connection from the pool.
    pub(crate) fn conn(
        &self,
    ) -> Result<r2d2::PooledConnection<SqliteConnectionManager>, HerdError> {
        self.pool.get().map_err(|e| {
            HerdError::Database(DatabaseError::ConnectionFailed {
                reason: format!("pool get: {e}"),
            })
        })
    }

    fn enable_wal(conn: &Connection) -> Result<(), HerdError> {
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| {
                HerdError::Database(DatabaseError::MigrationFailed {
                    reason: format!("enable WAL: {e}"),
                })
            })
    }

    fn enable_fk(conn: &Connection) -> Result<(), HerdError> {
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| {
                HerdError::Database(DatabaseError::MigrationFailed {
                    reason: format!("enable FK: {e}"),
                })
            })
    }

    /// Check if WAL mode is enabled (for testing).
    pub fn journal_mode(&self) -> Result<String, HerdError> {
        let conn = self.conn()?;
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("query journal_mode: {e}"),
                })
            })?;
        Ok(mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_in_memory_database_creates_successfully() {
        let db = Database::in_memory().unwrap();
        // Verify we can get a connection
        let _conn = db.conn().unwrap();
    }

    #[test]
    fn test_file_database_uses_wal() {
        let dir = std::env::temp_dir().join(format!("herd_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");

        let db = Database::new(&db_path).unwrap();
        let mode = db.journal_mode().unwrap();
        assert_eq!(mode.to_lowercase(), "wal");

        // Cleanup
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_schema_version_recorded() {
        let db = Database::in_memory().unwrap();
        let conn = db.conn().unwrap();
        let version: i64 = conn
            .query_row(
                "SELECT MAX(version) FROM schema_version",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 2);
    }
}

