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
| `Tab`            | Toggle focus between list and details |
| `Enter`          | Attach to task / adopt unmanaged session |
| `t`              | New task (opens wizard)               |
| `p`              | Pause / resume task                   |
| `d`              | Mark task done                        |
| `x` / `Delete`   | Delete task                          |
| `F5`             | Refresh dashboard                     |

**Global keys (available in all views):**

| Key              | Action                                |
|------------------|---------------------------------------|
| `1`              | Switch to Dashboard                   |
| `2`              | Switch to Project Browser             |
| `←` / `→`       | Switch between Dashboard and Projects |
| `/`              | Open Task Search                      |
| `?`              | Open Help                             |
| `l`              | Open Log Viewer                       |
| `Esc`            | Close overlay / go back               |
| `q` / `Ctrl+C`  | Quit TUI (agents keep running!)       |

### Task Search (overlay)

Press `/` to open an fzf-style search across all tasks — name,
description, and branch. Powered by SQLite FTS5, it covers both active and
archived tasks. Use filter tabs to narrow results.

| Key              | Action                                |
|------------------|---------------------------------------|
| *type*           | Filter by query text                  |
| `Backspace`      | Edit query                            |
| `Tab`            | Cycle filter tabs: All → Mine → Discovered |
| `↑` / `↓`       | Navigate results                      |
| `Enter`          | Attach to selected task or adopt session |
| `Esc`            | Close search                          |

**Filter tabs:**
- **All** — all managed tasks
- **Mine** — tasks you created
- **Discovered** — unmanaged Copilot sessions found on disk

### Task Wizard (multi-step)

Press `t` to create a new task. The wizard walks through three steps:

1. **Select project** — choose from your configured projects
   (`j`/`k` or `↑`/`↓` to navigate, `Enter` to select).
2. **Pick or create a branch** — type to filter existing branches or create a new one
   (`j`/`k` or `↑`/`↓` to navigate, type to filter, `Enter` to select).
3. **Optional initial prompt** — if provided, the agent starts working
   immediately after creation. Press `Enter` to confirm.

`Esc` cancels the wizard. `Shift+Tab` goes back to the previous step.

### Project Browser

Press `2` (or `→` from Dashboard) for a tree view of Projects → Git Roots →
Worktrees. Use it to see which git roots have available capacity and to navigate
to specific worktrees.

| Key              | Action                                |
|------------------|---------------------------------------|
| `j`/`k` or `↑`/`↓` | Navigate tree                     |
| `Enter`          | Expand / collapse project; lazy-detect worktrees |
| `t`              | New task wizard                       |
| `n`              | Register new project                  |
| `a`              | Add git root to project               |
| `F5`             | Refresh                               |

### Agent Attach

Select a task and press `Enter` to see a stripped-ANSI preview of recent agent
output (from the scrollback buffer).

| Key              | Action                                |
|------------------|---------------------------------------|
| `o`              | Open in native Windows Terminal       |
| `f`              | Toggle follow mode                    |
| `j` / `↓`       | Scroll down                           |
| `k` / `↑`       | Scroll up                             |
| `g`              | Jump to top                           |
| `Shift+G`        | Jump to bottom                        |

### Log Viewer

Press `l` to view action logs.

| Key              | Action                                |
|------------------|---------------------------------------|
| `j` / `↓`       | Scroll down                           |
| `k` / `↑`       | Scroll up                             |
| `PageDown` / `PageUp` | Page scroll                      |
| `g`              | Jump to top                           |
| `Shift+G`        | Jump to bottom                        |

### Session Adopt

When selecting a discovered (unmanaged) Copilot session from the Dashboard or
Search, the Session Adopt overlay opens.

| Key              | Action                                |
|------------------|---------------------------------------|
| `j`/`k` or `↑`/`↓` | Navigate sessions                 |
| *type*           | Filter sessions                       |
| `Enter`          | Adopt selected session                |
| `Esc`            | Close                                 |

---

## Workflows

### Starting a new coding task

```
1. herd                          # launch TUI
2. t                             # new task
3. Select your project
4. Pick or create a branch
5. Type an initial prompt         # e.g. "Implement the login page"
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
1. t                             # new task
2. Select project
3. Pick the existing branch       # e.g. feature/new-api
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
