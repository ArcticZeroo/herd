# Error Handling, Logging, and Shutdown

## Error Handling Strategy

### Error Type Hierarchy

```rust
// herd-core/src/error.rs

/// Top-level daemon error. Each subsystem has a variant.
#[derive(Debug, thiserror::Error)]
pub enum HerdError {
    #[error("database error: {0}")]
    Database(#[from] DatabaseError),

    #[error("process error: {0}")]
    Process(#[from] ProcessError),

    #[error("pty error: {0}")]
    Pty(#[from] PtyError),

    #[error("worktree error: {0}")]
    Worktree(#[from] WorktreeError),

    #[error("not found: {entity} with id {id}")]
    NotFound { entity: &'static str, id: String },

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("internal error: {0}")]
    Internal(String),
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("spawn failed: {0}")]
    SpawnFailed(#[source] std::io::Error),

    #[error("process {pid} already dead")]
    AlreadyDead { pid: u32 },

    #[error("elevation required but daemon is not elevated")]
    ElevationRequired,
}

#[derive(Debug, thiserror::Error)]
pub enum PtyError {
    #[error("pty creation failed: {0}")]
    CreateFailed(#[source] std::io::Error),

    #[error("agent {agent_id} already has a client attached")]
    AlreadyAttached { agent_id: String },

    #[error("agent {agent_id} has no active PTY")]
    NoPty { agent_id: String },
}

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("migration failed: {0}")]
    Migration(String),

    #[error("pool error: {0}")]
    Pool(String),
}
```

### gRPC Error Mapping

Map `HerdError` to `tonic::Status` at the gRPC boundary — not inside business logic.

```rust
impl From<HerdError> for tonic::Status {
    fn from(e: HerdError) -> Self {
        match &e {
            HerdError::NotFound { .. }      => Status::not_found(e.to_string()),
            HerdError::Conflict(_)          => Status::already_exists(e.to_string()),
            HerdError::InvalidArgument(_)   => Status::invalid_argument(e.to_string()),
            HerdError::Pty(PtyError::AlreadyAttached { .. })
                                            => Status::failed_precondition(e.to_string()),
            _ => {
                tracing::error!(error = %e, "internal error in gRPC handler");
                Status::internal("internal error")  // don't leak details
            }
        }
    }
}
```

### Principles

1. **Never panic in the daemon.** Use `Result` everywhere. Reserve `unwrap()` for
   provably-safe cases (e.g., static regexes, infallible conversions).
2. **Errors do not cross subsystem boundaries raw.** Each subsystem returns its own
   error type; conversion happens at integration points.
3. **Log at the boundary, not inside.** Subsystems return errors; the gRPC layer
   or daemon orchestrator logs them. Avoids duplicate log lines.
4. **Agent crashes are not daemon errors.** An agent process crashing is an expected
   event handled by the restart policy. Log at `warn`, not `error`.

---

## Logging Strategy

### Crate: `tracing` + `tracing-subscriber`

```rust
// main.rs
fn init_logging(config: &Config) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(&config.log_level));

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_thread_ids(true)
                .with_file(true)
                .with_line_number(true)
                .with_writer(rolling_file_writer(&config.log_dir))
        )
        .with(filter)
        .init();
}
```

### Log Levels by Area

| Area                | Level   | Example                                      |
|---------------------|---------|----------------------------------------------|
| Daemon lifecycle    | `info`  | "daemon started on socket \\.\pipe\herd"     |
| Client connect      | `info`  | "client connected (2 active)"                |
| Agent spawn         | `info`  | "spawned agent abc for task xyz, pid=12345"  |
| Agent exit (clean)  | `info`  | "agent abc exited with code 0"               |
| Agent crash         | `warn`  | "agent abc crashed (signal 11), restart 2/3" |
| PTY attach/detach   | `debug` | "client attached to agent abc"               |
| gRPC request        | `debug` | "ListTasks project_id=p1"                    |
| DB query            | `trace` | "SELECT * FROM tasks WHERE ..."              |
| PTY I/O             | `trace` | (never log raw PTY data — too noisy)         |
| Restart backoff     | `debug` | "backing off 2s before restart attempt 3"    |
| Shutdown sequence   | `info`  | "shutdown: stopping 3 agents..."             |

### Structured Fields

Always use structured tracing spans:

```rust
#[tracing::instrument(skip(self), fields(task_id = %task_id))]
async fn start_task(&self, task_id: &TaskId) -> Result<Task> {
    // ...
}
```

---

## Shutdown & Cleanup Behavior

### Shutdown Triggers

1. **Idle timeout** — No TUI clients connected for `idle_timeout` (default: 30 min).
   Configurable. Set to 0 to disable (daemon runs forever).
2. **Explicit RPC** — `DaemonService::Shutdown` called by TUI or CLI.
3. **OS signal** — `SIGTERM`/`SIGINT` (Unix) or `CTRL_C_EVENT` (Windows).
4. **Service stop** — If running as a Windows Service, `SERVICE_CONTROL_STOP`.

### Shutdown Sequence

All shutdown paths converge to the same `CancellationToken`:

```
Signal/RPC/Idle
       │
       ▼
  shutdown_token.cancel()
       │
       ▼
  ┌─ Phase 1: Stop accepting new gRPC connections ─────────┐
  │  - tonic server graceful shutdown                        │
  │  - drain in-flight RPCs (5s timeout)                     │
  └──────────────────────────────────────────────────────────┘
       │
       ▼
  ┌─ Phase 2: Detach all PTY clients ──────────────────────┐
  │  - Send DetachNotice("daemon shutting down") to clients │
  │  - Close all gRPC streams                               │
  └──────────────────────────────────────────────────────────┘
       │
       ▼
  ┌─ Phase 3: Graceful agent stop ─────────────────────────┐
  │  - Send CTRL_C / SIGTERM to each agent process          │
  │  - Wait up to 10s for clean exit                        │
  │  - Force-kill stragglers                                │
  │  - Close PTY handles                                    │
  │  - Update DB: all sessions → "stopped"                  │
  └──────────────────────────────────────────────────────────┘
       │
       ▼
  ┌─ Phase 4: Persist final state ─────────────────────────┐
  │  - Flush any pending DB writes                          │
  │  - Write daemon_state.last_shutdown                     │
  │  - Close DB connection pool                             │
  └──────────────────────────────────────────────────────────┘
       │
       ▼
  ┌─ Phase 5: Cleanup ─────────────────────────────────────┐
  │  - Remove socket/named-pipe file                        │
  │  - Remove PID file                                      │
  │  - Log "daemon shutdown complete"                       │
  └──────────────────────────────────────────────────────────┘
       │
       ▼
    process::exit(0)
```

### Force Shutdown

If `ShutdownRequest.force = true`, skip Phase 3's graceful wait — immediately
`TerminateProcess`/`SIGKILL` all agents.

### Crash Recovery on Restart

When the daemon starts, it checks for stale state:

```rust
async fn recover_from_crash(db: &Database) -> Result<()> {
    // 1. Find agent_sessions still marked "running" in DB
    let stale = db.find_sessions_by_status("running").await?;

    for session in stale {
        // 2. Check if the PID is actually still alive
        if is_process_alive(session.pid) {
            // Kill it — we lost the PTY handle, can't reattach
            kill_process(session.pid);
        }

        // 3. Mark as crashed in DB
        db.update_session_status(session.id, "crashed").await?;

        // 4. If auto_start is set, re-spawn
        if should_auto_restart(&session) {
            process_manager.spawn(session.into_spawn_config()).await?;
        }
    }

    // 5. Clean up stale socket file
    cleanup_stale_socket()?;

    Ok(())
}
```

### Idle Detection

```rust
impl IdleTracker {
    pub fn client_connected(&self) {
        let prev = self.active_clients.fetch_add(1, Ordering::SeqCst);
        if prev == 0 {
            self.idle_cancel.cancel(); // cancel any pending idle shutdown
        }
    }

    pub fn client_disconnected(&self) {
        let prev = self.active_clients.fetch_sub(1, Ordering::SeqCst);
        if prev == 1 {
            // Last client left — start idle timer
            let shutdown = self.shutdown.clone();
            let timeout = self.idle_timeout;
            let cancel = self.idle_cancel.child_token();
            tokio::spawn(async move {
                tokio::select! {
                    _ = tokio::time::sleep(timeout) => {
                        tracing::info!("idle timeout reached, shutting down");
                        shutdown.cancel();
                    }
                    _ = cancel.cancelled() => {
                        // new client connected, abort
                    }
                }
            });
        }
    }
}
```

### Transport

| Platform | Transport                        | Location                           |
|----------|----------------------------------|------------------------------------|
| Unix     | Unix domain socket               | `$XDG_RUNTIME_DIR/herd/herd.sock`  |
| Windows  | Named pipe                       | `\\.\pipe\herd-daemon`             |

The TUI checks if the socket/pipe exists and is responsive (`Ping` RPC).
If not, it spawns the daemon as a background process and retries with
exponential backoff (50ms → 100ms → 200ms, up to 3s total).
