//! Core daemon struct and lifecycle management.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use directories::ProjectDirs;
use tokio::sync::broadcast;

use herd_core::config::HerdConfig;

use crate::agent::ProcessManager;
use crate::db::Database;
use crate::pid;
use crate::pty::PtyRegistry;
use crate::worktree::cleanup::CleanupManager;
use crate::worktree::merge_detector::MergeDetector;

/// Returns the platform-appropriate data directory for herd.
/// e.g. `~/.local/share/herd` on Linux, `AppData\Roaming\herd` on Windows.
pub fn data_dir() -> PathBuf {
    ProjectDirs::from("", "", "herd")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".herd"))
}

/// The main daemon, owning all subsystems.
pub struct Daemon {
    config: HerdConfig,
    db: Arc<Database>,
    process_manager: Arc<ProcessManager>,
    pty_registry: Arc<PtyRegistry>,
    cleanup_manager: Arc<CleanupManager>,
    shutdown_tx: broadcast::Sender<()>,
}

impl Daemon {
    /// Create a new daemon instance, initializing the database and subsystems.
    pub async fn new(config: HerdConfig) -> Result<Self> {
        let data = data_dir();
        tokio::fs::create_dir_all(&data).await.context("creating data directory")?;

        let db_path = data.join("herd.db");
        let db = Database::new(&db_path)
            .map_err(|e| anyhow::anyhow!("{e}"))
            .context("opening database")?;
        let db = Arc::new(db);

        let pty_registry = Arc::new(PtyRegistry::new());
        let process_manager = Arc::new(ProcessManager::new(Arc::clone(&pty_registry)));

        let (shutdown_tx, _) = broadcast::channel(1);

        let cleanup_manager = Arc::new(CleanupManager::new(Arc::clone(&db)));

        Ok(Self {
            config,
            db,
            process_manager,
            pty_registry,
            cleanup_manager,
            shutdown_tx,
        })
    }

    /// Create a daemon with an in-memory database (for tests).
    #[cfg(test)]
    pub async fn new_in_memory(config: HerdConfig) -> Result<Self> {
        let db = Database::in_memory()
            .map_err(|e| anyhow::anyhow!("{e}"))
            .context("creating in-memory database")?;
        let db = Arc::new(db);

        let pty_registry = Arc::new(PtyRegistry::new());
        let process_manager = Arc::new(ProcessManager::new(Arc::clone(&pty_registry)));

        let (shutdown_tx, _) = broadcast::channel(1);

        let cleanup_manager = Arc::new(CleanupManager::new(Arc::clone(&db)));

        Ok(Self {
            config,
            db,
            process_manager,
            pty_registry,
            cleanup_manager,
            shutdown_tx,
        })
    }

    /// Run the daemon: write PID file, register projects, start gRPC, wait for shutdown.
    pub async fn run(&self, port: u16, log_broadcast: crate::log_broadcast::LogBroadcast) -> Result<()> {
        let data = data_dir();
        let pid_path = data.join("herd.pid");

        // Write PID file
        pid::write_pid_file(&pid_path).context("writing PID file")?;
        tracing::info!("PID file written to {}", pid_path.display());

        // Register configured projects into DB
        self.register_projects();

        // Recover tasks that were active when daemon last shut down
        self.recover_active_tasks().await;

        // Start the merge detector for auto-cleanup
        let merge_detector_handle = self.start_merge_detector();

        // Start gRPC server with shutdown coordination
        let addr: SocketAddr = format!("0.0.0.0:{port}").parse()?;
        tracing::info!("starting gRPC server on {addr}");

        let mut shutdown_rx = self.shutdown_tx.subscribe();

        // Build shared AppState from daemon's subsystems
        let state = Arc::new(crate::grpc::AppState {
            db: Arc::clone(&self.db),
            process_manager: Arc::clone(&self.process_manager),
            pty_registry: Arc::clone(&self.pty_registry),
            config: Arc::new(self.config.clone()),
            start_time: std::time::Instant::now(),
            shutdown_flag: std::sync::atomic::AtomicBool::new(false),
            shutdown_tx: self.shutdown_tx.clone(),
            log_broadcast,
        });

        // Start gRPC server with graceful shutdown support
        let grpc_shutdown_rx = self.shutdown_tx.subscribe();
        let state_clone = Arc::clone(&state);
        let server_handle =
            tokio::spawn(
                async move {
                    crate::grpc::run_server(state_clone, addr, Some(grpc_shutdown_rx)).await
                },
            );

        // Persist detected agent session IDs to the database
        let session_persist_handle = {
            let db = Arc::clone(&self.db);
            let mut rx = self.process_manager.take_session_rx()
                .expect("session_rx already taken");
            tokio::spawn(async move {
                while let Some(evt) = rx.recv().await {
                    tracing::info!(
                        task_id = %evt.task_id,
                        session_id = %evt.session_id,
                        "persisting detected agent session ID"
                    );
                    if let Err(e) = db.update_agent_session_id(&evt.task_id, &evt.session_id) {
                        tracing::warn!(
                            task_id = %evt.task_id,
                            error = %e,
                            "failed to persist agent session ID"
                        );
                    }
                }
            })
        };

        // Watch for agent process exits and update DB task status accordingly
        let process_status_handle = {
            let db = Arc::clone(&self.db);
            let mut status_rx = self.process_manager.subscribe_status();
            tokio::spawn(async move {
                loop {
                    if status_rx.changed().await.is_err() {
                        break; // sender dropped
                    }
                    let (task_id, status) = status_rx.borrow_and_update().clone();
                    if task_id.is_empty() {
                        continue; // initial dummy value
                    }
                    match status {
                        crate::agent::ProcessStatus::Crashed => {
                            tracing::warn!(task_id = %task_id, "agent crashed, marking task failed");
                            db.update_task_status(&task_id, "failed").ok();
                        }
                        crate::agent::ProcessStatus::Exited => {
                            tracing::info!(task_id = %task_id, "agent exited cleanly, marking task paused");
                            db.update_task_status(&task_id, "paused").ok();
                        }
                        _ => {}
                    }
                }
            })
        };

        // Wait for Ctrl+C or broadcast shutdown
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("received Ctrl+C, initiating shutdown");
            }
            _ = shutdown_rx.recv() => {
                tracing::info!("received shutdown signal");
            }
        }

        // Signal shutdown to AppState consumers
        state
            .shutdown_flag
            .store(true, std::sync::atomic::Ordering::SeqCst);

        // Graceful shutdown — send the broadcast so the gRPC server stops
        self.do_shutdown(&pid_path).await?;

        // Stop merge detector
        if let Some(handle) = merge_detector_handle {
            handle.abort();
            let _ = handle.await;
        }

        // Stop session persist task
        session_persist_handle.abort();
        let _ = session_persist_handle.await;

        // Stop process status watcher
        process_status_handle.abort();
        let _ = process_status_handle.await;

        // Wait for the gRPC server to finish (it received shutdown via its own receiver)
        match server_handle.await {
            Ok(Ok(())) => tracing::info!("gRPC server stopped cleanly"),
            Ok(Err(e)) => tracing::warn!("gRPC server error: {e}"),
            Err(e) => tracing::warn!("gRPC server task error: {e}"),
        }

        Ok(())
    }

    /// Send a shutdown signal to the daemon.
    pub async fn shutdown(&self) -> Result<()> {
        let _ = self.shutdown_tx.send(());
        Ok(())
    }

    /// Returns a clone of the shutdown sender for external use.
    pub fn shutdown_sender(&self) -> broadcast::Sender<()> {
        self.shutdown_tx.clone()
    }

    /// Perform the graceful shutdown sequence.
    async fn do_shutdown(&self, pid_path: &std::path::Path) -> Result<()> {
        tracing::info!("shutting down…");

        // Stop all running agents
        let processes = self.process_manager.list_processes();
        for (task_id, _status) in &processes {
            tracing::info!("stopping agent {task_id}");
            if let Err(e) = self.process_manager.stop_agent(task_id, false).await {
                tracing::warn!("error stopping agent {task_id}: {e}");
            }
        }

        // Clean up PID file
        pid::remove_pid_file(pid_path).context("removing PID file")?;
        tracing::info!("shutdown complete");

        Ok(())
    }

    /// Start the merge detector background task if any project has auto_cleanup enabled.
    fn start_merge_detector(&self) -> Option<tokio::task::JoinHandle<()>> {
        let mut configs = HashMap::new();

        for project in &self.config.projects {
            if let Some(resolved) = self.config.resolve_project(&project.name) {
                if resolved.auto_cleanup {
                    // Look up the project ID from the database
                    if let Ok(projects) = self.db.list_projects() {
                        if let Some(db_proj) = projects.iter().find(|p| p.name == project.name) {
                            let git_root_path = project
                                .git_roots
                                .first()
                                .cloned()
                                .or_else(|| project.working_dir.clone())
                                .unwrap_or_else(|| resolved.clone_base_dir.join(&project.name));

                            configs.insert(
                                project.name.clone(),
                                (db_proj.id.clone(), git_root_path, resolved),
                            );
                        }
                    }
                }
            }
        }

        if configs.is_empty() {
            tracing::info!("no projects with auto_cleanup; merge detector not started");
            return None;
        }

        let detector = MergeDetector::new(
            Arc::clone(&self.cleanup_manager),
            Arc::clone(&self.db),
            Duration::from_secs(300), // 5 minutes
        );

        let shutdown_rx = self.shutdown_tx.subscribe();
        Some(detector.start(configs, shutdown_rx))
    }

    /// Register configured projects into the database if they're not already present.
    fn register_projects(&self) {
        for project in &self.config.projects {
            let repo_path = project
                .working_dir
                .as_ref()
                .map(|p| dunce::simplified(p).display().to_string())
                .or_else(|| project.git_roots.first().map(|p| dunce::simplified(p).display().to_string()))
                .unwrap_or_default();

            let git_root_strings: Vec<String> = project
                .git_roots
                .iter()
                .map(|p| dunce::simplified(p).display().to_string())
                .collect();

            match self.db.create_project(
                &project.name,
                &repo_path,
                "",
                project.remote_url.as_deref().unwrap_or(""),
                &git_root_strings,
                project.main_branch.as_deref().unwrap_or("main"),
            ) {
                Ok(row) => {
                    tracing::info!("registered project '{}' (id={})", project.name, row.id);
                }
                Err(e) => {
                    tracing::debug!(
                        "project '{}' may already exist or failed to register: {e}",
                        project.name
                    );
                }
            }
        }
    }

    /// Recover tasks that were active when daemon last shut down.
    /// Marks them as paused with session info preserved so user can resume from the TUI.
    async fn recover_active_tasks(&self) {
        let recoverable = match self.db.list_recoverable_tasks() {
            Ok(tasks) => tasks,
            Err(e) => {
                tracing::warn!("failed to query recoverable tasks: {e}");
                return;
            }
        };

        for task in recoverable {
            let session_id = match self.db.get_agent_session_id(&task.id) {
                Ok(Some(sid)) => sid,
                _ => {
                    tracing::info!(task_id = %task.id, "no session ID for task, marking as paused");
                    if let Err(e) = self.db.update_task_status(&task.id, "paused") {
                        tracing::warn!(task_id = %task.id, error = %e, "failed to mark task as paused");
                    }
                    continue;
                }
            };

            tracing::info!(
                task_id = %task.id,
                session_id = %session_id,
                "recovering task with agent session"
            );

            // Don't auto-spawn — just mark as paused with session info preserved.
            // User can explicitly resume from the TUI.
            if let Err(e) = self.db.update_task_status(&task.id, "paused") {
                tracing::warn!(task_id = %task.id, error = %e, "failed to mark recovered task as paused");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_daemon_creation() {
        let config = HerdConfig::default();
        let daemon = Daemon::new_in_memory(config).await.unwrap();

        // Verify subsystems are initialized
        assert!(daemon.process_manager.list_processes().is_empty());
    }

    #[tokio::test]
    async fn test_shutdown_signal() {
        let config = HerdConfig::default();
        let daemon = Daemon::new_in_memory(config).await.unwrap();

        let mut rx = daemon.shutdown_tx.subscribe();

        // Send shutdown
        daemon.shutdown().await.unwrap();

        // Receiver should get the signal
        let result = rx.recv().await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_daemon_serves_grpc() {
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;

        let config = HerdConfig::default();
        let daemon = Daemon::new_in_memory(config).await.unwrap();

        // Build AppState from the daemon's subsystems
        let (test_shutdown_tx, _) = broadcast::channel(1);
        let state = Arc::new(crate::grpc::AppState {
            db: Arc::clone(&daemon.db),
            process_manager: Arc::clone(&daemon.process_manager),
            pty_registry: Arc::clone(&daemon.pty_registry),
            config: Arc::new(HerdConfig::default()),
            start_time: Instant::now(),
            shutdown_flag: AtomicBool::new(false),
            shutdown_tx: test_shutdown_tx,
            log_broadcast: crate::log_broadcast::LogBroadcast::new(64),
        });

        // Bind to a random port
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener); // free the port for the gRPC server

        let (shutdown_tx, shutdown_rx) = broadcast::channel::<()>(1);
        let state_clone = Arc::clone(&state);
        let server_handle = tokio::spawn(async move {
            crate::grpc::run_server(state_clone, addr, Some(shutdown_rx)).await
        });

        // Give the server a moment to start
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        // Connect and call GetDaemonInfo
        let endpoint = format!("http://{addr}");
        let mut client =
            herd_proto::daemon_service_client::DaemonServiceClient::connect(endpoint)
                .await
                .unwrap();

        let resp = client.get_daemon_info(()).await.unwrap();
        let info = resp.into_inner();
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));

        // Shut down
        let _ = shutdown_tx.send(());
        let result = server_handle.await.unwrap();
        assert!(result.is_ok());
    }
}
