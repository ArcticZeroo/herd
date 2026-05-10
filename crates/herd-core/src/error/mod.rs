use std::path::PathBuf;

use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum HerdError {
    #[error("configuration error: {0}")]
    Config(#[from] ConfigError),

    #[error("project error: {0}")]
    Project(#[from] ProjectError),

    #[error("worktree error: {0}")]
    Worktree(#[from] WorktreeError),

    #[error("git error: {0}")]
    Git(#[from] GitError),

    #[error("agent error: {0}")]
    Agent(#[from] AgentError),

    #[error("pty error: {0}")]
    Pty(#[from] PtyError),

    #[error("database error: {0}")]
    Database(#[from] DatabaseError),

    #[error("copilot session error: {0}")]
    CopilotSession(#[from] CopilotSessionError),
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("config file not found at {path}")]
    NotFound { path: PathBuf },

    #[error("failed to parse config: {reason}")]
    Parse { reason: String },

    #[error("io error reading config: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid value for {field}: {reason}")]
    Validation { field: String, reason: String },
}

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("project {name:?} not found in registry")]
    NotFound { name: String },

    #[error("project {name:?} already registered")]
    AlreadyExists { name: String },

    #[error("no git_roots available for project {name:?}")]
    NoGitRoots { name: String },

    #[error("git root {path} is not a valid git repository")]
    InvalidGitRoot { path: PathBuf },

    #[error("git root {path} not found on disk")]
    GitRootMissing { path: PathBuf },
}

#[derive(Debug, Error)]
pub enum WorktreeError {
    #[error("worktree {id} not found")]
    NotFound { id: Uuid },

    #[error("failed to create worktree at {path}: {reason}")]
    CreationFailed { path: PathBuf, reason: String },

    #[error("setup command failed in {path}: {reason}")]
    SetupFailed { path: PathBuf, reason: String },

    #[error("worktree {id} is still in use by task {task_id}")]
    InUse { id: Uuid, task_id: Uuid },

    #[error("worktree at {path} has uncommitted changes")]
    DirtyWorktree { path: PathBuf },

    #[error("worktree limit ({limit}) reached for git root {git_root_path}")]
    LimitReached {
        limit: usize,
        git_root_path: PathBuf,
    },
}

#[derive(Debug, Error)]
pub enum GitError {
    #[error("git command `{command}` failed: {stderr}")]
    CommandFailed { command: String, stderr: String },

    #[error("failed to clone {url}: {reason}")]
    CloneFailed { url: String, reason: String },

    #[error("branch {branch:?} does not exist in {repo_path}")]
    BranchNotFound {
        branch: String,
        repo_path: PathBuf,
    },

    #[error("io error during git operation: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("agent process failed to start: {reason}")]
    StartFailed { reason: String },

    #[error("agent process exited with code {code}")]
    Exited { code: i32 },

    #[error("agent command not found: {command}")]
    CommandNotFound { command: String },

    #[error("admin mode required but not available")]
    AdminRequired,
}

#[derive(Debug, Error)]
pub enum PtyError {
    #[error("session {session_id} already has a client attached")]
    AlreadyAttached { session_id: String },

    #[error("session {session_id} not found")]
    SessionNotFound { session_id: String },

    #[error("PTY I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum CopilotSessionError {
    #[error("copilot session-store.db not found")]
    DatabaseNotFound,

    #[error("failed to open session-store.db: {0}")]
    DatabaseOpen(String),

    #[error("query failed: {0}")]
    QueryFailed(String),

    #[error("incompatible schema: {0}")]
    IncompatibleSchema(String),
}

#[derive(Debug, Error)]
pub enum DatabaseError {
    #[error("database connection failed: {reason}")]
    ConnectionFailed { reason: String },

    #[error("query failed: {reason}")]
    QueryFailed { reason: String },

    #[error("record not found: {entity} with id {id}")]
    NotFound { entity: String, id: String },

    #[error("constraint violation: {reason}")]
    ConstraintViolation { reason: String },

    #[error("migration failed: {reason}")]
    MigrationFailed { reason: String },
}

/// Convenience alias used throughout the crate.
pub type Result<T> = std::result::Result<T, HerdError>;
