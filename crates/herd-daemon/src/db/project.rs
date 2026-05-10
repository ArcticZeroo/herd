use herd_core::error::{DatabaseError, HerdError};
use rusqlite::{params, OptionalExtension};

use super::Database;

/// A row from the `projects` table.
#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub repo_path: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: String,
    pub remote_url: String,
    pub checkouts: Vec<String>,
    pub main_branch: String,
}

/// Parse JSON array string into Vec<String>, defaulting to empty vec.
fn parse_checkouts_json(s: &str) -> Vec<String> {
    serde_json::from_str(s).unwrap_or_default()
}

/// Serialize Vec<String> to JSON array string.
fn checkouts_to_json(checkouts: &[String]) -> String {
    serde_json::to_string(checkouts).unwrap_or_else(|_| "[]".to_string())
}

impl Database {
    /// Insert a new project and return the created row.
    pub fn create_project(
        &self,
        name: &str,
        repo_path: &str,
        description: &str,
    ) -> Result<ProjectRow, HerdError> {
        let id = uuid::Uuid::new_v4().to_string();
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO projects (id, name, repo_path, description) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, repo_path, description],
        )
        .map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("insert project: {e}"),
            })
        })?;

        let mut stmt = conn
            .prepare(
                "SELECT id, name, repo_path, description, created_at, updated_at FROM projects WHERE id = ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare get after insert: {e}"),
                })
            })?;

        stmt.query_row(params![id], |row| {
            Ok(ProjectRow {
                id: row.get(0)?,
                name: row.get(1)?,
                repo_path: row.get(2)?,
                description: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })
        .optional()
        .map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("get after insert: {e}"),
            })
        })?
        .ok_or_else(|| {
            HerdError::Database(DatabaseError::NotFound {
                entity: "project".into(),
                id: id.clone(),
            })
        })
    }

    /// Fetch a project by its ID.
    pub fn get_project(&self, id: &str) -> Result<Option<ProjectRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, repo_path, description, created_at, updated_at FROM projects WHERE id = ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare get_project: {e}"),
                })
            })?;

        let row = stmt
            .query_row(params![id], |row| {
                Ok(ProjectRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    repo_path: row.get(2)?,
                    description: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            })
            .optional()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("get_project: {e}"),
                })
            })?;

        Ok(row)
    }

    /// List all projects.
    pub fn list_projects(&self) -> Result<Vec<ProjectRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT id, name, repo_path, description, created_at, updated_at FROM projects ORDER BY name")
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare list_projects: {e}"),
                })
            })?;

        let rows = stmt
            .query_map([], |row| {
                Ok(ProjectRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    repo_path: row.get(2)?,
                    description: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            })
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_projects: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_projects collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    /// Delete a project by ID. Cascades to tasks, worktrees, etc.
    pub fn delete_project(&self, id: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute("DELETE FROM projects WHERE id = ?1", params![id])
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("delete_project: {e}"),
                })
            })?;

        Ok(affected > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_and_get_project() {
        let db = Database::in_memory().unwrap();
        let p = db.create_project("test-proj", "/tmp/repo", "A test project").unwrap();
        assert_eq!(p.name, "test-proj");
        assert_eq!(p.repo_path, "/tmp/repo");
        assert_eq!(p.description, "A test project");

        let fetched = db.get_project(&p.id).unwrap().unwrap();
        assert_eq!(fetched.id, p.id);
        assert_eq!(fetched.name, "test-proj");
    }

    #[test]
    fn test_list_projects() {
        let db = Database::in_memory().unwrap();
        db.create_project("alpha", "/repo/a", "").unwrap();
        db.create_project("beta", "/repo/b", "").unwrap();

        let projects = db.list_projects().unwrap();
        assert_eq!(projects.len(), 2);
        // Ordered by name
        assert_eq!(projects[0].name, "alpha");
        assert_eq!(projects[1].name, "beta");
    }

    #[test]
    fn test_delete_project() {
        let db = Database::in_memory().unwrap();
        let p = db.create_project("doomed", "/repo/doomed", "").unwrap();
        assert!(db.delete_project(&p.id).unwrap());
        assert!(db.get_project(&p.id).unwrap().is_none());
    }

    #[test]
    fn test_delete_nonexistent_project() {
        let db = Database::in_memory().unwrap();
        assert!(!db.delete_project("no-such-id").unwrap());
    }
}
