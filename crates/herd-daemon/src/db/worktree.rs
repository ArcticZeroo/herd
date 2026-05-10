use herd_core::error::{DatabaseError, HerdError};
use rusqlite::{params, OptionalExtension};

use super::Database;

/// A row from the `worktrees` table.
#[derive(Debug, Clone)]
pub struct WorktreeRow {
    pub id: String,
    pub project_id: String,
    pub task_id: Option<String>,
    pub path: String,
    pub branch: String,
    pub head_commit: Option<String>,
    pub created_at: String,
}

impl Database {
    /// Insert a new worktree record.
    pub fn create_worktree(
        &self,
        project_id: &str,
        task_id: Option<&str>,
        path: &str,
        branch: &str,
    ) -> Result<WorktreeRow, HerdError> {
        let id = uuid::Uuid::new_v4().to_string();
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO worktrees (id, project_id, task_id, path, branch) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, project_id, task_id, path, branch],
        )
        .map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("insert worktree: {e}"),
            })
        })?;

        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, task_id, path, branch, head_commit, created_at \
                 FROM worktrees WHERE id = ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare get after insert: {e}"),
                })
            })?;

        stmt.query_row(params![id], |row| {
            Ok(WorktreeRow {
                id: row.get(0)?,
                project_id: row.get(1)?,
                task_id: row.get(2)?,
                path: row.get(3)?,
                branch: row.get(4)?,
                head_commit: row.get(5)?,
                created_at: row.get(6)?,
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
                entity: "worktree".into(),
                id: id.clone(),
            })
        })
    }

    /// Fetch a worktree by ID.
    pub fn get_worktree(&self, id: &str) -> Result<Option<WorktreeRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, task_id, path, branch, head_commit, created_at \
                 FROM worktrees WHERE id = ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare get_worktree: {e}"),
                })
            })?;

        stmt.query_row(params![id], |row| {
            Ok(WorktreeRow {
                id: row.get(0)?,
                project_id: row.get(1)?,
                task_id: row.get(2)?,
                path: row.get(3)?,
                branch: row.get(4)?,
                head_commit: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .optional()
        .map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("get_worktree: {e}"),
            })
        })
    }

    /// List worktrees for a project.
    pub fn list_worktrees(&self, project_id: &str) -> Result<Vec<WorktreeRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, task_id, path, branch, head_commit, created_at \
                 FROM worktrees WHERE project_id = ?1 ORDER BY created_at",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare list_worktrees: {e}"),
                })
            })?;

        let rows = stmt
            .query_map(params![project_id], |row| {
                Ok(WorktreeRow {
                    id: row.get(0)?,
                    project_id: row.get(1)?,
                    task_id: row.get(2)?,
                    path: row.get(3)?,
                    branch: row.get(4)?,
                    head_commit: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_worktrees: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_worktrees collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    /// Delete a worktree by ID.
    pub fn delete_worktree(&self, id: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute("DELETE FROM worktrees WHERE id = ?1", params![id])
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("delete_worktree: {e}"),
                })
            })?;

        Ok(affected > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Database, String) {
        let db = Database::in_memory().unwrap();
        let p = db.create_project("wt-proj", "/repo/wt", "", "", &[], "").unwrap();
        (db, p.id)
    }

    #[test]
    fn test_create_and_get_worktree() {
        let (db, pid) = setup();
        let wt = db
            .create_worktree(&pid, None, "/worktrees/feat-1", "feat-1")
            .unwrap();

        assert_eq!(wt.project_id, pid);
        assert_eq!(wt.path, "/worktrees/feat-1");
        assert_eq!(wt.branch, "feat-1");
        assert!(wt.task_id.is_none());

        let fetched = db.get_worktree(&wt.id).unwrap().unwrap();
        assert_eq!(fetched.id, wt.id);
    }

    #[test]
    fn test_create_worktree_with_task() {
        let (db, pid) = setup();
        let task = db.create_task(&pid, "My task", "", Some("feat")).unwrap();
        let wt = db
            .create_worktree(&pid, Some(&task.id), "/worktrees/feat-2", "feat-2")
            .unwrap();

        assert_eq!(wt.task_id.as_deref(), Some(task.id.as_str()));
    }

    #[test]
    fn test_list_worktrees() {
        let (db, pid) = setup();
        db.create_worktree(&pid, None, "/wt/a", "branch-a").unwrap();
        db.create_worktree(&pid, None, "/wt/b", "branch-b").unwrap();

        let list = db.list_worktrees(&pid).unwrap();
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn test_delete_worktree() {
        let (db, pid) = setup();
        let wt = db.create_worktree(&pid, None, "/wt/del", "del").unwrap();
        assert!(db.delete_worktree(&wt.id).unwrap());
        assert!(db.get_worktree(&wt.id).unwrap().is_none());
    }

    #[test]
    fn test_cascade_delete_project_deletes_worktrees() {
        let (db, pid) = setup();
        db.create_worktree(&pid, None, "/wt/c1", "b1").unwrap();
        db.create_worktree(&pid, None, "/wt/c2", "b2").unwrap();

        db.delete_project(&pid).unwrap();
        let list = db.list_worktrees(&pid).unwrap();
        assert!(list.is_empty());
    }
}
