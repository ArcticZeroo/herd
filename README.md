# herd

[![Build Status](https://img.shields.io/badge/build-passing-brightgreen)]()
[![License](https://img.shields.io/badge/license-TBD-lightgrey)]()

A daemon + CLI for managing multiple concurrent AI coding agent sessions across projects.

## The Problem

If you run AI coding agents (like GitHub Copilot CLI) across several projects, you've hit this:

- **Terminal tab sprawl** — tabs get lost, misnamed, hard to find
- **Fragile sessions** — terminal crash or machine restart means manually reconstructing everything: reopening tabs, finding the right directory, resuming the right agent
- **No overview** — no central way to see all active tasks across projects
- **Background work requires foreground tabs** — agents need a terminal open to keep running

## How herd Fixes This

- **Daemon-owned PTYs** — a background daemon owns all agent processes via ConPTY. Agents keep running even if you close every terminal window.
- **fzf-style task picker** — `herd` shows all tasks, fuzzy-filter, select one and it opens in Windows Terminal with the agent running
- **Git worktree management** — automatically creates isolated worktrees for each task, detects merged branches, cleans up
- **Session resumption** — tracks Copilot session IDs so you can resume after restarts
- **Windows Terminal integration** — opens split panes: shell on one side, agent relay on the other

## Quick Start

```powershell
# Build (requires protoc)
cargo build --release

# Install locally
.\scripts\install.ps1

# Initialize config
herd init

# Register your first project
cd C:\src\my-project
herd register

# Create a task
herd new "Fix the login bug"

# Launch the task picker (default command)
herd
```

## CLI Commands

```
herd                                    # Interactive task picker (fzf-style)
herd new "description" [-p project]     # Create a new task
herd tasks                              # Interactive task manager
herd config                             # View/manage project configuration
herd open <task-id>                     # Open task in Windows Terminal split
herd attach <task-id>                   # Raw PTY relay to agent
herd list [--project X] [--active]      # List all tasks
herd search <query>                     # Search tasks
herd status                             # Daemon status summary
herd stop <task-id>                     # Stop a task's agent
herd delete <task-id>                   # Delete a task
herd doctor                             # Diagnostic checks
herd init [--force]                     # Initialize configuration
herd register [name] [path]             # Register a project
herd daemon stop|restart|status         # Manage daemon
```

### Task Picker (`herd`)

The default command opens an fzf-style interactive picker:

- **Type** to fuzzy-filter by task name, project, or branch
- **↑/↓** to navigate
- **Enter** to open (auto-starts agent if needed, opens WT split pane)
- **Ctrl+N** to create a new task
- **Esc** to quit

Auto-filters to the current project when run inside a known project directory.

### Task Manager (`herd tasks`)

Interactive task management:

- **[o]pen** — open task (ensures agent running + WT split)
- **[p]ause** — stop the agent
- **[d]elete** — remove the task
- **[m]ark done** — complete the task
- **Type** to filter, **↑/↓** to navigate

### Project Config (`herd config`)

Interactive project configuration viewer:

- View registered projects with their settings
- **[e]dit** — open config file in editor
- **[r]emove** — unregister a project
- **[o]pen** — open config file

## Architecture

4-crate Cargo workspace:

| Crate | Role |
|-------|------|
| `herd-proto` | Protobuf/gRPC definitions (tonic + prost) |
| `herd-core` | Shared types: config schemas, error hierarchy, data models, git detection |
| `herd-daemon` | Background daemon: process management, PTY ownership, SQLite persistence, gRPC server, worktree lifecycle |
| `herd-tui` | CLI binary (`herd`): task picker, task manager, config viewer, PTY relay, Windows Terminal integration |

**Communication:** CLI ↔ Daemon is strictly via gRPC (tonic). `herd-tui` never imports `herd-daemon`.

### PTY Architecture

- Daemon owns agent PTYs via ConPTY (Windows)
- `herd attach <id>` is a raw PTY relay: stdin→daemon→PTY, PTY→daemon→stdout
- Agent output is buffered in scrollback ring buffer — reconnect gets recent history
- Foregrounding opens a native Windows Terminal split pane via `wt.exe`

## Worktree Lifecycle

```
Creating → SettingUp → Ready → InUse → Done → Cleaning → Removed
```

The daemon periodically checks if Done worktrees' branches are merged into main. If merged and `auto_cleanup = true`, it runs cleanup commands then removes the worktree and branch.

## Configuration

Global config at `~/.config/herd/config.toml`. Run `herd init` to create a starter config.

```toml
[defaults]
main_branch = "main"
agent_command = ["copilot"]
clone_base_dir = "~/src"

[[projects]]
name = "my-project"
remote_url = "git@github.com:user/my-project.git"
git_roots = ['C:\src\my-project']
setup_commands = ["npm install"]

[[projects]]
name = "office-monorepo"
main_branch = "official/hxcore"
working_dir = "libs/core"
admin_required = true
agent_command = ["agency", "copilot"]
max_worktrees = 4
git_roots = ['C:\src\hxcore']
worktree_create_command = ["ox", "worktree", "add"]
cleanup_commands = ["make clean"]
auto_cleanup = true
```

See [`config.example.toml`](config.example.toml) for a full annotated example, and [`docs/configuration.md`](docs/configuration.md) for details.

## Tech Stack

| Component | Crate | Purpose |
|-----------|-------|---------|
| Async runtime | tokio | All I/O |
| gRPC | tonic + prost | Client-daemon communication |
| Terminal UI | crossterm | Interactive pickers and views |
| Database | rusqlite (WAL + FTS5) | Persistent state |
| Config | toml + serde | TOML configuration |
| CLI | clap (derive) | Argument parsing |
| Concurrency | dashmap | Lock-free registries |

## Building

```powershell
# Requires protoc on PATH (or set $env:PROTOC)
cargo build
cargo test
```

## Development

```powershell
# Install dev build to local PATH
.\scripts\install.ps1

# Run with debug logging
$env:RUST_LOG="herd=debug"; herd
```

## Status

Early development. Core modules implemented and tested (190+ tests across workspace).

## License

TBD
