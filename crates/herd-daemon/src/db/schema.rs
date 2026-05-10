use herd_core::error::{DatabaseError, HerdError};
use rusqlite::Connection;

/// All SQL statements to initialize the database schema.
const SCHEMA_SQL: &str = r#"
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;

CREATE TABLE IF NOT EXISTS schema_version (
    version    INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS projects (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    repo_path   TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_projects_name ON projects(name);

CREATE TABLE IF NOT EXISTS tasks (
    id           TEXT PRIMARY KEY,
    project_id   TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title        TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    status       TEXT NOT NULL DEFAULT 'pending'
                     CHECK (status IN ('pending', 'active', 'paused', 'done', 'failed')),
    branch       TEXT,
    worktree_path TEXT,
    status_message TEXT,
    created_at   TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at   TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_tasks_project ON tasks(project_id);
CREATE INDEX IF NOT EXISTS idx_tasks_status  ON tasks(status);
CREATE INDEX IF NOT EXISTS idx_tasks_updated ON tasks(updated_at);

CREATE TABLE IF NOT EXISTS agent_sessions (
    id             TEXT PRIMARY KEY,
    task_id        TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    command        TEXT NOT NULL,
    args           TEXT NOT NULL DEFAULT '[]',
    env            TEXT NOT NULL DEFAULT '{}',
    pid            INTEGER,
    status         TEXT NOT NULL DEFAULT 'starting'
                       CHECK (status IN ('starting', 'running', 'exited', 'crashed', 'stopped')),
    exit_code      INTEGER,
    restart_count  INTEGER NOT NULL DEFAULT 0,
    restart_policy TEXT NOT NULL DEFAULT '{"strategy":"never"}',
    elevated       INTEGER NOT NULL DEFAULT 0,
    started_at     TEXT NOT NULL DEFAULT (datetime('now')),
    exited_at      TEXT,
    created_at     TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_agent_sessions_task   ON agent_sessions(task_id);
CREATE INDEX IF NOT EXISTS idx_agent_sessions_status ON agent_sessions(status);

CREATE TABLE IF NOT EXISTS agent_configs (
    task_id        TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    command        TEXT NOT NULL,
    args           TEXT NOT NULL DEFAULT '[]',
    env            TEXT NOT NULL DEFAULT '{}',
    restart_policy TEXT NOT NULL DEFAULT '{"strategy":"never"}',
    elevated       INTEGER NOT NULL DEFAULT 0,
    auto_start     INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS worktrees (
    id          TEXT PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id     TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    path        TEXT NOT NULL UNIQUE,
    branch      TEXT NOT NULL,
    head_commit TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_worktrees_project ON worktrees(project_id);

CREATE TABLE IF NOT EXISTS daemon_state (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    last_started  TEXT NOT NULL DEFAULT (datetime('now')),
    socket_path   TEXT
);

INSERT OR IGNORE INTO daemon_state (id) VALUES (1);
"#;

/// FTS5 and triggers must be created separately (can't use IF NOT EXISTS for virtual tables).
const FTS_SQL: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS tasks_fts USING fts5(
    title,
    description,
    content='tasks',
    content_rowid='rowid'
);
"#;

const TRIGGERS_SQL: &[&str] = &[
    "CREATE TRIGGER IF NOT EXISTS tasks_ai AFTER INSERT ON tasks BEGIN
        INSERT INTO tasks_fts(rowid, title, description)
        VALUES (new.rowid, new.title, new.description);
    END;",
    "CREATE TRIGGER IF NOT EXISTS tasks_ad AFTER DELETE ON tasks BEGIN
        INSERT INTO tasks_fts(tasks_fts, rowid, title, description)
        VALUES ('delete', old.rowid, old.title, old.description);
    END;",
    "CREATE TRIGGER IF NOT EXISTS tasks_au AFTER UPDATE ON tasks BEGIN
        INSERT INTO tasks_fts(tasks_fts, rowid, title, description)
        VALUES ('delete', old.rowid, old.title, old.description);
        INSERT INTO tasks_fts(rowid, title, description)
        VALUES (new.rowid, new.title, new.description);
    END;",
    "CREATE TRIGGER IF NOT EXISTS projects_updated AFTER UPDATE ON projects BEGIN
        UPDATE projects SET updated_at = datetime('now') WHERE id = new.id;
    END;",
    "CREATE TRIGGER IF NOT EXISTS tasks_updated AFTER UPDATE ON tasks BEGIN
        UPDATE tasks SET updated_at = datetime('now') WHERE id = new.id;
    END;",
];

/// Initialize the full schema on the given connection.
pub fn init_schema(conn: &Connection) -> Result<(), HerdError> {
    conn.execute_batch(SCHEMA_SQL).map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("schema init failed: {e}"),
        })
    })?;

    conn.execute_batch(FTS_SQL).map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("FTS init failed: {e}"),
        })
    })?;

    for trigger in TRIGGERS_SQL {
        conn.execute_batch(trigger).map_err(|e| {
            HerdError::Database(DatabaseError::MigrationFailed {
                reason: format!("trigger init failed: {e}"),
            })
        })?;
    }

    // Record schema version
    conn.execute(
        "INSERT OR IGNORE INTO schema_version (version) VALUES (?1)",
        [1],
    )
    .map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("version insert failed: {e}"),
        })
    })?;

    // Run migrations
    run_migrations(conn)?;

    Ok(())
}

/// Run incremental migrations based on current schema version.
fn run_migrations(conn: &Connection) -> Result<(), HerdError> {
    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_version",
            [],
            |row| row.get(0),
        )
        .map_err(|e| {
            HerdError::Database(DatabaseError::MigrationFailed {
                reason: format!("query schema version: {e}"),
            })
        })?;

    if current_version < 2 {
        migrate_v2(conn)?;
    }

    if current_version < 3 {
        migrate_v3(conn)?;
    }

    if current_version < 4 {
        migrate_v4(conn)?;
    }

    if current_version < 5 {
        migrate_v5(conn)?;
    }

    if current_version < 6 {
        migrate_v6(conn)?;
    }

    Ok(())
}

/// Migration v2: add archived column to tasks, notes table.
fn migrate_v2(conn: &Connection) -> Result<(), HerdError> {
    const V2_SQL: &str = r#"
        ALTER TABLE tasks ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
        CREATE INDEX IF NOT EXISTS idx_tasks_archived ON tasks(archived);

        CREATE TABLE IF NOT EXISTS notes (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
            content TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_notes_task ON notes(task_id);
    "#;

    conn.execute_batch(V2_SQL).map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v2 migration failed: {e}"),
        })
    })?;

    conn.execute(
        "INSERT OR IGNORE INTO schema_version (version) VALUES (?1)",
        [2],
    )
    .map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v2 version insert failed: {e}"),
        })
    })?;

    Ok(())
}

/// Migration v3: add agent_session_id column to tasks.
fn migrate_v3(conn: &Connection) -> Result<(), HerdError> {
    conn.execute_batch("ALTER TABLE tasks ADD COLUMN agent_session_id TEXT;")
        .map_err(|e| {
            HerdError::Database(DatabaseError::MigrationFailed {
                reason: format!("v3 migration failed: {e}"),
            })
        })?;

    conn.execute(
        "INSERT OR IGNORE INTO schema_version (version) VALUES (?1)",
        [3],
    )
    .map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v3 version insert failed: {e}"),
        })
    })?;

    Ok(())
}

/// Migration v4: add agent_type column to tasks.
fn migrate_v4(conn: &Connection) -> Result<(), HerdError> {
    conn.execute_batch("ALTER TABLE tasks ADD COLUMN agent_type TEXT;")
        .map_err(|e| {
            HerdError::Database(DatabaseError::MigrationFailed {
                reason: format!("v4 migration failed: {e}"),
            })
        })?;

    conn.execute(
        "INSERT OR IGNORE INTO schema_version (version) VALUES (?1)",
        [4],
    )
    .map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v4 version insert failed: {e}"),
        })
    })?;

    Ok(())
}

/// Migration v5: add remote_url, git_roots, main_branch columns to projects.
fn migrate_v5(conn: &Connection) -> Result<(), HerdError> {
    const V5_SQL: &str = r#"
        ALTER TABLE projects ADD COLUMN remote_url TEXT NOT NULL DEFAULT '';
        ALTER TABLE projects ADD COLUMN git_roots TEXT NOT NULL DEFAULT '[]';
        ALTER TABLE projects ADD COLUMN main_branch TEXT NOT NULL DEFAULT 'main';
    "#;

    conn.execute_batch(V5_SQL).map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v5 migration failed: {e}"),
        })
    })?;

    conn.execute(
        "INSERT OR IGNORE INTO schema_version (version) VALUES (?1)",
        [5],
    )
    .map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v5 version insert failed: {e}"),
        })
    })?;

    Ok(())
}

/// Migration v6: add status_message column to tasks for persisted diagnostics.
fn migrate_v6(conn: &Connection) -> Result<(), HerdError> {
    // Check if column already exists (e.g. fresh DB with it in CREATE TABLE)
    let has_column: bool = conn
        .prepare("SELECT status_message FROM tasks LIMIT 0")
        .is_ok();

    if !has_column {
        conn.execute_batch("ALTER TABLE tasks ADD COLUMN status_message TEXT;")
            .map_err(|e| {
                HerdError::Database(DatabaseError::MigrationFailed {
                    reason: format!("v6 migration failed: {e}"),
                })
            })?;
    }

    conn.execute(
        "INSERT OR IGNORE INTO schema_version (version) VALUES (?1)",
        [6],
    )
    .map_err(|e| {
        HerdError::Database(DatabaseError::MigrationFailed {
            reason: format!("v6 version insert failed: {e}"),
        })
    })?;

    Ok(())
}
