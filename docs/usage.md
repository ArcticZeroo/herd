# Usage Guide

This guide covers day-to-day usage of herd. It assumes you've already
[installed](../README.md) herd and [configured](configuration.md) at least one
project. For internals, see [architecture.md](architecture.md).

---

## The Two Binaries

### `herd-daemon` — background service

```bash
herd-daemon start [--port 50051] [--config path] [--foreground]
herd-daemon stop
herd-daemon status
```

The daemon owns all agent processes and PTYs, persists state to SQLite, and
keeps agents running even when every terminal window is closed.

### `herd` — TUI client and CLI

```bash
herd                                    # Launch TUI dashboard
herd attach <task-id>                   # Raw PTY relay to agent
herd open <task-id> [--worktree path]   # Open in Windows Terminal split pane
herd list [--project X] [--active]      # List all tasks
```

---

## TUI Views and Navigation

### Dashboard (default view)

The dashboard shows all tasks grouped by project.

| Area         | Content                                                  |
|--------------|----------------------------------------------------------|
| Left panel   | Task list with status indicators                         |
| Right panel  | Task detail — branch, worktree path, agent status, times |

**Status indicators:**

| Icon | Meaning |
|------|---------|
| 🟢   | Active  |
| 🟡   | Paused  |
| ⚪   | Pending |
| 🔴   | Failed  |
| ✅   | Done    |

**Keybindings:**

| Key              | Action                                |
|------------------|---------------------------------------|
| `j`/`k` or `↑`/`↓` | Navigate tasks                    |
| `Enter`          | View task detail / foreground         |
| `n`              | New task (opens wizard)               |
| `/`              | Search tasks                          |
| `p`              | Project browser                       |
| `o`              | Open task in Windows Terminal          |
| `d`              | Mark task done                        |
| `q`              | Quit TUI (agents keep running!)       |
| `?`              | Help                                  |

### Task Search (overlay)

Press `/` to open an fzf-style fuzzy search across all tasks — name,
description, and branch. Powered by SQLite FTS5, it covers both active and
archived tasks.

- `Enter` — select result
- `Esc` — cancel

### Task Wizard (multi-step)

Press `n` to create a new task. The wizard walks through four steps:

1. **Select project** — choose from your configured projects.
2. **Choose mode:**
   - *New branch from main* (default) — for new feature work.
   - *Existing branch* — for code review or collaboration.
   - *Specific commit* — for debugging or investigation.
3. **Optional initial prompt** — if provided, the agent starts working
   immediately after creation.
4. **Confirm** — the daemon creates a worktree and starts the agent.

### Project Browser

Press `p` for a tree view of Projects → Checkouts → Worktrees. Use it to see
which checkouts have available capacity and to navigate to specific worktrees.

### Agent View

Select a task and press `Enter` to see a stripped-ANSI preview of recent agent
output (from the scrollback buffer). Press `o` to open in native Windows
Terminal for full interaction with the agent's TUI.

---

## Workflows

### Starting a new coding task

```
1. herd                          # launch TUI
2. n                             # new task
3. Select your project
4. Choose "New branch from main"
5. Type an initial prompt         # e.g. "Implement the login page"
6. Confirm
```

Herd creates a worktree and starts the agent. You can watch it work, or close
the TUI and check back later.

### Resuming work after a break

```
1. herd                          # launch TUI
2. / to search, or scroll to your task
3. o to open in Windows Terminal
```

You get a split pane with a shell and the agent. If the agent was idle, it's
right where you left it. If your machine restarted, the agent resumes its
Copilot session automatically.

### Running multiple tasks simultaneously

Create multiple tasks across different projects. Each task gets its own
worktree and agent process and runs independently in the background — no need
to keep tabs open. Switch between them from the TUI dashboard.

### Checking on background agents

From any terminal:

```bash
herd list --active
```

Or open the TUI dashboard for the full view. Agent output is buffered in a
scrollback ring buffer so you never miss anything.

### Cleaning up finished work

Mark a task as Done from the TUI (press `d`).

**If `auto_cleanup = true`** and the branch is merged, herd automatically:

1. Runs your configured `cleanup_commands` (e.g., copy build artifacts).
2. Removes the worktree.
3. Deletes the local branch.

**If `auto_cleanup = false`**, herd notifies you and you can clean up manually.

### Code review workflow

```
1. n                             # new task
2. Select project
3. Choose "Existing branch"
4. Enter the branch name          # e.g. feature/new-api
```

Herd fetches the branch if needed, creates a worktree, and starts the agent.
You can then ask the agent to review the code.

### Windows Terminal integration

```bash
herd open <task-id>
```

This opens Windows Terminal with:

- **Left pane:** PowerShell in the worktree directory.
- **Right pane:** `herd attach <task-id>` — raw relay to the agent.

You get native terminal rendering of the agent's TUI — no emulation needed.

---

## Tips

- **Closing the TUI doesn't stop agents.** They run in the daemon process.
- **You can close ALL terminal windows.** Agents keep working.
- **Use initial prompts for fire-and-forget tasks.** Create a task with a
  prompt, close the TUI, check back later.
- **Search works across archived tasks too.** Find old work easily with `/`.
- **Each task is fully isolated.** Separate worktree, separate agent, separate
  branch.

---

## Troubleshooting

| Problem                | Fix                                                                 |
|------------------------|---------------------------------------------------------------------|
| Daemon not running     | `herd-daemon start --foreground` to see startup logs                |
| Can't connect          | Check the port (default 50051); ensure the daemon is running        |
| Agent not starting     | Verify `agent_command` in config points to a valid binary           |
| Worktree creation fails| Check git repo permissions and disk space                           |

For deeper technical details, see [architecture.md](architecture.md).
