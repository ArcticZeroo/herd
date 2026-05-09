// ─── Data Model ─────────────────────────────────────────────────────
//
// Core domain types for the worktree & project management subsystem.
// Every struct here is a *plain data object* — no I/O, no side effects.
// Business logic lives in the service layer (project::registry,
// worktree::manager, agent::launcher).
//
// Persistence:  the daemon serialises the registry to
// `~/.config/herd/state.json` on mutation and reloads on startup.
// TOML is used only for user-facing *configuration*; runtime state is
// JSON so we can round-trip enums, UUIDs, and timestamps cleanly.

pub mod checkout;
pub mod project;
pub mod task;
pub mod worktree;

pub use checkout::*;
pub use project::*;
pub use task::*;
pub use worktree::*;
