use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::watch;
use tracing::{info, warn};

use herd_core::config::ResolvedProjectConfig;
use herd_core::error::{AgentError, HerdError};

use crate::agent::session_detect::SessionDetector;
use crate::pty::PtyRegistry;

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
struct SpawnConfig {
    agent_command: Vec<String>,
    working_dir: Option<PathBuf>,
    worktree_path: PathBuf,
    initial_prompt: Option<String>,
    resume_session_id: Option<String>,
    resume_args: Vec<String>,
}

// ─── ProcessManager ─────────────────────────────────────────────────

/// Manages agent process lifecycles.
pub struct ProcessManager {
    processes: Arc<DashMap<String, ManagedProcess>>,
    spawn_configs: DashMap<String, SpawnConfig>,
    pty_registry: Arc<PtyRegistry>,
    status_tx: watch::Sender<(String, ProcessStatus)>,
    status_rx: watch::Receiver<(String, ProcessStatus)>,
}

impl ProcessManager {
    pub fn new(pty_registry: Arc<PtyRegistry>) -> Self {
        let (status_tx, status_rx) =
            watch::channel((String::new(), ProcessStatus::Starting));
        Self {
            processes: Arc::new(DashMap::new()),
            spawn_configs: DashMap::new(),
            pty_registry,
            status_tx,
            status_rx,
        }
    }

    /// Subscribe to process status changes.
    pub fn subscribe_status(&self) -> watch::Receiver<(String, ProcessStatus)> {
        self.status_rx.clone()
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
        }

        info!(task_id, cmd = %cmd, cwd = %cwd.display(), "spawning agent");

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

        // Create a session detector for this process
        let session_detector = Arc::new(SessionDetector::new());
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

        if let Some(mut out) = stdout {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    match out.read(&mut buf).await {
                        Ok(0) => break,
                        Ok(n) => {
                            let chunk = &buf[..n];
                            detector_for_stdout.feed(chunk);
                            session_for_stdout.push_output(Bytes::copy_from_slice(chunk));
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

        // Feed initial prompt to stdin if provided, otherwise drop stdin
        // so the child process doesn't block waiting for input.
        if let Some(prompt) = initial_prompt {
            if let Some(mut stdin) = child.stdin.take() {
                let prompt_bytes = prompt.to_string();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    use tokio::io::AsyncWriteExt;
                    let _ = stdin.write_all(prompt_bytes.as_bytes()).await;
                    let _ = stdin.write_all(b"\n").await;
                    let _ = stdin.flush().await;
                    // stdin is dropped here, closing the pipe
                });
            }
        } else {
            // Drop stdin immediately so the child doesn't hang.
            drop(child.stdin.take());
        }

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

// ─── Helpers ────────────────────────────────────────────────────────

fn is_process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::process::Command as StdCommand;
        StdCommand::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .map(|o| {
                let out = String::from_utf8_lossy(&o.stdout);
                out.contains(&pid.to_string())
            })
            .unwrap_or(false)
    }

    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }

    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

async fn kill_process(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output()
            .await;
    }

    #[cfg(unix)]
    {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

async fn graceful_stop(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let result = Command::new("taskkill")
            .args(["/PID", &pid.to_string()])
            .output()
            .await;
        if result.is_ok() {
            // Wait up to 5 seconds for the process to actually exit.
            for _ in 0..50 {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                if !is_process_alive(pid) {
                    return true;
                }
            }
        }
        false
    }

    #[cfg(unix)]
    {
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
        }
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if !is_process_alive(pid) {
                return true;
            }
        }
        false
    }
}

/// Build a minimal `ResolvedProjectConfig` from the stored spawn config
/// so we can respawn with the same command.
fn resolved_config_from_spawn(cfg: &SpawnConfig) -> ResolvedProjectConfig {
    ResolvedProjectConfig {
        name: String::new(),
        remote_url: None,
        main_branch: String::new(),
        setup_commands: Vec::new(),
        agent_command: cfg.agent_command.clone(),
        working_dir: cfg.working_dir.clone(),
        admin_required: false,
        max_worktrees: None,
        checkouts: Vec::new(),
        clone_base_dir: std::path::PathBuf::new(),
        worktree_create_command: None,
        worktree_remove_command: None,
        cleanup_commands: Vec::new(),
        auto_cleanup: false,
        resume_args: if cfg.resume_args.is_empty() {
            None
        } else {
            Some(cfg.resume_args.clone())
        },
    }
}

// ─── Tests ──────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn test_registry() -> Arc<PtyRegistry> {
        Arc::new(PtyRegistry::new())
    }

    fn echo_config() -> ResolvedProjectConfig {
        ResolvedProjectConfig {
            name: "test".into(),
            remote_url: None,
            main_branch: "main".into(),
            setup_commands: Vec::new(),
            agent_command: vec!["cmd".into(), "/C".into(), "echo hello".into()],
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            checkouts: Vec::new(),
            clone_base_dir: PathBuf::new(),
            worktree_create_command: None,
            worktree_remove_command: None,
            cleanup_commands: Vec::new(),
            auto_cleanup: false,
            resume_args: None,
        }
    }

    fn long_running_config() -> ResolvedProjectConfig {
        ResolvedProjectConfig {
            agent_command: vec!["cmd".into(), "/C".into(), "ping -n 60 127.0.0.1".into()],
            ..echo_config()
        }
    }

    fn worktree_path() -> PathBuf {
        std::env::current_dir().unwrap()
    }

    #[tokio::test]
    async fn test_spawn_and_track_process() {
        let pm = ProcessManager::new(test_registry());
        let managed = pm
            .spawn_agent("task-1", &long_running_config(), &worktree_path(), None, None)
            .await
            .unwrap();
        assert_eq!(managed.status, ProcessStatus::Running);
        assert!(managed.pid > 0);
        assert!(pm.processes.contains_key("task-1"));
        // Cleanup
        pm.stop_agent("task-1", true).await.unwrap();
    }

    #[tokio::test]
    async fn test_stop_process_graceful() {
        let pm = ProcessManager::new(test_registry());
        pm.spawn_agent("task-g", &long_running_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        pm.stop_agent("task-g", false).await.unwrap();
        let status = pm.get_status("task-g").unwrap();
        assert_eq!(status, ProcessStatus::Stopped);
    }

    #[tokio::test]
    async fn test_stop_process_force() {
        let pm = ProcessManager::new(test_registry());
        pm.spawn_agent("task-f", &long_running_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        pm.stop_agent("task-f", true).await.unwrap();
        let status = pm.get_status("task-f").unwrap();
        assert_eq!(status, ProcessStatus::Stopped);
    }

    #[tokio::test]
    async fn test_get_status() {
        let pm = ProcessManager::new(test_registry());
        pm.spawn_agent("task-s", &long_running_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        assert_eq!(pm.get_status("task-s"), Some(ProcessStatus::Running));
        assert_eq!(pm.get_status("nonexistent"), None);

        pm.stop_agent("task-s", true).await.unwrap();
    }

    #[tokio::test]
    async fn test_list_processes() {
        let pm = ProcessManager::new(test_registry());
        pm.spawn_agent("task-a", &long_running_config(), &worktree_path(), None, None)
            .await
            .unwrap();
        pm.spawn_agent("task-b", &long_running_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        let list = pm.list_processes();
        assert_eq!(list.len(), 2);
        let ids: Vec<&str> = list.iter().map(|(id, _)| id.as_str()).collect();
        assert!(ids.contains(&"task-a"));
        assert!(ids.contains(&"task-b"));

        pm.stop_agent("task-a", true).await.unwrap();
        pm.stop_agent("task-b", true).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_cleanup_stale() {
        let pm = ProcessManager::new(test_registry());
        // Spawn a short-lived process.
        pm.spawn_agent("task-stale", &echo_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        // Wait for the process to exit.
        tokio::time::sleep(Duration::from_secs(2)).await;

        pm.cleanup_stale();
        let status = pm.get_status("task-stale").unwrap();
        assert!(
            status == ProcessStatus::Exited || status == ProcessStatus::Crashed,
            "expected Exited or Crashed, got {:?}",
            status
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_restart_policy_never() {
        let pm = ProcessManager::new(test_registry());
        let managed = pm
            .spawn_agent("task-nr", &echo_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        // Default policy is Never — process should not auto-restart.
        assert_eq!(managed.restart_policy.strategy, RestartStrategy::Never);

        // Wait for exit — give Windows enough time.
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if pm.get_status("task-nr") != Some(ProcessStatus::Running) {
                break;
            }
        }

        let status = pm.get_status("task-nr").unwrap();
        assert!(
            status == ProcessStatus::Exited || status == ProcessStatus::Crashed,
            "expected Exited/Crashed, got {:?}",
            status
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_process_exit_detection() {
        let pm = ProcessManager::new(test_registry());
        pm.spawn_agent("task-exit", &echo_config(), &worktree_path(), None, None)
            .await
            .unwrap();

        // Poll until the monitor detects exit.
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let entry = pm.processes.get("task-exit").unwrap();
            if entry.status != ProcessStatus::Running {
                break;
            }
        }

        let entry = pm.processes.get("task-exit").unwrap();
        assert!(
            entry.status == ProcessStatus::Exited || entry.status == ProcessStatus::Crashed,
            "expected Exited/Crashed, got {:?}",
            entry.status
        );
        assert!(entry.exited_at.is_some());
    }

    #[tokio::test]
    async fn test_spawn_with_resume() {
        let pm = ProcessManager::new(test_registry());
        let mut config = long_running_config();
        config.resume_args = Some(vec!["--resume".to_string()]);

        let managed = pm
            .spawn_agent(
                "task-resume",
                &config,
                &worktree_path(),
                None,
                Some("550e8400-e29b-41d4-a716-446655440000"),
            )
            .await
            .unwrap();

        assert_eq!(managed.status, ProcessStatus::Running);
        assert_eq!(
            managed.agent_session_id,
            Some("550e8400-e29b-41d4-a716-446655440000".to_string())
        );

        // The session detector should have the ID set
        assert_eq!(
            managed.session_detector.session_id(),
            Some("550e8400-e29b-41d4-a716-446655440000".to_string())
        );

        // Verify spawn config stored resume info
        let cfg = pm.spawn_configs.get("task-resume").unwrap();
        assert_eq!(
            cfg.resume_session_id,
            Some("550e8400-e29b-41d4-a716-446655440000".to_string())
        );
        assert_eq!(cfg.resume_args, vec!["--resume".to_string()]);

        pm.stop_agent("task-resume", true).await.unwrap();
    }

    #[tokio::test]
    async fn test_resume_agent() {
        let pm = ProcessManager::new(test_registry());
        let mut config = long_running_config();
        config.resume_args = Some(vec!["--resume".to_string()]);

        // Initial spawn with a session ID
        pm.spawn_agent(
            "task-ra",
            &config,
            &worktree_path(),
            None,
            Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
        )
        .await
        .unwrap();

        // Resume the agent
        let resumed = pm.resume_agent("task-ra").await.unwrap();
        assert_eq!(resumed.status, ProcessStatus::Running);
        assert_eq!(
            resumed.agent_session_id,
            Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string())
        );

        pm.stop_agent("task-ra", true).await.unwrap();
    }

    #[test]
    fn test_task_model_session_id() {
        use herd_core::model::task::Task;

        let task = Task::new("test", uuid::Uuid::new_v4(), "feature/test");
        assert!(task.agent_session_id.is_none());
    }
}
