use std::path::PathBuf;

use thiserror::Error;
use uuid::Uuid;

// ─── Top-level error type ───────────────────────────────────────────
//
// Every fallible public API in the subsystem returns `Result<T, HerdError>`.
// Variants are grouped by subsystem so callers can match at the granularity
// they care about (e.g. retry on Git failures, abort on config parse errors).

#[derive(Debug, Error)]
pub enum HerdError {
    // ── Configuration ───────────────────────────────────────────────
    #[error("configuration error: {0}")]
    Config(#[from] ConfigError),

    // ── Project registry ────────────────────────────────────────────
    #[error("project error: {0}")]
    Project(#[from] ProjectError),

    // ── Worktree lifecycle ──────────────────────────────────────────
    #[error("worktree error: {0}")]
    Worktree(#[from] WorktreeError),

    // ── Git operations ──────────────────────────────────────────────
    #[error("git error: {0}")]
    Git(#[from] GitError),

    // ── Agent management ────────────────────────────────────────────
    #[error("agent error: {0}")]
    Agent(#[from] AgentError),
}

// ─── Config errors ──────────────────────────────────────────────────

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

// ─── Project errors ─────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("project {name:?} not found in registry")]
    NotFound { name: String },

    #[error("project {name:?} already registered")]
    AlreadyExists { name: String },

    #[error("no checkouts available for project {name:?}")]
    NoCheckouts { name: String },

    #[error("checkout {path} is not a valid git repository")]
    InvalidCheckout { path: PathBuf },

    #[error("checkout {path} not found on disk")]
    CheckoutMissing { path: PathBuf },
}

// ─── Worktree errors ────────────────────────────────────────────────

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

    #[error("worktree limit ({limit}) reached for checkout {checkout_path}")]
    LimitReached {
        limit: usize,
        checkout_path: PathBuf,
    },
}

// ─── Git errors ─────────────────────────────────────────────────────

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

// ─── Agent errors ───────────────────────────────────────────────────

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

/// Convenience alias used throughout the crate.
pub type Result<T> = std::result::Result<T, HerdError>;
