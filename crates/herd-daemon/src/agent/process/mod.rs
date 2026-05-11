use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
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

        info!(task_id, cmd = %cmd, cwd = %cwd.display(), "spawning agent");

        // On Windows, spawn through `cmd /c` so that .cmd/.bat shims (e.g. npm
        // global installs) are resolved via PATH. Direct Command::new("copilot")
        // won't find "copilot.cmd".
        #[cfg(windows)]
        let mut child = Command::new("cmd")
            .arg("/c")
            .arg(cmd)
            .args(&full_args)
            .current_dir(&cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to spawn {:?}: {}", cmd, e),
            })?;

        #[cfg(not(windows))]
        let mut child = Command::new(cmd)
            .args(&full_args)
            .current_dir(&cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| AgentError::StartFailed {
                reason: format!("failed to spawn {:?}: {}", cmd, e),
            })?;

        let pid = child.id().ok_or(AgentError::StartFailed {
            reason: "process exited immediately".into(),
        })?;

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

        // Pipe stdout into PtySession and session detector.
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let session_for_stdout = Arc::clone(&pty_session);
        let session_for_stderr = Arc::clone(&pty_session);
        let detector_for_stdout = Arc::clone(&session_detector);
        let session_event_tx = self.session_tx.clone();
        let task_id_for_stdout = task_id.to_string();

        if let Some(mut out) = stdout {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let mut session_notified = false;
                loop {
                    match out.read(&mut buf).await {
                        Ok(0) => break,
                        Ok(n) => {
                            let chunk = &buf[..n];
                            detector_for_stdout.feed(chunk);
                            session_for_stdout.push_output(Bytes::copy_from_slice(chunk));
                            // Persist session ID to DB once detected
                            if !session_notified {
                                if let Some(sid) = detector_for_stdout.session_id() {
                                    let _ = session_event_tx.send(SessionDetected {
                                        task_id: task_id_for_stdout.clone(),
                                        session_id: sid,
                                    });
                                    session_notified = true;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
        }

        if let Some(mut err) = stderr {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    match err.read(&mut buf).await {
                        Ok(0) => break,
                        Ok(n) => {
                            session_for_stderr.push_output(Bytes::copy_from_slice(&buf[..n]));
                        }
                        Err(_) => break,
                    }
                }
            });
        }

        // Drop stdin — prompt is passed via -p args, not stdin.
        drop(child.stdin.take());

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

    fn start_monitor(&self, task_id: String, mut child: tokio::process::Child) {
        let processes = Arc::clone(&self.processes);
        let status_tx = self.status_tx.clone();

        tokio::spawn(async move {
            // Poll for exit using try_wait to avoid potential hangs
            // with piped I/O on Windows.
            let exit_status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                    Err(e) => break Err(e),
                }
            };

            let code = exit_status.ok().and_then(|s| s.code());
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
                    entry.exit_code = code;
                    entry.exited_at = Some(Utc::now());
                }
            }

            let _ = status_tx.send((task_id.clone(), new_status));
            info!(task_id = %task_id, ?code, "agent exited");
        });
    }
}
