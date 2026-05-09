# Module Structure

```
herd/
├── Cargo.toml                    # Workspace root
├── proto/
│   └── herd.proto                # gRPC service definitions
│
├── crates/
│   ├── herd-proto/               # Generated protobuf code (build.rs + tonic)
│   │   ├── Cargo.toml
│   │   ├── build.rs
│   │   └── src/lib.rs
│   │
│   ├── herd-core/                # Shared types, error types, config
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── config.rs         # Daemon configuration (TOML)
│   │       ├── error.rs          # Unified error types
│   │       ├── id.rs             # Typed IDs (ProjectId, TaskId, etc.)
│   │       └── types.rs          # Domain types shared across crates
│   │
│   ├── herd-daemon/              # The daemon binary
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── main.rs           # Entry point, signal handling, runtime setup
│   │       ├── daemon.rs         # Daemon lifecycle (start, idle detection, shutdown)
│   │       ├── grpc/
│   │       │   ├── mod.rs
│   │       │   ├── server.rs     # tonic server setup, interceptors
│   │       │   ├── project.rs    # ProjectService implementation
│   │       │   ├── task.rs       # TaskService implementation
│   │       │   └── agent.rs      # AgentService implementation (incl. AttachToAgent)
│   │       ├── process/
│   │       │   ├── mod.rs
│   │       │   ├── manager.rs    # ProcessManager: spawn, track, restart
│   │       │   ├── handle.rs     # ProcessHandle: per-process state
│   │       │   └── platform.rs   # Platform-specific process spawning (cfg(windows)/cfg(unix))
│   │       ├── pty/
│   │       │   ├── mod.rs
│   │       │   ├── session.rs    # PtySession: owns the PTY fd/handle
│   │       │   ├── buffer.rs     # ScrollbackBuffer: ring buffer of recent output
│   │       │   └── multiplexer.rs # Manages attach/detach, fan-out to client streams
│   │       ├── worktree/
│   │       │   ├── mod.rs
│   │       │   └── manager.rs    # GitWorktreeManager: create, list, cleanup worktrees
│   │       ├── db/
│   │       │   ├── mod.rs
│   │       │   ├── pool.rs       # SQLite connection pool (r2d2 or manual)
│   │       │   ├── schema.rs     # Migrations and schema setup
│   │       │   ├── project.rs    # Project CRUD
│   │       │   ├── task.rs       # Task CRUD
│   │       │   └── agent.rs      # AgentSession CRUD
│   │       └── search/
│   │           ├── mod.rs
│   │           └── index.rs      # FTS5-backed fuzzy search
│   │
│   └── herd-tui/                 # TUI binary (ratatui-based, separate concern)
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs           # Entry: auto-start daemon if needed, connect gRPC
│           ├── app.rs            # App state machine
│           ├── client.rs         # gRPC client wrapper
│           └── views/            # UI views (project list, task detail, agent terminal)
│
└── herd.toml                     # Example config
```

## Dependency Graph

```
herd-proto  ←── herd-core  ←── herd-daemon
                    ↑               ↑
                    └───── herd-tui ─┘ (via gRPC client only)
```

Key constraints:
- `herd-tui` NEVER imports `herd-daemon`. Communication is strictly via gRPC.
- `herd-core` owns domain types and error definitions used by both sides.
- `herd-proto` is a thin generated crate with no business logic.
