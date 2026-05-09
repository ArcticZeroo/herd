# herd

[![Build Status](https://img.shields.io/badge/build-passing-brightgreen)]()
[![License](https://img.shields.io/badge/license-TBD-lightgrey)]()

A daemon + TUI for managing multiple concurrent AI coding agent sessions across projects.

## The Problem

If you run AI coding agents (like GitHub Copilot CLI) across several projects, you've hit this:

- **Terminal tab sprawl** — tabs get lost, misnamed, hard to find
- **Fragile sessions** — terminal crash or machine restart means manually reconstructing everything: reopening tabs, finding the right directory, resuming the right agent
- **No overview** — no central way to see all active tasks across projects
- **Background work requires foreground tabs** — agents need a terminal open to keep running

## How herd Fixes This

- **Daemon-owned PTYs** — a background daemon owns all agent processes via ConPTY. Agents keep running even if you close every terminal window.
- **Central TUI dashboard** — see all tasks across all projects, search, create new ones, foreground existing ones
- **Git worktree management** — automatically creates isolated worktrees for each task, detects merged branches, cleans up
- **Session resumption** — tracks Copilot session IDs so you can resume after restarts
- **Windows Terminal integration** — `herd open <task>` opens a split pane with shell + agent relay

## Quick Start

```powershell
# Build (requires protoc on PATH)
cargo build

# Start the daemon
herd-daemon start

# Launch the TUI
herd
```

## Architecture

4-crate Cargo workspace:

| Crate | Role |
|-------|------|
| `herd-proto` | Protobuf/gRPC definitions (tonic + prost) |
| `herd-core` | Shared types: config schemas, error hierarchy, data models (Task, Project, Worktree) |
| `herd-daemon` | Background daemon: process management, PTY ownership, SQLite persistence, gRPC server, git/worktree lifecycle, merge detection, auto-cleanup |
| `herd-tui` | TUI binary: ratatui dashboard, gRPC client, `herd attach` raw PTY relay, Windows Terminal integration |

**Communication:** TUI ↔ Daemon is strictly via gRPC (tonic). `herd-tui` never imports `herd-daemon`.

### PTY Relay (Hybrid B+ Approach)

- Daemon owns agent PTYs via ConPTY (Windows) / openpty (Unix planned)
- TUI is a pure management dashboard — no nested terminal emulation
- `herd attach <id>` is a ~150-line raw PTY relay: stdin→daemon→PTY, PTY→daemon→stdout
- Foregrounding opens a native Windows Terminal split pane via `wt.exe`

## Usage

### Daemon

```
herd-daemon start [--port 50051] [--config path] [--foreground]
herd-daemon stop
herd-daemon status
```

### Client / TUI

```
herd                                # Launch TUI dashboard
herd attach <task-id>               # Raw PTY relay to agent
herd open <task-id>                 # Open in Windows Terminal split pane
herd list [--project X] [--active]  # List tasks
```

## TUI Views

| View | Description |
|------|-------------|
| **Dashboard** | Tasks grouped by project, status indicators, detail pane |
| **Project Browser** | Tree view: projects → checkouts → worktrees |
| **Task Search** | fzf-style fuzzy search overlay across all tasks (FTS5-powered) |
| **Task Wizard** | Multi-step creation: project → mode → optional prompt → confirm |
| **Agent View** | Scrollback preview with `[o]` to open in native terminal |
| **Help** | Keybinding reference |

## Task Creation Modes

1. **New branch** (default) — creates a fresh branch from main, adds a worktree
2. **Existing branch** — checks out an existing local/remote branch (code review, collaboration)
3. **Commit checkout** — detached HEAD at a specific commit

## Worktree Lifecycle

```
Creating → SettingUp → Ready → InUse → Done → Cleaning → Removed
```

The daemon periodically checks if Done worktrees' branches are merged into main. If merged and `auto_cleanup = true`, it runs cleanup commands then removes the worktree and branch.

## Configuration

Global config at `~/.config/herd/config.toml`, optional per-project `.herd.toml` in repo root.

```toml
[defaults]
main_branch = "main"
agent_command = ["copilot"]
clone_base_dir = "~/src"

[[projects]]
name = "my-project"
remote_url = "git@github.com:user/my-project.git"
checkouts = ['C:\src\my-project']
setup_commands = ["npm install"]

[[projects]]
name = "office-monorepo"
main_branch = "official/hxcore"
working_dir = "libs/core"
admin_required = true
agent_command = ["agency", "copilot"]
max_worktrees = 4
checkouts = ['C:\src\hxcore']
worktree_create_command = ["ox", "worktree", "add"]
cleanup_commands = ["make clean"]
auto_cleanup = true
```

Agent types with resume support:

```toml
[defaults.agent_types.copilot]
name = "copilot"
command = ["copilot"]
resume_args = ["--resume"]
```

See [`config.example.toml`](config.example.toml) for a full annotated example.

## Tech Stack

| Component | Crate | Purpose |
|-----------|-------|---------|
| Async runtime | tokio | All I/O |
| gRPC | tonic + prost | Client-daemon communication |
| TUI | ratatui + crossterm | Dashboard |
| Database | rusqlite (WAL + FTS5) | Persistent state |
| Config | toml + serde | TOML configuration |
| CLI | clap (derive) | Argument parsing |
| Concurrency | dashmap | Lock-free registries |

## Building

```powershell
# Requires protoc on PATH
cargo build
cargo test
```

## Status

Early development. Core modules implemented and tested (110+ tests). Integration wiring in progress.

## Contributing

Contributions welcome. This project is in early development — open an issue before starting major work.

## License

TBD
