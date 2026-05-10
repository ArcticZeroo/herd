# Herd Architecture

> Developer-facing architecture overview. Read this to understand how the system
> fits together before diving into code.

## Overview

**Herd** is a daemon + TUI for managing multiple AI coding agents (initially
GitHub Copilot CLI) across Git worktrees on a single machine. The problem:
running several agents at once requires juggling terminals, branches, and
process lifecycles manually. Herd automates worktree provisioning, agent
spawning, PTY management, and session resumption — all behind a gRPC API with a
ratatui dashboard and native terminal attach.

---

## Crate Structure

```
herd/
├── Cargo.toml                    # workspace root (edition 2024)
├── proto/herd.proto              # gRPC service definitions
├── crates/
│   ├── herd-proto/               # generated protobuf code (tonic + prost)
│   ├── herd-core/                # shared types — no runtime dependencies
│   ├── herd-daemon/              # long-running daemon binary
│   └── herd-tui/                 # TUI + CLI binary
```

**Dependency rule:** `herd-tui → herd-proto`, `herd-daemon → herd-proto → herd-core`.
The TUI never imports daemon internals — all communication goes through gRPC.

### herd-core

Pure data types and config parsing. No async runtime, no I/O.

| Module | Contents |
|---|---|
| `config/schema.rs` | `HerdConfig`, `ProjectConfig`, `ResolvedProjectConfig`, `AgentTypeConfig`, `DefaultsConfig` |
| `config/project_config.rs` | `.herd.toml` loading + merge with global config |
| `config/mutation.rs` | TOML mutation helpers for programmatic config edits |
| `error/` | `HerdError` hierarchy (see [Error Handling](#error-handling)) |
| `model/task.rs` | `Task`, `TaskStatus` (`Pending/Active/Paused/Done/Failed`), `AgentStatus`, `TaskCreationMode` |
| `model/worktree.rs` | `Worktree`, `WorktreeState` state machine (`Creating → SettingUp → Ready → Cleaning → Removed`) |
| `model/project.rs` | `Project`, `ProjectId` |
| `git_detect.rs` | Git repository/worktree/branch detection, main branch inference |
| `copilot_sessions.rs` | Load Copilot sessions from `~/.copilot/session-store.db` |

### herd-daemon

The long-running process that owns agents, PTYs, worktrees, and the database.

| Module | Responsibility |
|---|---|
| `agent/process.rs` | `ProcessManager` — spawn/stop/restart/resume agents. Owns `DashMap<AgentId, ManagedProcess>` |
| `agent/launcher.rs` | `AgentLauncher` trait — abstracts how an agent binary is invoked |
| `agent/session_detect.rs` | `SessionDetector` — watches PTY output for Copilot session UUIDs |
| `pty/buffer.rs` | `ScrollbackBuffer` — fixed-size ring buffer for terminal output |
| `pty/session.rs` | `PtySession` — owns a PTY master + broadcast channel for output fan-out |
| `pty/registry.rs` | `PtyRegistry` — `DashMap`-based registry with exclusive attach via `AtomicBool` |
| `pty/platform.rs` | `PtyMaster` trait (`read/write/resize/close`), `PtySpawner`, `MockPtyMaster` for tests |
| `worktree/git.rs` | Async Git CLI wrapper (worktree add/remove, branch ops) |
| `worktree/manager.rs` | `WorktreeManager` — provision worktrees, run setup commands, DB glue |
| `worktree/cleanup.rs` | `CleanupManager` — merge detection, cleanup scripts |
| `worktree/merge_detector.rs` | Background periodic merge checking |
| `db/mod.rs` | `Database` — r2d2 connection pool over SQLite (WAL mode) |
| `db/schema.rs` | Migrations v1 → v2 → v3 → v4 → v5 |
| `db/project.rs`, `task.rs`, `worktree.rs`, `notes.rs` | CRUD operations per domain |
| `grpc/server.rs` | `run_server` — binds 4 gRPC services to a TCP port |
| `grpc/state.rs` | `AppState` — shared state container passed to all services |
| `grpc/project.rs`, `task.rs`, `agent.rs`, `daemon.rs` | gRPC service implementations |
| `grpc/convert.rs` | Proto ↔ model type conversions |
| `daemon.rs` | Daemon lifecycle: startup, shutdown, project registration, crash recovery |
| `cli.rs` | Clap CLI: `Start`, `Stop`, `Status` subcommands |
| `pid.rs` | PID file management |

### herd-tui

The user-facing binary. Default invocation launches the ratatui dashboard;
subcommands provide direct terminal access.

| Module | Responsibility |
|---|---|
| `main.rs` | CLI entry: default = TUI, subcommands: `attach`, `open`, `list` |
| `client.rs` | `DaemonClient` — tonic gRPC client wrapper |
| `attach.rs` | Raw PTY relay (~150 LOC): crossterm raw mode ↔ gRPC bidi stream |
| `terminal.rs` | Windows Terminal integration (`wt.exe` split-pane invocation) |
| `list.rs` | CLI `list` command |
| `tui/` | `app.rs`, `event.rs`, `actions.rs`, `theme.rs`, `keybindings.rs` |
| `tui/views/` | `dashboard`, `project_browser`, `task_search`, `task_wizard`, `session_adopt`, `agent_attach`, `log_viewer`, `help`, `welcome`, `loading` |

---

## Design Decisions

### Approach B+ (Hybrid PTY Relay)

Three approaches were evaluated for terminal integration:

| Approach | Description | Verdict |
|---|---|---|
| **A — Full PTY Mux** | Embed agent TUI inside ratatui via full VTE emulation (like Zellij). ~400KB of emulation code, 12–24 month effort. | **Rejected** |
| **B — Pure Native Terminal** | Always open native Windows Terminal tabs. Simple, but no central management. | Considered |
| **B+ — Hybrid** | Daemon owns PTYs. TUI is a dashboard only (no nested terminal). `herd open` launches a Windows Terminal split pane; `herd attach` does raw PTY relay. | **Chosen** |

**Why B+:** The daemon maintains full PTY ownership (scrollback, session detection,
resume) while the user gets a real native terminal for interactive agent work.
No VTE parsing, no input translation bugs, no 6-month terminal emulator
side-quest.

### gRPC-Only Communication

The TUI and daemon are separate binaries communicating exclusively via gRPC.
This enforces a clean boundary: the daemon can be upgraded independently, other
clients (CLI scripts, CI integrations) can reuse the same API, and the TUI
never touches SQLite or PTYs directly.

### PTY Ownership

The daemon — not the TUI — owns all PTY masters. This means:
- Scrollback is always available, even when nobody is attached.
- Session detection runs in the daemon, not in a fragile client hook.
- Agent processes survive TUI restarts.
- Exclusive attach (one client at a time) is enforced server-side.

---

## Core Data Flows

### Creating a Task

```
  User (TUI)                    Daemon                          OS
  ──────────                    ──────                          ──
  │                             │                               │
  │ CreateTaskRequest (gRPC)    │                               │
  │────────────────────────────>│                               │
  │                             │ INSERT task (SQLite)          │
  │                             │──────────────────────>        │
  │                             │                               │
  │                             │ WorktreeManager.provision()   │
  │                             │  ├─ git worktree add ────────>│
  │                             │  ├─ state: Creating           │
  │                             │  ├─ run setup_commands ──────>│
  │                             │  └─ state: SettingUp → Ready  │
  │                             │                               │
  │                             │ ProcessManager.spawn_agent()  │
  │                             │  ├─ PtySpawner.spawn() ──────>│ (conpty)
  │                             │  ├─ PtySession + broadcast    │
  │                             │  └─ SessionDetector started   │
  │                             │                               │
  │      CreateTaskResponse     │                               │
  │<────────────────────────────│                               │
```

**Worktree state machine:** `Creating → SettingUp → Ready → Cleaning → Removed`

**Task creation modes:** new branch, existing branch, or specific commit.

### Attaching to an Agent

```
  herd attach <id>              Daemon                     Agent Process
  ────────────────              ──────                     ─────────────
  │                             │                               │
  │ AttachToAgent (bidi gRPC)   │                               │
  │────────────────────────────>│                               │
  │                             │ PtyRegistry.attach()          │
  │                             │  ├─ check AtomicBool          │
  │                             │  └─ grant exclusive access    │
  │                             │                               │
  │   scrollback replay         │                               │
  │<────────────────────────────│ (first server message)        │
  │                             │                               │
  │ crossterm::enable_raw_mode  │                               │
  │                             │                               │
  │ stdin bytes ───────────────>│ PtySession.write() ──────────>│
  │                             │                               │
  │                             │              stdout ──────────│
  │    broadcast stream <───────│ PtySession broadcast <────────│
  │                             │                               │
  │ resize event ──────────────>│ PtyMaster.resize() ──────────>│
  │                             │                               │
  │ disconnect                  │                               │
  │─────────x                   │ DetachGuard drops             │
  │                             │  └─ AtomicBool released       │
```

**Slow client handling:** If a client can't keep up with broadcast output, it
receives `RecvError::Lagged` and must resync from the scrollback buffer.

### Agent Session Resumption

```
  Daemon restart                                    Previous state
  ──────────────                                    ──────────────
  │                                                      │
  │ list_recoverable_tasks()                             │
  │  └─ SELECT tasks WHERE status = 'Active'             │
  │                                                      │
  │ For each recoverable task:                           │
  │  ├─ Mark task as Paused                              │
  │  └─ Preserve agent_session_id                        │
  │                                                      │
  ─ ─ ─ ─ ─ (later, user triggers resume from TUI) ─ ─ ─
  │                                                      │
  │ ProcessManager.spawn_agent()                         │
  │  └─ agent --resume <session-id>                      │
  │     └─ Agent resumes exact conversation              │
```

**Key detail:** `SessionDetector` parses PTY output for Copilot session UUIDs
during initial agent startup. The UUID is stored in `tasks.agent_session_id` so
it survives daemon restarts.

### Worktree Cleanup

```
  MergeDetector (background)    WorktreeManager             Git
  ──────────────────────────    ───────────────             ───
  │                             │                           │
  │ periodic check              │                           │
  │────────────────────────────>│                           │
  │                             │ is branch merged? ───────>│
  │                             │<─────── yes ──────────────│
  │                             │                           │
  │                             │ CleanupManager            │
  │                             │  ├─ run cleanup scripts   │
  │                             │  ├─ git worktree remove ─>│
  │                             │  └─ state: Cleaning       │
  │                             │       → Removed           │
```

---

## Concurrency Model

Herd runs on a **Tokio multi-threaded runtime**. The concurrency primitives are
chosen to avoid holding locks across `.await` points:

| Primitive | Where | Why |
|---|---|---|
| `DashMap` | `ProcessManager`, `PtyRegistry` | Lock-free concurrent map; no async lock contention |
| `AtomicBool` | `PtyRegistry` attach exclusivity | CAS-based exclusive attach, no mutex needed |
| `tokio::sync::broadcast` | `PtySession` output | Fan-out to scrollback writer + any attached client |
| `tokio::sync::watch` | Process status changes | Notify watchers of `AgentStatus` transitions |
| `tokio_util::CancellationToken` | Daemon shutdown | Single token; all tasks check `token.cancelled()` |
| `tokio::spawn` | Process exit monitors | Poll-based via `try_wait` (avoids Windows pipe hangs) |
| `tokio::task::spawn_blocking` | SQLite queries, PTY I/O | Offload blocking ops off the async runtime |
| `r2d2` pool | `Database` | Thread-safe SQLite connection reuse |

**SQLite configuration:** WAL mode, `busy_timeout = 5000ms`. All DB access goes
through `spawn_blocking` to avoid blocking the Tokio runtime.

---

## Error Handling

`HerdError` is a `thiserror`-based enum with domain-specific variants:

```
HerdError
├── Config       — config file parsing/validation
├── Project      — project not found, invalid state
├── Worktree     — git worktree operations
├── Git          — underlying git CLI failures
├── Agent        — spawn/stop/restart failures
│   └── ProcessError: SpawnFailed, AlreadyDead { pid }, ElevationRequired
├── Pty          — PTY operations
│   └── PtyError: CreateFailed, AlreadyAttached, NoPty
├── Database     — SQLite/migration/pool errors
│   └── DatabaseError: Sqlite, Migration, Pool
├── NotFound     — generic resource not found
├── Conflict     — state conflict (e.g., already running)
├── InvalidArgument
└── Internal     — catch-all
```

**gRPC boundary mapping** (in service impls, not in `HerdError` itself):

| Domain Error | gRPC Status |
|---|---|
| `NotFound` | `NOT_FOUND` |
| `Conflict` | `ALREADY_EXISTS` |
| `InvalidArgument` | `INVALID_ARGUMENT` |
| `AlreadyAttached` | `FAILED_PRECONDITION` |
| Everything else | Log at `error!`, return `INTERNAL` |

---

## Database

**Engine:** SQLite 3 via `rusqlite 0.32` with `r2d2` connection pooling.

**Mode:** WAL (Write-Ahead Logging) for concurrent readers + single writer.

### Tables

| Table | Purpose |
|---|---|
| `projects` | Registered project roots + config |
| `tasks` | Task records (status, branch, description). FTS5 index for full-text search |
| `worktrees` | Worktree paths + state machine position |
| `agent_sessions` | Agent process state (`starting/running/exited/crashed/stopped`) |
| `agent_configs` | Per-task agent config (`restart_policy`, `elevated`, `auto_start`) |
| `notes` | User notes attached to tasks |
| `daemon_state` | Daemon metadata (last start time, etc.) |
| `schema_version` | Migration tracking |

### Migrations

Schema is versioned: `v1 → v2 → v3 → v4 → v5`. Migrations run automatically on daemon
startup in `db/schema.rs`. Each migration is idempotent.

### FTS5

The `tasks` table has an FTS5 virtual table for `SearchTasks` — enables
substring and token-based search across task titles, descriptions, and notes.

---

## gRPC Services

Defined in `proto/herd.proto`, served by `tonic`.

### ProjectService
- `ListProjects` — all registered projects
- `GetProject` — single project by ID
- `CreateProject` — register a new project root
- `DeleteProject` — remove a project
- `AddGitRoot` — add a git root directory to an existing project

### TaskService
- `ListTasks` / `GetTask` — query tasks, optionally filtered by project
- `CreateTask` — provision worktree + spawn agent
- `StartTask` — activate a pending/paused task and spawn its agent
- `PauseTask` — pause a running task and stop its agent
- `CompleteTask` — mark a task as done
- `DeleteTask` — stop agent (if running) and delete the task
- `SearchTasks` — FTS5-powered full-text search

### AgentService
- `AttachToAgent` — **bidirectional streaming**: first server message contains
  scrollback; subsequent messages relay stdin/stdout/resize events
- `GetAgentStatus` — current agent state
- `RestartAgent` — restart agent process
- `StopAgent` — stop agent process
- `WatchAgentStatus` — stream agent status changes

### DaemonService
- `GetDaemonInfo` — uptime, active tasks, agent counts
- `Shutdown` — graceful (`force: false`) or immediate (`force: true`)
- `Ping` — health check

---

## Daemon Lifecycle

### Startup
1. Parse CLI args (`Start` subcommand with optional config path)
2. Acquire PID file (exit if already running)
3. Open/migrate SQLite database
4. Register projects from config
5. Run crash recovery: find tasks marked `Active` in DB, mark as `Paused`
6. Start gRPC server
7. Start background monitors (merge detector, idle timeout)

### Shutdown

All shutdown paths converge on a single `CancellationToken`:

1. Stop accepting new gRPC connections
2. Detach all PTY clients (send disconnect)
3. Graceful agent stop (up to **10 second** grace period)
4. Persist daemon state to DB
5. Clean up resources (PID file, temp state)
6. `process::exit(0)`

**Force shutdown** (`Shutdown { force: true }`): skips the grace period and
kills agent processes immediately.

**Idle shutdown:** If `idle_timeout` is set (default: 30 minutes), daemon exits
automatically when no tasks are active. Set to `0` to disable.

### Crash Recovery

On startup, the daemon scans for stale state:
1. Find `agent_sessions` still marked `running` in DB
2. Check if PIDs are actually alive
3. Kill stale processes, mark sessions as `crashed`
4. Optionally auto-restart based on `agent_configs.restart_policy`

---

## Logging

Uses `tracing` + `tracing-subscriber` with:
- Env filter (`RUST_LOG`) with fallback to config-level log level
- Structured spans via `#[tracing::instrument(...)]`
- Rolling file writer for persistent logs

**Level policy:**
- Agent crashes → `warn`
- Shutdown sequence → `info`
- DB queries → `trace`
- PTY raw data → **never logged** (binary noise + potential secrets)

---

## Testing Strategy

**110+ tests** across the workspace.

| Crate | Tests | Focus |
|---|---|---|
| `herd-core` | 13 | Config parsing, model validation |
| `herd-daemon` | 76 | DB CRUD, git operations, PTY buffer/session/registry, process spawn/stop/restart, gRPC integration, daemon lifecycle, worktree manager, cleanup/merge detection |
| `herd-tui` | 21 | View rendering, CLI parsing, gRPC client, list formatting |

### Test Infrastructure

| Technique | Purpose |
|---|---|
| In-memory SQLite | Fast DB tests without filesystem |
| `MockPtyMaster` | PTY tests without real terminal allocation |
| Real gRPC server on random ports | Integration tests for service layer |
| `cmd /C echo` | Process manager tests on Windows |

Tests are colocated in `#[cfg(test)]` modules within each source file, with
integration-style tests in the `grpc/` and `daemon.rs` modules.

---

## Key Dependencies

| Crate | Version | Purpose |
|---|---|---|
| `tokio` | 1 | Async runtime |
| `tonic` | 0.12 | gRPC framework |
| `prost` | 0.13 | Protobuf codegen |
| `rusqlite` | 0.32 | SQLite bindings |
| `r2d2` | 0.8 | Connection pooling |
| `dashmap` | 6 | Concurrent hash maps |
| `parking_lot` | 0.12 | Fast mutexes (where needed) |
| `tracing` | 0.1 | Structured logging |
| `ratatui` | — | TUI framework |
| `crossterm` | — | Terminal I/O (raw mode, resize events) |
| `clap` | — | CLI argument parsing |
| `thiserror` | — | Error derive macros |
| `windows` | 0.58 | ConPTY, job objects, pipes (Windows) |
| `nix` | 0.29 | PTY/signal/process (Unix, future) |

---

## Future Work

- **Unix support** — `nix`-based `PtyMaster` implementation alongside the
  existing Windows ConPTY backend. The `PtyMaster` trait is already
  platform-agnostic.
- **Additional agent types** — the `AgentLauncher` trait abstracts agent
  invocation; new agent backends (Claude Code, Aider, etc.) can be added without
  touching the daemon core.
- **Multi-machine** — gRPC transport could be exposed over the network for
  remote agent management.
- **Web dashboard** — gRPC-Web or a REST gateway in front of the existing
  services.
- **Metrics / observability** — Prometheus endpoint for agent uptime, task
  throughput, worktree churn.
