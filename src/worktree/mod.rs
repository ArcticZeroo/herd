// ─── Worktree Lifecycle ─────────────────────────────────────────────
//
// Responsible for:
//   • Picking the best checkout for a new worktree
//   • Creating git worktrees
//   • Running setup commands
//   • Cleaning up worktrees
//   • Auto-cloning repos that don't exist locally

pub mod git;
pub mod manager;
pub mod selector;

pub use manager::*;
pub use selector::*;
