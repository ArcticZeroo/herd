use herd_core::error::{DatabaseError, HerdError};
use rusqlite::{params, OptionalExtension};

use super::Database;

/// A row from the `tasks` table.
#[derive(Debug, Clone)]
pub struct TaskRow {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub agent_session_id: Option<String>,
    pub agent_type: Option<String>,
    pub status_message: Option<String>,
}

impl Database {
    /// Insert a new task.
    pub fn create_task(
        &self,
        project_id: &str,
        title: &str,
        description: &str,
        branch: Option<&str>,
    ) -> Result<TaskRow, HerdError> {
        let id = uuid::Uuid::new_v4().to_string();
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO tasks (id, project_id, title, description, branch) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, project_id, title, description, branch],
        )
        .map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("insert task: {e}"),
            })
        })?;

        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, title, description, status, branch, worktree_path, created_at, updated_at, agent_session_id, agent_type, status_message \
                 FROM tasks WHERE id = ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare get after insert: {e}"),
                })
            })?;

        stmt.query_row(params![id], |row| Self::row_to_task(row))
            .optional()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("get after insert: {e}"),
                })
            })?
            .ok_or_else(|| {
                HerdError::Database(DatabaseError::NotFound {
                    entity: "task".into(),
                    id: id.clone(),
                })
            })
    }

    /// Fetch a task by ID.
    pub fn get_task(&self, id: &str) -> Result<Option<TaskRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, title, description, status, branch, worktree_path, created_at, updated_at, agent_session_id, agent_type, status_message \
                 FROM tasks WHERE id = ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare get_task: {e}"),
                })
            })?;

        stmt.query_row(params![id], |row| Self::row_to_task(row))
            .optional()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("get_task: {e}"),
                })
            })
    }

    /// List tasks, optionally filtered by project_id and/or statuses.
    /// Excludes archived tasks by default.
    pub fn list_tasks(
        &self,
        project_id: Option<&str>,
        statuses: Option<&[&str]>,
    ) -> Result<Vec<TaskRow>, HerdError> {
        let conn = self.conn()?;

        let mut sql = String::from(
            "SELECT id, project_id, title, description, status, branch, worktree_path, created_at, updated_at, agent_session_id, agent_type, status_message FROM tasks WHERE archived = 0",
        );
        let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        if let Some(pid) = project_id {
            sql.push_str(&format!(" AND project_id = ?{}", param_values.len() + 1));
            param_values.push(Box::new(pid.to_string()));
        }

        if let Some(statuses) = statuses {
            if !statuses.is_empty() {
                let placeholders: Vec<String> = statuses
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("?{}", param_values.len() + i + 1))
                    .collect();
                sql.push_str(&format!(" AND status IN ({})", placeholders.join(",")));
                for s in statuses {
                    param_values.push(Box::new(s.to_string()));
                }
            }
        }

        sql.push_str(" ORDER BY created_at DESC");

        let mut stmt = conn.prepare(&sql).map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("prepare list_tasks: {e}"),
            })
        })?;

        let params_refs: Vec<&dyn rusqlite::types::ToSql> =
            param_values.iter().map(|p| p.as_ref()).collect();

        let rows = stmt
            .query_map(params_refs.as_slice(), |row| Self::row_to_task(row))
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_tasks: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_tasks collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    /// Update a task's status.
    pub fn update_task_status(&self, id: &str, status: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute(
                "UPDATE tasks SET status = ?1 WHERE id = ?2",
                params![status, id],
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("update_task_status: {e}"),
                })
            })?;

        Ok(affected > 0)
    }

    /// Set the worktree path for a task.
    pub fn set_task_worktree_path(&self, id: &str, path: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute(
                "UPDATE tasks SET worktree_path = ?1 WHERE id = ?2",
                params![path, id],
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("set_task_worktree_path: {e}"),
                })
            })?;

        Ok(affected > 0)
    }

    /// Set or clear the status message for a task (persisted diagnostic info).
    pub fn set_task_status_message(&self, id: &str, message: Option<&str>) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute(
                "UPDATE tasks SET status_message = ?1 WHERE id = ?2",
                params![message, id],
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("set_task_status_message: {e}"),
                })
            })?;

        Ok(affected > 0)
    }

    /// Full-text search on tasks using FTS5.
    pub fn search_tasks(&self, query: &str, limit: i64) -> Result<Vec<TaskRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT t.id, t.project_id, t.title, t.description, t.status, t.branch, t.worktree_path, t.created_at, t.updated_at, t.agent_session_id, t.agent_type, t.status_message \
                 FROM tasks_fts fts \
                 JOIN tasks t ON t.rowid = fts.rowid \
                 WHERE tasks_fts MATCH ?1 \
                 ORDER BY rank \
                 LIMIT ?2",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare search_tasks: {e}"),
                })
            })?;

        let rows = stmt
            .query_map(params![query, limit], |row| Self::row_to_task(row))
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("search_tasks: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("search_tasks collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    /// Delete a task by ID.
    pub fn delete_task(&self, id: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute("DELETE FROM tasks WHERE id = ?1", params![id])
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("delete_task: {e}"),
                })
            })?;

        Ok(affected > 0)
    }

    /// Archive tasks that have been in terminal states (done/failed/cancelled)
    /// for longer than `days` days.
    pub fn archive_old_tasks(&self, days: i64) -> Result<usize, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute(
                "UPDATE tasks SET archived = 1 \
                 WHERE archived = 0 \
                 AND status IN ('done', 'failed', 'cancelled') \
                 AND updated_at <= datetime('now', ?1)",
                rusqlite::params![format!("-{days} days")],
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("archive_old_tasks: {e}"),
                })
            })?;
        Ok(affected)
    }

    /// List archived tasks (separate from active tasks).
    pub fn list_archived_tasks(&self, limit: i64) -> Result<Vec<TaskRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, title, description, status, branch, worktree_path, created_at, updated_at, agent_session_id, agent_type, status_message \
                 FROM tasks WHERE archived = 1 ORDER BY updated_at DESC LIMIT ?1",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare list_archived_tasks: {e}"),
                })
            })?;

        let rows = stmt
            .query_map(rusqlite::params![limit], |row| Self::row_to_task(row))
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_archived_tasks: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_archived_tasks collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    /// Update the agent session ID for a task (captured from agent output).
    pub fn update_agent_session_id(&self, task_id: &str, session_id: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute(
                "UPDATE tasks SET agent_session_id = ?1 WHERE id = ?2",
                params![session_id, task_id],
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("update_agent_session_id: {e}"),
                })
            })?;
        Ok(affected > 0)
    }

    /// Update the agent type for a task (e.g. "copilot", "claude").
    pub fn update_agent_type(&self, task_id: &str, agent_type: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute(
                "UPDATE tasks SET agent_type = ?1 WHERE id = ?2",
                params![agent_type, task_id],
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("update_agent_type: {e}"),
                })
            })?;
        Ok(affected > 0)
    }

    /// Get the agent session ID for a task.
    pub fn get_agent_session_id(&self, task_id: &str) -> Result<Option<String>, HerdError> {
        let conn = self.conn()?;
        let result: Option<Option<String>> = conn
            .query_row(
                "SELECT agent_session_id FROM tasks WHERE id = ?1",
                params![task_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("get_agent_session_id: {e}"),
                })
            })?;
        Ok(result.flatten())
    }

    /// List tasks that were active when daemon last shut down (for recovery).
    pub fn list_recoverable_tasks(&self) -> Result<Vec<TaskRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, project_id, title, description, status, branch, worktree_path, created_at, updated_at, agent_session_id, agent_type, status_message \
                 FROM tasks WHERE status IN ('active', 'paused') AND archived = 0 ORDER BY updated_at DESC",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare list_recoverable_tasks: {e}"),
                })
            })?;

        let rows = stmt
            .query_map([], |row| Self::row_to_task(row))
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_recoverable_tasks: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_recoverable_tasks collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    fn row_to_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRow> {
        Ok(TaskRow {
            id: row.get(0)?,
            project_id: row.get(1)?,
            title: row.get(2)?,
            description: row.get(3)?,
            status: row.get(4)?,
            branch: row.get(5)?,
            worktree_path: row.get(6)?,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
            agent_session_id: row.get(9)?,
            agent_type: row.get(10)?,
            status_message: row.get(11)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Database {
        let db = Database::in_memory().unwrap();
        db.create_project("test-proj", "/repo/test", "", "", &[], "").unwrap();
        db
    }

    fn project_id(db: &Database) -> String {
        db.list_projects().unwrap()[0].id.clone()
    }

    #[test]
    fn test_create_and_get_task() {
        let db = setup();
        let pid = project_id(&db);
        let t = db
            .create_task(&pid, "Fix bug", "A nasty bug", Some("fix/bug-123"))
            .unwrap();

        assert_eq!(t.title, "Fix bug");
        assert_eq!(t.description, "A nasty bug");
        assert_eq!(t.status, "pending");
        assert_eq!(t.branch.as_deref(), Some("fix/bug-123"));

        let fetched = db.get_task(&t.id).unwrap().unwrap();
        assert_eq!(fetched.id, t.id);
    }

    #[test]
    fn test_list_tasks_filter_by_project() {
        let db = setup();
        let pid = project_id(&db);
        db.create_task(&pid, "Task 1", "", None).unwrap();
        db.create_task(&pid, "Task 2", "", None).unwrap();

        let tasks = db.list_tasks(Some(&pid), None).unwrap();
        assert_eq!(tasks.len(), 2);

        let empty = db.list_tasks(Some("nonexistent"), None).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn test_list_tasks_filter_by_status() {
        let db = setup();
        let pid = project_id(&db);
        let t1 = db.create_task(&pid, "Task 1", "", None).unwrap();
        db.create_task(&pid, "Task 2", "", None).unwrap();
        db.update_task_status(&t1.id, "active").unwrap();

        let active = db.list_tasks(None, Some(&["active"])).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].title, "Task 1");

        let pending = db.list_tasks(None, Some(&["pending"])).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].title, "Task 2");
    }

    #[test]
    fn test_update_task_status() {
        let db = setup();
        let pid = project_id(&db);
        let t = db.create_task(&pid, "My task", "", None).unwrap();

        assert!(db.update_task_status(&t.id, "active").unwrap());
        let fetched = db.get_task(&t.id).unwrap().unwrap();
        assert_eq!(fetched.status, "active");
    }

    #[test]
    fn test_delete_task() {
        let db = setup();
        let pid = project_id(&db);
        let t = db.create_task(&pid, "Temp task", "", None).unwrap();

        assert!(db.delete_task(&t.id).unwrap());
        assert!(db.get_task(&t.id).unwrap().is_none());
    }

    #[test]
    fn test_fts_search() {
        let db = setup();
        let pid = project_id(&db);
        db.create_task(&pid, "Implement authentication", "Add JWT token support", None)
            .unwrap();
        db.create_task(&pid, "Fix CSS layout", "Responsive design issues", None)
            .unwrap();
        db.create_task(&pid, "Auth middleware", "Validate tokens in requests", None)
            .unwrap();

        let results = db.search_tasks("auth*", 10).unwrap();
        assert_eq!(results.len(), 2);

        let results = db.search_tasks("CSS", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Fix CSS layout");

        let results = db.search_tasks("token", 10).unwrap();
        assert!(results.len() >= 1);
    }

    #[test]
    fn test_cascade_delete_project_deletes_tasks() {
        let db = setup();
        let pid = project_id(&db);
        db.create_task(&pid, "Task A", "", None).unwrap();
        db.create_task(&pid, "Task B", "", None).unwrap();

        assert_eq!(db.list_tasks(Some(&pid), None).unwrap().len(), 2);

        db.delete_project(&pid).unwrap();

        // Tasks should be gone
        let all_tasks = db.list_tasks(None, None).unwrap();
        assert!(all_tasks.is_empty());
    }

    #[test]
    fn test_archive_old_tasks() {
        let db = setup();
        let pid = project_id(&db);
        let t1 = db.create_task(&pid, "Done task", "", None).unwrap();
        let t2 = db.create_task(&pid, "Failed task", "", None).unwrap();
        let t3 = db.create_task(&pid, "Active task", "", None).unwrap();

        db.update_task_status(&t1.id, "done").unwrap();
        db.update_task_status(&t2.id, "failed").unwrap();
        db.update_task_status(&t3.id, "active").unwrap();

        // Backdate the done/failed tasks so they qualify for archival.
        // We must drop the trigger temporarily because the tasks_updated
        // trigger would overwrite our manual updated_at change.
        {
            let conn = db.conn().unwrap();
            conn.execute_batch("DROP TRIGGER IF EXISTS tasks_updated").unwrap();
            conn.execute(
                "UPDATE tasks SET updated_at = datetime('now', '-10 days') WHERE id IN (?1, ?2)",
                rusqlite::params![t1.id, t2.id],
            )
            .unwrap();
            conn.execute_batch(
                "CREATE TRIGGER IF NOT EXISTS tasks_updated AFTER UPDATE ON tasks BEGIN \
                 UPDATE tasks SET updated_at = datetime('now') WHERE id = new.id; \
                 END;"
            ).unwrap();
        }

        let archived = db.archive_old_tasks(7).unwrap();
        assert_eq!(archived, 2);

        let archived_list = db.list_archived_tasks(10).unwrap();
        assert_eq!(archived_list.len(), 2);

        // Active tasks not affected
        let active = db.list_tasks(None, None).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].title, "Active task");
    }

    #[test]
    fn test_list_tasks_excludes_archived() {
        let db = setup();
        let pid = project_id(&db);
        let t1 = db.create_task(&pid, "Task 1", "", None).unwrap();
        db.create_task(&pid, "Task 2", "", None).unwrap();

        db.update_task_status(&t1.id, "done").unwrap();

        // Manually archive one task
        {
            let conn = db.conn().unwrap();
            conn.execute(
                "UPDATE tasks SET archived = 1 WHERE id = ?1",
                rusqlite::params![t1.id],
            )
            .unwrap();
        }

        let tasks = db.list_tasks(None, None).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "Task 2");

        // Archived tasks visible through separate method
        let archived = db.list_archived_tasks(10).unwrap();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].title, "Task 1");
    }

    #[test]
    fn test_db_agent_session_crud() {
        let db = setup();
        let pid = project_id(&db);
        let t = db.create_task(&pid, "Session task", "", None).unwrap();

        // Initially no session ID
        assert_eq!(db.get_agent_session_id(&t.id).unwrap(), None);

        // Update session ID
        let updated = db
            .update_agent_session_id(&t.id, "550e8400-e29b-41d4-a716-446655440000")
            .unwrap();
        assert!(updated);

        // Get session ID
        let sid = db.get_agent_session_id(&t.id).unwrap();
        assert_eq!(sid, Some("550e8400-e29b-41d4-a716-446655440000".to_string()));

        // Also visible in TaskRow
        let row = db.get_task(&t.id).unwrap().unwrap();
        assert_eq!(
            row.agent_session_id,
            Some("550e8400-e29b-41d4-a716-446655440000".to_string())
        );

        // Nonexistent task returns false
        let not_found = db.update_agent_session_id("nonexistent", "abc").unwrap();
        assert!(!not_found);
    }

    #[test]
    fn test_list_recoverable_tasks() {
        let db = setup();
        let pid = project_id(&db);

        let t1 = db.create_task(&pid, "Active task", "", None).unwrap();
        let t2 = db.create_task(&pid, "Paused task", "", None).unwrap();
        let t3 = db.create_task(&pid, "Done task", "", None).unwrap();
        let t4 = db.create_task(&pid, "Pending task", "", None).unwrap();

        db.update_task_status(&t1.id, "active").unwrap();
        db.update_task_status(&t2.id, "paused").unwrap();
        db.update_task_status(&t3.id, "done").unwrap();
        // t4 stays pending

        let recoverable = db.list_recoverable_tasks().unwrap();
        assert_eq!(recoverable.len(), 2);
        let ids: Vec<&str> = recoverable.iter().map(|t| t.id.as_str()).collect();
        assert!(ids.contains(&t1.id.as_str()));
        assert!(ids.contains(&t2.id.as_str()));
        assert!(!ids.contains(&t3.id.as_str()));
        assert!(!ids.contains(&t4.id.as_str()));
    }

    #[test]
    fn test_task_row_has_agent_session_id() {
        let db = setup();
        let pid = project_id(&db);
        let t = db.create_task(&pid, "Test task", "", None).unwrap();

        // Default is None
        assert!(t.agent_session_id.is_none());

        // After setting it
        db.update_agent_session_id(&t.id, "test-session-123").unwrap();
        let fetched = db.get_task(&t.id).unwrap().unwrap();
        assert_eq!(fetched.agent_session_id, Some("test-session-123".to_string()));
    }
}
