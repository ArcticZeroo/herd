use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use herd_core::config::HerdConfig;
use tokio::sync::broadcast;

use crate::agent::ProcessManager;
use crate::db::Database;
use crate::log_broadcast::LogBroadcast;
use crate::pty::PtyRegistry;

/// Shared application state accessible by all gRPC service handlers.
pub struct AppState {
    pub db: Arc<Database>,
    pub process_manager: Arc<ProcessManager>,
    pub pty_registry: Arc<PtyRegistry>,
    pub config: Arc<HerdConfig>,
    pub start_time: Instant,
    pub shutdown_flag: AtomicBool,
    /// Send on this to trigger graceful daemon shutdown.
    pub shutdown_tx: broadcast::Sender<()>,
    pub log_broadcast: LogBroadcast,
}
