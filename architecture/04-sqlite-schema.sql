-- herd daemon SQLite schema
-- Uses WAL mode for concurrent readers + single writer.

PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;

-- ─────────────────────────────────────────────
-- Schema versioning
-- ─────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS schema_version (
    version    INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- ─────────────────────────────────────────────
-- Projects
-- ─────────────────────────────────────────────

CREATE TABLE projects (
    id          TEXT PRIMARY KEY,        -- ULID or UUID
    name        TEXT NOT NULL,
    repo_path   TEXT NOT NULL UNIQUE,    -- absolute path to git repo root
    description TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_projects_name ON projects(name);

-- ─────────────────────────────────────────────
-- Tasks
-- ─────────────────────────────────────────────

CREATE TABLE tasks (
    id           TEXT PRIMARY KEY,
    project_id   TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title        TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    status       TEXT NOT NULL DEFAULT 'pending'
                     CHECK (status IN ('pending', 'active', 'paused', 'done', 'failed')),
    branch       TEXT,
    worktree_path TEXT,
    created_at   TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at   TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_tasks_project ON tasks(project_id);
CREATE INDEX idx_tasks_status  ON tasks(status);
CREATE INDEX idx_tasks_updated ON tasks(updated_at);

-- ─────────────────────────────────────────────
-- Agent Sessions (one per task, may be re-created on restart)
-- ─────────────────────────────────────────────

CREATE TABLE agent_sessions (
    id             TEXT PRIMARY KEY,
    task_id        TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    command        TEXT NOT NULL,
    args           TEXT NOT NULL DEFAULT '[]',   -- JSON array
    env            TEXT NOT NULL DEFAULT '{}',   -- JSON object
    pid            INTEGER,
    status         TEXT NOT NULL DEFAULT 'starting'
                       CHECK (status IN ('starting', 'running', 'exited', 'crashed', 'stopped')),
    exit_code      INTEGER,
    restart_count  INTEGER NOT NULL DEFAULT 0,
    restart_policy TEXT NOT NULL DEFAULT '{"strategy":"never"}',  -- JSON
    elevated       INTEGER NOT NULL DEFAULT 0,
    started_at     TEXT NOT NULL DEFAULT (datetime('now')),
    exited_at      TEXT,
    created_at     TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_agent_sessions_task   ON agent_sessions(task_id);
CREATE INDEX idx_agent_sessions_status ON agent_sessions(status);

-- ─────────────────────────────────────────────
-- Agent Configuration (persisted per-task, survives daemon restarts)
-- ─────────────────────────────────────────────

CREATE TABLE agent_configs (
    task_id        TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    command        TEXT NOT NULL,
    args           TEXT NOT NULL DEFAULT '[]',
    env            TEXT NOT NULL DEFAULT '{}',
    restart_policy TEXT NOT NULL DEFAULT '{"strategy":"never"}',
    elevated       INTEGER NOT NULL DEFAULT 0,
    auto_start     INTEGER NOT NULL DEFAULT 0
);

-- ─────────────────────────────────────────────
-- Worktrees
-- ─────────────────────────────────────────────

CREATE TABLE worktrees (
    id          TEXT PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id     TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    path        TEXT NOT NULL UNIQUE,
    branch      TEXT NOT NULL,
    head_commit TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_worktrees_project ON worktrees(project_id);

-- ─────────────────────────────────────────────
-- Full-text search for tasks
-- ─────────────────────────────────────────────

CREATE VIRTUAL TABLE tasks_fts USING fts5(
    title,
    description,
    content='tasks',
    content_rowid='rowid'
);

-- Triggers to keep FTS in sync
CREATE TRIGGER tasks_ai AFTER INSERT ON tasks BEGIN
    INSERT INTO tasks_fts(rowid, title, description)
    VALUES (new.rowid, new.title, new.description);
END;

CREATE TRIGGER tasks_ad AFTER DELETE ON tasks BEGIN
    INSERT INTO tasks_fts(tasks_fts, rowid, title, description)
    VALUES ('delete', old.rowid, old.title, old.description);
END;

CREATE TRIGGER tasks_au AFTER UPDATE ON tasks BEGIN
    INSERT INTO tasks_fts(tasks_fts, rowid, title, description)
    VALUES ('delete', old.rowid, old.title, old.description);
    INSERT INTO tasks_fts(rowid, title, description)
    VALUES (new.rowid, new.title, new.description);
END;

-- ─────────────────────────────────────────────
-- Daemon metadata (singleton row)
-- ─────────────────────────────────────────────

CREATE TABLE daemon_state (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    last_started  TEXT NOT NULL DEFAULT (datetime('now')),
    socket_path   TEXT
);

INSERT INTO daemon_state (id) VALUES (1);

-- ─────────────────────────────────────────────
-- Updated_at triggers
-- ─────────────────────────────────────────────

CREATE TRIGGER projects_updated AFTER UPDATE ON projects BEGIN
    UPDATE projects SET updated_at = datetime('now') WHERE id = new.id;
END;

CREATE TRIGGER tasks_updated AFTER UPDATE ON tasks BEGIN
    UPDATE tasks SET updated_at = datetime('now') WHERE id = new.id;
END;
