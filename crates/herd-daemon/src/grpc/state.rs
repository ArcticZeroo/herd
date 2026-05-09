use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::agent::ProcessManager;
use crate::db::Database;
use crate::pty::PtyRegistry;

/// Shared application state accessible by all gRPC service handlers.
pub struct AppState {
    pub db: Arc<Database>,
    pub process_manager: Arc<ProcessManager>,
    pub pty_registry: Arc<PtyRegistry>,
    pub start_time: Instant,
    pub shutdown_flag: AtomicBool,
}
