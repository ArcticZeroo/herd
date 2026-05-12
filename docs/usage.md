# Usage Guide

This guide covers day-to-day usage of herd. It assumes you've already
[installed](../README.md) herd and [configured](configuration.md) at least one
project. For internals, see [architecture.md](architecture.md).

---

## The Two Binaries

### `herd-daemon` — background service

```powershell
herd-daemon start [--port 50051] [--config path] [--foreground]
```

The daemon owns all agent processes and PTYs, persists state to SQLite, and
keeps agents running even when every terminal window is closed.

The daemon is auto-started by `herd` when needed — you rarely need to manage
it directly. Use `herd daemon stop|restart|status` for daemon management.

### `herd` — CLI client

```powershell
herd                                    # Interactive task picker
herd new "Fix login bug" [-p project]   # Create a new task
herd tasks                              # Interactive task manager
herd config                             # View/manage project config
herd open <task-id>                     # Open in Windows Terminal split
herd attach <task-id>                   # Raw PTY relay to agent
herd list [--project X] [--active]      # List all tasks
herd search <query>                     # Search tasks
```

---

## Core Workflows

### Starting a new coding task

```
1. herd new "Implement the login page"   # creates task in auto-detected project
2. herd                                   # opens picker, select the new task
   → Windows Terminal opens with shell + agent
```

Or from the picker directly:
```
1. herd                                   # opens picker
2. Ctrl+N                                 # prompted to create new task
```

### Resuming work after a break

```
1. herd                                   # opens task picker
2. Type to filter, arrow to select
3. Enter                                  # agent auto-resumes, WT split opens
```

If your machine restarted, the daemon starts automatically and the agent
resumes its Copilot session.

### Running multiple tasks simultaneously

Create multiple tasks across different projects. Each task gets its own
worktree and agent process, running independently in the daemon. No terminal
tabs needed — agents run in the background. Switch between them from the picker.

### Checking on background agents

```powershell
herd list --active                      # quick summary
herd tasks                              # interactive view with status
```

### Cleaning up finished work

From `herd tasks`:
- **[m]** to mark a task as done
- **[d]** to delete a task

**If `auto_cleanup = true`** and the branch is merged, herd automatically:

1. Runs your configured `cleanup_commands` (e.g., copy build artifacts).
2. Removes the worktree.
3. Deletes the local branch.

---

## Interactive Views

### Task Picker (`herd`)

The default command. Shows all tasks in an fzf-style filterable list.

| Key           | Action                         |
|---------------|--------------------------------|
| *type*        | Fuzzy filter                   |
| `↑` / `↓`    | Navigate                       |
| `Enter`       | Open selected task             |
| `Ctrl+N`      | Create new task                |
| `Ctrl+U`      | Clear filter                   |
| `Backspace`   | Delete filter char             |
| `Esc`         | Quit                           |

**Auto-detection:** When run inside a known project directory, the filter
is pre-populated with the project name.

**Opening a task:**
- Ensures the agent is running (starts it if paused/stopped)
- Opens Windows Terminal with split panes:
  - **Left:** PowerShell in the worktree directory
  - **Right:** `herd attach` — raw relay to the agent

### Task Manager (`herd tasks`)

Interactive task management with keyboard shortcuts.

| Key           | Action                         |
|---------------|--------------------------------|
| *type*        | Filter tasks                   |
| `↑` / `↓`    | Navigate                       |
| `o` / `Enter` | Open task (same as picker)    |
| `p`           | Pause task (stops agent)       |
| `m`           | Mark task as done              |
| `d`           | Delete task                    |
| `Ctrl+U`      | Clear filter                   |
| `Esc`         | Quit                           |

**Note:** Shortcuts `o`, `p`, `m`, `d` only work when the filter is empty
(to avoid conflicts with typing).

### Config Viewer (`herd config`)

View and manage registered projects.

| Key           | Action                         |
|---------------|--------------------------------|
| `↑` / `↓`    | Navigate projects              |
| `e` / `Enter` | Open config file in editor    |
| `r`           | Remove project                 |
| `o`           | Open config file path          |
| `Esc`         | Quit                           |

---

## Status Indicators

| Icon | Meaning               |
|------|-----------------------|
| `●`  | Agent running         |
| `○`  | Task active (no agent)|
| `⏸`  | Paused                |
| `✓`  | Done                  |
| `✗`  | Failed / Cancelled    |
| `·`  | Pending               |

---

## Windows Terminal Integration

```powershell
herd open <task-id>
```

This opens Windows Terminal with:

- **Left pane:** PowerShell in the worktree directory
- **Right pane:** `herd attach <task-id>` — raw relay to the agent
- **Tab title:** includes task name, branch, and project

You get native terminal rendering of the agent's UI — no emulation needed.

---

## Tips

- **Closing terminals doesn't stop agents.** They run in the daemon process.
- **You can close ALL terminal windows.** Agents keep working.
- **`herd new` is smart.** Auto-detects project from current directory.
- **Agents auto-start when you open a task.** No need to manually resume.
- **Use `herd tasks` for cleanup.** Mark done, delete, or pause agents.
- **Each task is fully isolated.** Separate worktree, separate agent, separate branch.

---

## Troubleshooting

| Problem                | Fix                                                                 |
|------------------------|---------------------------------------------------------------------|
| Daemon not running     | It auto-starts. Try `herd daemon restart` or check `herd doctor`    |
| Can't connect          | Check the port (default 50051); try `herd daemon status`            |
| Agent not starting     | Verify `agent_command` in config points to a valid binary           |
| Worktree creation fails| Check git repo permissions and disk space                           |
| Version mismatch       | Run `herd daemon restart` to update the daemon                      |

Run `herd doctor` for a comprehensive diagnostic check.

For deeper technical details, see [architecture.md](architecture.md).
