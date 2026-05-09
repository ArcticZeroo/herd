# Process & PTY Management — Platform Strategy

## PTY on Windows

Windows does not have POSIX PTYs. Two viable approaches:

### Recommended: Windows ConPTY API (via `conpty` crate or raw Win32)

Since Windows 10 1809, the **ConPTY** (Console Pseudo Terminal) API provides
first-class PTY support. This is what Windows Terminal uses internally.

```
                    ┌──────────────────┐
                    │   herd-daemon    │
                    │                  │
                    │  ConPTY Master   │◄─── read output ──► ScrollbackBuffer
                    │    (hPCon)       │                         │
                    │       │          │                    broadcast::Sender
                    │       ▼          │                         │
                    │  Agent Process   │               ┌────────┴────────┐
                    │  (child proc)    │               │  attached TUI   │
                    └──────────────────┘               │  client (gRPC)  │
                                                       └─────────────────┘
```

**API flow:**
1. `CreatePseudoConsole()` → returns `HPCON` handle
2. Create pipes for input/output to the pseudo console
3. Launch child process with `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` via
   `UpdateProcThreadAttribute`
4. Read from output pipe in a background task → feed to scrollback + broadcast
5. Write to input pipe when client sends keystrokes
6. `ResizePseudoConsole()` on terminal resize
7. `ClosePseudoConsole()` on cleanup

**Crate option:** The `conpty` crate wraps this, but it's thin — consider
vendoring a small wrapper for tighter control.

### Unix: `portable-pty` or raw `openpty`

On Linux/macOS, use the standard `openpty(3)` → `forkpty(3)` pattern.
The `portable-pty` crate abstracts both Windows ConPTY and Unix PTYs, but
may be too opinionated. Prefer a thin platform abstraction:

```rust
// src/pty/mod.rs

#[cfg(windows)]
mod conpty;
#[cfg(unix)]
mod unix;

pub use platform::*;

pub trait PtyMaster: Send + 'static {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, data: &[u8]) -> io::Result<usize>;
    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()>;
    fn close(self) -> io::Result<()>;
}

pub trait PtySpawner {
    type Master: PtyMaster;

    fn spawn(
        command: &str,
        args: &[&str],
        working_dir: &Path,
        env: &HashMap<String, String>,
        size: (u16, u16),
    ) -> io::Result<(Self::Master, Child)>;
}
```

## Process Management on Windows

### Elevated (Administrator) Processes

Some agents may need admin privileges (e.g., Docker operations). Options:

1. **Daemon runs as admin** — simplest. Install as a Windows Service running
   under `LocalSystem` or an admin user. All children inherit elevation.

2. **Per-process elevation** — Use `ShellExecuteEx` with `runas` verb.
   Problem: `runas` triggers a UAC dialog, unacceptable for a daemon.
   Only viable if the daemon itself is already elevated.

**Recommendation:** If elevated agents are needed, require the daemon to run
elevated. Document this clearly. The TUI never needs elevation.

### Process Lifecycle

```
spawn() ──► monitor_task (tokio::spawn)
               │
               ├── wait on child exit
               │     ├── ExitStatus::success() → ProcessStatus::Exited
               │     └── other → ProcessStatus::Crashed
               │
               ├── check restart policy
               │     ├── should_restart() → backoff delay → re-spawn
               │     └── exhausted retries → remain Crashed
               │
               └── update DB + notify watchers via watch::Sender
```

### Process Cleanup on Daemon Shutdown

1. Send `GenerateConsoleCtrlEvent(CTRL_C_EVENT)` (Windows) / `SIGTERM` (Unix)
2. Wait up to 5 seconds for graceful exit
3. Force-kill with `TerminateProcess` (Windows) / `SIGKILL` (Unix)
4. Close PTY handles
5. Update DB status to `stopped`

### Job Objects (Windows)

Use a **Job Object** to group the daemon and all child processes. If the daemon
crashes, the OS will terminate all children automatically — no orphaned agents.

```rust
#[cfg(windows)]
fn create_job_object() -> windows::Win32::Foundation::HANDLE {
    let job = CreateJobObjectW(None, None).unwrap();
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    SetInformationJobObject(job, ..., &info, ...);
    AssignProcessToJobObject(job, GetCurrentProcess());
    job
}
```

## PTY Read Loop Architecture

```rust
async fn pty_read_loop(
    mut master: impl PtyMaster,
    scrollback: Arc<Mutex<ScrollbackBuffer>>,
    output_tx: broadcast::Sender<Bytes>,
) {
    let mut buf = [0u8; 4096];
    loop {
        // PtyMaster::read is blocking — use spawn_blocking
        let n = tokio::task::spawn_blocking(move || master.read(&mut buf))
            .await
            .unwrap();

        match n {
            Ok(0) | Err(_) => break,  // PTY closed
            Ok(n) => {
                let data = Bytes::copy_from_slice(&buf[..n]);
                scrollback.lock().push(data.clone());
                let _ = output_tx.send(data);  // ok if no receivers
            }
        }
    }
}
```

## Scrollback Buffer Design

Default: **1 MB** ring buffer per agent. Configurable per-project.

The buffer stores raw bytes (ANSI escape sequences included). The TUI client
is responsible for terminal emulation. This keeps the daemon simple and avoids
trying to maintain terminal state server-side.

On attach, the full scrollback snapshot is sent as the first `AgentOutput`
message. The client renders it in its virtual terminal widget.
