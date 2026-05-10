use herd_core::error::{DatabaseError, HerdError};
use rusqlite::params;

use super::Database;

/// A row from the `notes` table.
#[derive(Debug, Clone)]
pub struct NoteRow {
    pub id: String,
    pub task_id: String,
    pub content: String,
    pub created_at: String,
}

impl Database {
    /// Attach a note to a task.
    pub fn add_note(&self, task_id: &str, content: &str) -> Result<NoteRow, HerdError> {
        let id = uuid::Uuid::new_v4().to_string();
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO notes (id, task_id, content) VALUES (?1, ?2, ?3)",
            params![id, task_id, content],
        )
        .map_err(|e| {
            HerdError::Database(DatabaseError::QueryFailed {
                reason: format!("insert note: {e}"),
            })
        })?;

        let row = conn
            .query_row(
                "SELECT id, task_id, content, created_at FROM notes WHERE id = ?1",
                params![id],
                |row| {
                    Ok(NoteRow {
                        id: row.get(0)?,
                        task_id: row.get(1)?,
                        content: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                },
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("get note after insert: {e}"),
                })
            })?;

        Ok(row)
    }

    /// List all notes for a task.
    pub fn list_notes(&self, task_id: &str) -> Result<Vec<NoteRow>, HerdError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, task_id, content, created_at FROM notes WHERE task_id = ?1 ORDER BY created_at ASC",
            )
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("prepare list_notes: {e}"),
                })
            })?;

        let rows = stmt
            .query_map(params![task_id], |row| {
                Ok(NoteRow {
                    id: row.get(0)?,
                    task_id: row.get(1)?,
                    content: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_notes: {e}"),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("list_notes collect: {e}"),
                })
            })?;

        Ok(rows)
    }

    /// Delete a note by ID. Returns true if a note was actually deleted.
    pub fn delete_note(&self, id: &str) -> Result<bool, HerdError> {
        let conn = self.conn()?;
        let affected = conn
            .execute("DELETE FROM notes WHERE id = ?1", params![id])
            .map_err(|e| {
                HerdError::Database(DatabaseError::QueryFailed {
                    reason: format!("delete_note: {e}"),
                })
            })?;
        Ok(affected > 0)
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
    fn test_notes_crud() {
        let db = setup();
        let pid = project_id(&db);
        let task = db.create_task(&pid, "My task", "", None).unwrap();

        // Add notes
        let n1 = db.add_note(&task.id, "First note").unwrap();
        assert_eq!(n1.content, "First note");
        assert_eq!(n1.task_id, task.id);

        let n2 = db.add_note(&task.id, "Second note").unwrap();

        // List notes
        let notes = db.list_notes(&task.id).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].content, "First note");
        assert_eq!(notes[1].content, "Second note");

        // Delete a note
        assert!(db.delete_note(&n1.id).unwrap());
        let notes = db.list_notes(&task.id).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, n2.id);

        // Delete non-existent note
        assert!(!db.delete_note("nonexistent").unwrap());
    }

    #[test]
    fn test_notes_cascade_delete() {
        let db = setup();
        let pid = project_id(&db);
        let task = db.create_task(&pid, "Temp task", "", None).unwrap();

        db.add_note(&task.id, "Note 1").unwrap();
        db.add_note(&task.id, "Note 2").unwrap();
        assert_eq!(db.list_notes(&task.id).unwrap().len(), 2);

        // Delete the task — notes should cascade
        db.delete_task(&task.id).unwrap();
        let notes = db.list_notes(&task.id).unwrap();
        assert!(notes.is_empty());
    }
}
