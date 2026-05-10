use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;
use tracing::{info, warn};

use herd_core::config::ResolvedProjectConfig;

use crate::db::Database;
use crate::worktree::cleanup::CleanupManager;

/// Periodic background task that detects merged branches and triggers auto-cleanup.
pub struct MergeDetector {
    cleanup_manager: Arc<CleanupManager>,
    #[allow(dead_code)]
    db: Arc<Database>,
    interval: Duration,
}

impl MergeDetector {
    pub fn new(
        cleanup_manager: Arc<CleanupManager>,
        db: Arc<Database>,
        interval: Duration,
    ) -> Self {
        Self {
            cleanup_manager,
            db,
            interval,
        }
    }

    /// Start the periodic merge detection loop.
    /// Returns a JoinHandle that can be used to await completion.
    pub fn start(
        self,
        configs: HashMap<String, (String, std::path::PathBuf, ResolvedProjectConfig)>,
        mut shutdown: broadcast::Receiver<()>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            info!(
                interval_secs = self.interval.as_secs(),
                "merge detector started"
            );

            loop {
                tokio::select! {
                    _ = tokio::time::sleep(self.interval) => {
                        self.run_cycle(&configs).await;
                    }
                    _ = shutdown.recv() => {
                        info!("merge detector received shutdown signal");
                        break;
                    }
                }
            }

            info!("merge detector stopped");
        })
    }

    /// Run a single detection cycle across all configured projects.
    async fn run_cycle(
        &self,
        configs: &HashMap<String, (String, std::path::PathBuf, ResolvedProjectConfig)>,
    ) {
        for (project_name, (project_id, git_root_path, config)) in configs {
            if !config.auto_cleanup {
                continue;
            }

            info!(project = %project_name, "running merge detection cycle");

            match self
                .cleanup_manager
                .auto_cleanup(project_id, git_root_path, config)
                .await
            {
                Ok(results) => {
                    let cleaned = results.iter().filter(|r| r.success).count();
                    let failed = results.iter().filter(|r| !r.success).count();
                    if cleaned > 0 || failed > 0 {
                        info!(
                            project = %project_name,
                            cleaned,
                            failed,
                            "merge detection cycle complete"
                        );
                    }
                }
                Err(e) => {
                    warn!(
                        project = %project_name,
                        error = %e,
                        "merge detection cycle failed"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_merge_detector_shutdown() {
        let db = Arc::new(Database::in_memory().unwrap());
        let cleanup_mgr = Arc::new(CleanupManager::new(Arc::clone(&db)));

        let detector = MergeDetector::new(
            cleanup_mgr,
            db,
            Duration::from_secs(1),
        );

        let (shutdown_tx, shutdown_rx) = broadcast::channel(1);
        let configs = HashMap::new();
        let handle = detector.start(configs, shutdown_rx);

        // Send shutdown signal
        let _ = shutdown_tx.send(());

        // Should complete promptly
        let result = tokio::time::timeout(Duration::from_secs(5), handle).await;
        assert!(result.is_ok(), "merge detector should shut down within timeout");
    }
}
