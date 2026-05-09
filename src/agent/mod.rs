// ─── Agent Management ───────────────────────────────────────────────
//
// The agent subsystem is responsible for starting, monitoring, and
// stopping AI coding agent processes inside worktrees.

pub mod launcher;

pub use launcher::*;
