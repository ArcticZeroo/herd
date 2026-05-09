// ─── Project Registry ───────────────────────────────────────────────
//
// The registry is the authoritative in-memory store of all projects,
// checkouts, worktrees, and tasks.  It is loaded from
// `~/.config/herd/state.json` on startup and flushed on every
// mutation.
//
// The registry is *not* thread-safe on its own — the daemon wraps it
// in `Arc<Mutex<Registry>>` (or `Arc<RwLock<..>>` if read contention
// becomes an issue).

pub mod registry;

pub use registry::*;
