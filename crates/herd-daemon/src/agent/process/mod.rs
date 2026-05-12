use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::{AgentError, HerdError};

use crate::agent::session_detect::SessionDetector;
use crate::pty::PtyRegistry;

mod lifecycle;
use lifecycle::{is_process_alive, kill_process, graceful_stop, resolved_config_from_spawn};

#[cfg(test)]
mod tests;

// ─── Types ──────────────────────────────────────────────────────────

/// Status of a managed agent process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStatus {
    Starting,
    Running,
    Exited,
    Crashed,
    Stopped,
}

/// When / whether to restart a process.
#[derive(Debug, Clone)]
pub struct RestartPolicy {
    pub strategy: RestartStrategy,
    pub max_retries: u32,
    pub backoff_ms: u32,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            strategy: RestartStrategy::Never,
            max_retries: 3,
            backoff_ms: 1000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartStrategy {
    Never,
    OnCrash,
    Always,
}

/// Bookkeeping for a single spawned agent.
#[derive(Debug, Clone)]
pub struct ManagedProcess {
    pub task_id: String,
    pub pid: u32,
    pub status: ProcessStatus,
    pub restart_policy: RestartPolicy,
    pub restart_count: u32,
    pub started_at: DateTime<Utc>,
    pub exited_at: Option<DateTime<Utc>>,
    pub exit_code: Option<i32>,
    pub agent_session_id: Option<String>,
    pub session_detector: Arc<SessionDetector>,
}

/// Internal data needed to respawn a process with the same config.
#[derive(Clone, Debug)]
pub(super) struct SpawnConfig {
    pub(super) agent_command: Vec<String>,
    pub(super) working_dir: Option<PathBuf>,
    pub(super) worktree_path: PathBuf,
    pub(super) initial_prompt: Option<String>,
    pub(super) resume_session_id: Option<String>,
    pub(super) resume_args: Vec<String>,
    pub(super) agent_type: Option<String>,
    pub(super) session_id_pattern: Option<String>,
}

// ─── ProcessManager ─────────────────────────────────────────────────

/// Emitted when the SessionDetector finds a session ID in agent output.
#[derive(Debug, Clone)]
pub struct SessionDetected {
    pub task_id: String,
    pub session_id: String,
}

/// Manages agent process lifecycles.
pub struct ProcessManager {
    processes: Arc<DashMap<String, ManagedProcess>>,
    spawn_configs: DashMap<String, SpawnConfig>,
    pty_registry: Arc<PtyRegistry>,
    status_tx: watch::Sender<(String, ProcessStatus)>,
    status_rx: watch::Receiver<(String, ProcessStatus)>,
    session_tx: mpsc::UnboundedSender<SessionDetected>,
    session_rx: std::sync::Mutex<Option<mpsc::UnboundedReceiver<SessionDetected>>>,
}

impl ProcessManager {
    pub fn new(pty_registry: Arc<PtyRegistry>) -> Self {
        let (status_tx, status_rx) =
            watch::channel((String::new(), ProcessStatus::Starting));
        let (session_tx, session_rx) = mpsc::unbounded_channel();
        Self {
            processes: Arc::new(DashMap::new()),
            spawn_configs: DashMap::new(),
            pty_registry,
            status_tx,
            status_rx,
            session_tx,
            session_rx: std::sync::Mutex::new(Some(session_rx)),
        }
    }

    /// Subscribe to process status changes.
    pub fn subscribe_status(&self) -> watch::Receiver<(String, ProcessStatus)> {
        self.status_rx.clone()
    }

    /// Take the session-detected receiver. Can only be called once.
    pub fn take_session_rx(&self) -> Option<mpsc::UnboundedReceiver<SessionDetected>> {
        self.session_rx.lock().ok()?.take()
    }

    /// Spawn an agent process, register it, and start monitoring.
    pub async fn spawn_agent(
        &self,
        task_id: &str,
        config: &ResolvedProjectConfig,
        worktree_path: &Path,
        initial_prompt: Option<&str>,
        resume_session_id: Option<&str>,
    ) -> Result<ManagedProcess, HerdError> {
        let cmd = config
            .agent_command
            .first()
            .ok_or(AgentError::CommandNotFound {
                command: "<empty>".into(),
            })?;

        let args = &config.agent_command[1..];

        let cwd = match &config.working_dir {
            Some(rel) => worktree_path.join(rel),
            None => worktree_path.to_path_buf(),
        };

        // Build the full argument list, appending resume args if resuming
        let mut full_args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        if let Some(session_id) = resume_session_id {
            let resume_args = config.resume_args.clone()
                .unwrap_or_else(|| vec!["--resume".to_string()]);
            full_args.extend(resume_args);
            full_args.push(session_id.to_string());
        } else if let Some(prompt) = initial_prompt {
            // Pass the initial prompt via -p flag (copilot CLI needs this
            // in non-interactive mode; stdin alone doesn't work).
            if !prompt.is_empty() {
                full_args.push("-i".to_string());
                full_args.push(prompt.to_string());
            }
        }

        info!(task_id, cmd = %cmd, cwd = %cwd.display(), args = ?full_args, "spawning agent");

        // Use a real PTY so the agent process sees an interactive terminal.
        // This is required for tools like copilot CLI that check isatty().
        let pty_system = native_pty_system();
        info!(task_id, "opening PTY");
        let pty_pair = pty_system
            .openpty(PtySize {
                rows: 24,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to open PTY: {e}"),
            })?;
        info!(task_id, "PTY opened successfully");

        // Build the command via portable-pty's CommandBuilder.
        // On Windows, wrap in `cmd /c` so .cmd shims resolve via PATH.
        #[cfg(windows)]
        let pty_cmd = {
            let mut c = CommandBuilder::new("cmd");
            c.arg("/c");
            c.arg(cmd);
            for a in &full_args {
                c.arg(a);
            }
            c.cwd(&cwd);
            // Ensure truecolor support is advertised through ConPTY
            c.env("COLORTERM", "truecolor");
            c
        };

        #[cfg(not(windows))]
        let pty_cmd = {
            let mut c = CommandBuilder::new(cmd);
            for a in &full_args {
                c.arg(a);
            }
            c.cwd(&cwd);
            c.env("COLORTERM", "truecolor");
            c
        };

        info!(task_id, "spawning child process");
        let child = pty_pair
            .slave
            .spawn_command(pty_cmd)
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to spawn {:?}: {e}", cmd),
            })?;

        let pid = child.process_id().ok_or(AgentError::StartFailed {
            reason: "process exited immediately".into(),
        })?;
        info!(task_id, pid, "child process created");

        // Get the PTY master reader for output streaming
        info!(task_id, "cloning PTY reader");
        let pty_master_reader = pty_pair
            .master
            .try_clone_reader()
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to clone PTY reader: {e}"),
            })?;
        info!(task_id, "PTY reader cloned");

        // Get the PTY master writer for stdin forwarding
        info!(task_id, "taking PTY writer");
        let pty_master_writer = pty_pair
            .master
            .take_writer()
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to take PTY writer: {e}"),
            })?;
        info!(task_id, "PTY writer taken");

        // Drop slave side - child already has it
        drop(pty_pair.slave);
        info!(task_id, "PTY slave dropped");

        // Create a session detector configured for this agent type
        let session_detector = Arc::new(SessionDetector::for_agent_type(
            config.agent_type.as_deref(),
            config.session_id_pattern.as_deref(),
        ));
        if let Some(sid) = resume_session_id {
            session_detector.set_session_id(sid.to_string());
        }

        // Create a PTY session in the registry for this task.
        let pty_session = self.pty_registry.create_session(task_id.to_string(), 8192);
        info!(task_id, "PTY session created in registry");

        // Store master writer + handle for stdin forwarding and resize.
        self.pty_registry.set_master(task_id, pty_pair.master, pty_master_writer);
        info!(task_id, "PTY master stored in registry");

        // Pipe PTY master output into PtySession and session detector.
        // portable-pty uses synchronous I/O, so read in a blocking thread.
        let session_for_pty = Arc::clone(&pty_session);
        let detector_for_pty = Arc::clone(&session_detector);
        let session_event_tx = self.session_tx.clone();
        let task_id_for_pty = task_id.to_string();
        // Grab a reference to the writer so the read loop can respond to
        // ConPTY DSR queries (e.g. \x1b[6n cursor position request).
        let pty_writer_for_loop = self.pty_registry.get_writer(task_id);

        info!(task_id, "spawning PTY read loop thread");
        tokio::task::spawn_blocking(move || {
            use std::io::{Read, Write};
            tracing::info!(task_id = %task_id_for_pty, "PTY read loop started on blocking thread");
            let mut reader = pty_master_reader;
            let mut buf = [0u8; 4096];
            let mut session_notified = false;
            let mut total_bytes = 0usize;
            let mut chunk_count = 0usize;
            loop {
                tracing::debug!(task_id = %task_id_for_pty, chunk_count, "PTY read: calling reader.read()");
                match reader.read(&mut buf) {
                    Ok(0) => {
                        tracing::info!(task_id = %task_id_for_pty, total_bytes, chunk_count, "PTY read EOF (0 bytes)");
                        break;
                    }
                    Ok(n) => {
                        total_bytes += n;
                        chunk_count += 1;
                        // Log first 10 chunks always, then every 50th
                        if chunk_count <= 10 || chunk_count % 50 == 0 {
                            let preview = String::from_utf8_lossy(&buf[..n.min(120)]);
                            tracing::info!(
                                task_id = %task_id_for_pty,
                                chunk = chunk_count,
                                bytes = n,
                                total_bytes,
                                preview = %preview,
                                "PTY read chunk"
                            );
                        }
                        let chunk = &buf[..n];

                        // ConPTY sends DSR (Device Status Report) queries that
                        // require a response before it will emit more output.
                        // Detect \x1b[6n (cursor position query) and respond
                        // with \x1b[1;1R (cursor at row 1, col 1).
                        if let Some(ref writer_arc) = pty_writer_for_loop {
                            if chunk.windows(4).any(|w| w == b"\x1b[6n") {
                                tracing::info!(task_id = %task_id_for_pty, "DSR query detected, sending cursor position response");
                                if let Ok(mut w) = writer_arc.lock() {
                                    if let Err(e) = w.write_all(b"\x1b[1;1R") {
                                        tracing::warn!(task_id = %task_id_for_pty, error = %e, "failed to write DSR response");
                                    } else if let Err(e) = w.flush() {
                                        tracing::warn!(task_id = %task_id_for_pty, error = %e, "failed to flush DSR response");
                                    }
                                }
                            }
                        }

                        detector_for_pty.feed(chunk);
                        let subscriber_count = session_for_pty.push_output(Bytes::copy_from_slice(chunk));
                        if chunk_count <= 10 {
                            tracing::debug!(
                                task_id = %task_id_for_pty,
                                chunk = chunk_count,
                                subscriber_count,
                                "PTY output pushed to session"
                            );
                        }
                        if !session_notified {
                            if let Some(sid) = detector_for_pty.session_id() {
                                tracing::info!(task_id = %task_id_for_pty, session_id = %sid, "agent session ID detected");
                                let _ = session_event_tx.send(SessionDetected {
                                    task_id: task_id_for_pty.clone(),
                                    session_id: sid,
                                });
                                session_notified = true;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::info!(task_id = %task_id_for_pty, total_bytes, chunk_count, error = %e, "PTY read error");
                        break;
                    }
                }
            }
            tracing::info!(task_id = %task_id_for_pty, total_bytes, chunk_count, "PTY read loop exiting");
        });

        let managed = ManagedProcess {
            task_id: task_id.to_string(),
            pid,
            status: ProcessStatus::Running,
            restart_policy: RestartPolicy::default(),
            restart_count: 0,
            started_at: Utc::now(),
            exited_at: None,
            exit_code: None,
            agent_session_id: resume_session_id.map(|s| s.to_string()),
            session_detector: Arc::clone(&session_detector),
        };

        self.processes.insert(task_id.to_string(), managed.clone());
        self.spawn_configs.insert(
            task_id.to_string(),
            SpawnConfig {
                agent_command: config.agent_command.clone(),
                working_dir: config.working_dir.clone(),
                worktree_path: worktree_path.to_path_buf(),
                initial_prompt: initial_prompt.map(|s| s.to_string()),
                resume_session_id: resume_session_id.map(|s| s.to_string()),
                resume_args: config.resume_args.clone().unwrap_or_default(),
                agent_type: config.agent_type.clone(),
                session_id_pattern: config.session_id_pattern.clone(),
            },
        );

        let _ = self.status_tx.send((task_id.to_string(), ProcessStatus::Running));

        // Start background monitoring task.
        self.start_monitor(task_id.to_string(), child);

        info!(task_id, pid, "agent spawned");
        Ok(managed)
    }

    /// Stop an agent process.
    pub async fn stop_agent(&self, task_id: &str, force: bool) -> Result<(), HerdError> {
        let pid = {
            let entry = self.processes.get(task_id).ok_or(AgentError::StartFailed {
                reason: format!("no process found for task {task_id}"),
            })?;
            entry.pid
        };

        info!(task_id, pid, force, "stopping agent");

        // Close the ConPTY first — on Windows this signals the process to exit.
        self.pty_registry.remove_session(task_id);

        if force {
            kill_process(pid).await;
        } else {
            // Graceful: try taskkill without /F, wait 5s, then force.
            let graceful = graceful_stop(pid).await;
            if !graceful {
                warn!(task_id, pid, "graceful stop failed, force killing");
                kill_process(pid).await;
            }
        }

        // Update status.
        if let Some(mut entry) = self.processes.get_mut(task_id) {
            entry.status = ProcessStatus::Stopped;
            entry.exited_at = Some(Utc::now());
        }

        let _ = self.status_tx.send((task_id.to_string(), ProcessStatus::Stopped));
        Ok(())
    }

    /// Restart an agent (stop + respawn with same config, fresh session).
    pub async fn restart_agent(&self, task_id: &str) -> Result<ManagedProcess, HerdError> {
        let spawn_cfg = self
            .spawn_configs
            .get(task_id)
            .map(|e| e.value().clone())
            .ok_or(AgentError::StartFailed {
                reason: format!("no spawn config for task {task_id}"),
            })?;

        let restart_count = self
            .processes
            .get(task_id)
            .map(|e| e.restart_count)
            .unwrap_or(0);

        // Stop if still running.
        if let Some(entry) = self.processes.get(task_id) {
            if entry.status == ProcessStatus::Running {
                drop(entry);
                self.stop_agent(task_id, true).await?;
            }
        }

        // Remove PTY session so we can re-create it.
        self.pty_registry.remove_session(task_id);

        // Build a temporary ResolvedProjectConfig for respawn.
        let config = resolved_config_from_spawn(&spawn_cfg);

        // Fresh restart — no session resumption
        let mut managed = self
            .spawn_agent(
                task_id,
                &config,
                &spawn_cfg.worktree_path,
                spawn_cfg.initial_prompt.as_deref(),
                None,
            )
            .await?;

        managed.restart_count = restart_count + 1;
        if let Some(mut entry) = self.processes.get_mut(task_id) {
            entry.restart_count = managed.restart_count;
        }

        Ok(managed)
    }

    /// Resume an agent with its previous session ID.
    /// Different from restart_agent() which starts fresh.
    pub async fn resume_agent(&self, task_id: &str) -> Result<ManagedProcess, HerdError> {
        let spawn_cfg = self
            .spawn_configs
            .get(task_id)
            .map(|e| e.value().clone())
            .ok_or(AgentError::StartFailed {
                reason: format!("no spawn config for task {task_id}"),
            })?;

        let session_id = spawn_cfg.resume_session_id.clone()
            .or_else(|| {
                // Try to get from the current process's detector
                self.processes.get(task_id)
                    .and_then(|p| p.session_detector.session_id())
            });

        // Stop if still running.
        if let Some(entry) = self.processes.get(task_id) {
            if entry.status == ProcessStatus::Running {
                drop(entry);
                self.stop_agent(task_id, true).await?;
            }
        }

        self.pty_registry.remove_session(task_id);

        let config = resolved_config_from_spawn(&spawn_cfg);

        self.spawn_agent(
            task_id,
            &config,
            &spawn_cfg.worktree_path,
            None,
            session_id.as_deref(),
        )
        .await
    }

    /// Get the current status of a tracked process.
    pub fn get_status(&self, task_id: &str) -> Option<ProcessStatus> {
        self.processes.get(task_id).map(|e| e.status)
    }

    /// List all tracked processes.
    pub fn list_processes(&self) -> Vec<(String, ProcessStatus)> {
        self.processes
            .iter()
            .map(|e| (e.key().clone(), e.value().status))
            .collect()
    }

    /// Mark processes that are no longer actually running.
    pub fn cleanup_stale(&self) {
        for mut entry in self.processes.iter_mut() {
            if entry.status == ProcessStatus::Running {
                let alive = is_process_alive(entry.pid);
                if !alive {
                    info!(task_id = %entry.task_id, pid = entry.pid, "marking stale process");
                    entry.status = if entry.exit_code.is_some_and(|c| c != 0) {
                        ProcessStatus::Crashed
                    } else {
                        ProcessStatus::Exited
                    };
                    entry.exited_at = Some(Utc::now());
                }
            }
        }
    }

    // ── internal ────────────────────────────────────────────────────

    fn start_monitor(&self, task_id: String, mut child: Box<dyn portable_pty::Child + Send>) {
        let processes = Arc::clone(&self.processes);
        let status_tx = self.status_tx.clone();

        // portable-pty child uses synchronous wait, so run in a blocking thread
        tokio::task::spawn_blocking(move || {
            // Wait for the child to exit
            let exit_status = child.wait();

            let code = exit_status.ok().map(|s| s.exit_code());
            let crashed = code.is_some_and(|c| c != 0);

            let new_status = if crashed {
                ProcessStatus::Crashed
            } else {
                ProcessStatus::Exited
            };

            if let Some(mut entry) = processes.get_mut(&task_id) {
                // Don't overwrite a Stopped status set by explicit stop_agent.
                if entry.status != ProcessStatus::Stopped {
                    entry.status = new_status;
                    entry.exit_code = code.map(|c| c as i32);
                    entry.exited_at = Some(Utc::now());
                }
            }

            let _ = status_tx.send((task_id.clone(), new_status));
            info!(task_id = %task_id, ?code, "agent exited");
        });
    }
}
