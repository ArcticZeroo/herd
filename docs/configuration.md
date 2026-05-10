# Configuration Reference

Herd is configured through a single TOML file that defines your projects, agent commands, and worktree behavior. This document covers every configuration option available.

## Overview

### Config file location

| Platform | Path |
|----------|------|
| Linux / macOS | `~/.config/herd/config.toml` |
| Windows | `%APPDATA%\herd\config.toml` |

Create the file manually if it doesn't exist:

```bash
# Linux / macOS
mkdir -p ~/.config/herd
touch ~/.config/herd/config.toml

# Windows (PowerShell)
New-Item -ItemType Directory -Force "$env:APPDATA\herd"
New-Item -ItemType File "$env:APPDATA\herd\config.toml"
```

### Resolution order

Configuration is resolved in layers. Later layers override earlier ones:

1. **`[defaults]`** — base values that apply to every project.
2. **`[[projects]]`** — per-project overrides defined in the global config file.
3. **`.herd.toml`** — an optional file in a repository's root that overrides both of the above for that specific repo.

When a field is set at multiple layers, the most specific value wins. Fields that are `None` / omitted at a higher layer fall through to the layer below.

---

## Quick Start

A minimal config that registers a single project:

```toml
[defaults]
main_branch = "main"

[[projects]]
name = "my-app"
git_roots = ["~/src/my-app"]
```

This tells herd:

- The default branch is `main`.
- There is one project called `my-app` located at `~/src/my-app`.
- The default agent command (`copilot`) will be used.

---

## Full Reference

### `[defaults]` section

The `[defaults]` section sets base values inherited by every project unless explicitly overridden.

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `main_branch` | `String` | `"main"` | The primary branch name used for worktree operations (e.g., creating branches from, detecting merged worktrees). |
| `agent_command` | `String[]` | `["copilot"]` | The command (and arguments) used to launch an agent session. |
| `setup_commands` | `String[]` | `[]` | Shell commands to run inside a worktree after it is created (e.g., dependency installs, build steps). |
| `clone_base_dir` | `Path` | `"~/src"` | Base directory where herd clones repositories that aren't already checked out locally. |
| `admin_required` | `bool` | `false` | When `true`, herd requests elevated (administrator) privileges before performing worktree operations. Relevant on Windows where symlinks may require admin rights. |
| `max_worktrees` | `u32 \| null` | `null` (unlimited) | Maximum number of worktrees herd will maintain simultaneously. When the cap is reached, new worktree creation is blocked until existing ones are removed. |
| `auto_cleanup` | `bool` | `false` | When `true`, herd automatically removes worktrees whose branches have been merged into the main branch. |
| `working_dir` | `Path \| null` | `null` (repo root) | A subdirectory relative to the worktree root where agents should start. Useful for monorepos where work happens inside a specific package. |
| `agent_types` | `Map<String, AgentTypeConfig>` | `{}` | Named agent configurations. Lets you define multiple agent backends (e.g., Copilot, Claude) and reference them by name. See [Agent Types](#agent-types). |

#### Example

```toml
[defaults]
main_branch = "main"
agent_command = ["copilot"]
setup_commands = ["npm install"]
clone_base_dir = "~/src"
admin_required = false
max_worktrees = 8
auto_cleanup = true
working_dir = "packages/core"
```

---

### `[[projects]]` section

Each `[[projects]]` entry registers a project with herd. Every field except `name` is optional — omitted fields inherit from `[defaults]`.

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `name` | `String` | *(required)* | A unique identifier for the project. Used in CLI commands to target this project. |
| `remote_url` | `String \| null` | `null` | Git remote URL. When set, herd can auto-clone the repo if no local checkout exists. |
| `main_branch` | `String \| null` | inherits default | Overrides `defaults.main_branch` for this project. |
| `setup_commands` | `String[] \| null` | inherits default | Overrides `defaults.setup_commands` for this project. |
| `agent_command` | `String[] \| null` | inherits default | Overrides `defaults.agent_command` for this project. |
| `agent_type` | `String \| null` | `null` | Name of a configured agent type (from `defaults.agent_types`) to use for this project. |
| `working_dir` | `Path \| null` | inherits default | Subdirectory within the worktree where the agent should run. |
| `admin_required` | `bool \| null` | inherits default | Whether elevated privileges are needed for this project's worktree operations. |
| `max_worktrees` | `u32 \| null` | inherits default | Maximum concurrent worktrees for this project. |
| `git_roots` | `Path[]` | `[]` | List of existing local git root paths for this project. Herd uses these as the source repository for worktree operations. |
| `clone_base_dir` | `Path \| null` | inherits default | Override the directory where this project is cloned. |
| `worktree_create_command` | `String[] \| null` | `null` (use git) | Custom command to create worktrees instead of the built-in `git worktree add`. Receives branch and path arguments. |
| `worktree_remove_command` | `String[] \| null` | `null` (use git) | Custom command to remove worktrees instead of the built-in `git worktree remove`. |
| `cleanup_commands` | `String[] \| null` | `null` | Shell commands to run inside a worktree *before* it is removed. Use for teardown tasks like stopping services or removing generated files. |
| `auto_cleanup` | `bool \| null` | inherits default | Overrides `defaults.auto_cleanup` for this project. |

#### Example

```toml
[[projects]]
name = "backend-api"
remote_url = "git@github.com:acme/backend-api.git"
main_branch = "develop"
setup_commands = ["cargo build"]
agent_command = ["claude-code"]
max_worktrees = 4
git_roots = ["~/src/backend-api"]
cleanup_commands = ["docker compose down"]
auto_cleanup = true
```

---

### `AgentTypeConfig`

Agent types let you define named agent configurations that can be referenced across projects.

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `name` | `String` | *(required)* | Display name of the agent type. |
| `command` | `String[]` | *(required)* | The command and arguments to launch this agent. |
| `resume_args` | `String[] \| null` | `null` | Additional arguments appended to `command` when resuming an existing agent session rather than starting a new one. |
| `env` | `Map<String, String> \| null` | `null` | Environment variables to set when launching this agent. |
| `session_id_pattern` | `String \| null` | `null` | Regex with one capture group to extract session IDs from agent output. Built-in agents (copilot, claude) have baked-in patterns. |

Agent types are defined inside `[defaults.agent_types]` as named sub-tables:

```toml
[defaults.agent_types.copilot]
name = "GitHub Copilot"
command = ["copilot"]
resume_args = ["--resume"]

[defaults.agent_types.claude]
name = "Claude Code"
command = ["claude-code"]
resume_args = ["--continue"]
env = { CLAUDE_MODEL = "claude-sonnet-4-20250514" }
```

---

## Per-Project Config (`.herd.toml`)

Any repository can include a `.herd.toml` file at its root. This file uses the same fields as a `[[projects]]` entry and is merged on top of the global configuration for that project.

This is useful for:

- Keeping project-specific settings in the repo itself (version-controlled).
- Letting contributors share a common herd configuration without editing their global config.

### Format

```toml
# .herd.toml (in repository root)
main_branch = "develop"
setup_commands = ["make deps", "make build"]
agent_command = ["copilot"]
working_dir = "src/app"
max_worktrees = 6
auto_cleanup = true
cleanup_commands = ["make clean"]
```

> **Note:** The `name`, `remote_url`, and `git_roots` fields are ignored in `.herd.toml` — they only make sense in the global config.

### Merge behavior

Fields set in `.herd.toml` replace (not merge with) the corresponding field from the global config. For example, if the global config sets `setup_commands = ["npm install"]` and `.herd.toml` sets `setup_commands = ["yarn install"]`, the result is `["yarn install"]` — the lists are not concatenated.

---

## Agent Types

Agent types let you configure multiple AI coding agents and switch between them.

### Defining agent types

```toml
[defaults.agent_types.copilot]
name = "GitHub Copilot"
command = ["copilot"]
resume_args = ["--resume"]

[defaults.agent_types.claude]
name = "Claude Code"
command = ["claude-code", "--dangerously-skip-permissions"]
resume_args = ["--continue"]
env = { CLAUDE_MODEL = "claude-sonnet-4-20250514" }

[defaults.agent_types.aider]
name = "Aider"
command = ["aider", "--yes"]
env = { OPENAI_API_KEY = "sk-..." }
# Custom regex to extract session IDs from agent output (one capture group required)
session_id_pattern = "Session: (\\S+)"
```

### Resume support

The `resume_args` field enables session resumption. When herd detects an existing agent session for a worktree, it appends `resume_args` to `command` instead of starting fresh. This avoids losing context when an agent is restarted.

### Session detection

herd automatically detects session IDs from agent output to enable resumption:

- **Built-in agents** (`copilot`, `claude`) have baked-in detection patterns — no configuration needed.
- **Custom agents** can provide a `session_id_pattern` regex with exactly one capture group. herd scans the agent's stdout for matches and stores the captured session ID.
- **Agents without detection**: If no pattern is configured and the agent type isn't built-in, session detection is skipped. The agent will always start fresh (no resumption).

If `resume_args` is not set, the agent is always started with a clean session.

### Environment variables

The `env` map injects environment variables into the agent's process. Use this for API keys, model selection, or feature flags that the agent reads from the environment.

```toml
[defaults.agent_types.claude]
name = "Claude Code"
command = ["claude-code"]
env = { ANTHROPIC_API_KEY = "sk-ant-...", CLAUDE_MODEL = "claude-sonnet-4-20250514" }
```

---

## Worktree Configuration

Herd uses git worktrees to give each agent an isolated working copy. You can customize how worktrees are created, removed, and cleaned up.

### Custom create/remove commands

If the default `git worktree add` / `git worktree remove` behavior doesn't fit your workflow, provide custom commands:

```toml
[[projects]]
name = "legacy-app"
git_roots = ["~/src/legacy-app"]
worktree_create_command = ["./scripts/create-worktree.sh"]
worktree_remove_command = ["./scripts/remove-worktree.sh"]
```

### Cleanup commands

`cleanup_commands` run inside the worktree directory before it is removed. Use these for teardown steps:

```toml
[[projects]]
name = "web-platform"
git_roots = ["~/src/web-platform"]
cleanup_commands = [
  "docker compose down --remove-orphans",
  "rm -rf node_modules/.cache",
]
```

### Auto-cleanup

When `auto_cleanup` is enabled, herd periodically checks whether a worktree's branch has been merged into `main_branch`. If it has, herd runs `cleanup_commands` (if any) and then removes the worktree automatically.

```toml
[defaults]
auto_cleanup = true

[[projects]]
name = "api-server"
git_roots = ["~/src/api-server"]
auto_cleanup = false   # disable for this project
```

### Worktree cap

`max_worktrees` prevents runaway worktree creation. When the limit is reached, new worktree requests are rejected until existing worktrees are removed.

```toml
[defaults]
max_worktrees = 10

[[projects]]
name = "small-tool"
git_roots = ["~/src/small-tool"]
max_worktrees = 2   # tighter limit for this project
```

---

## Monorepo Configuration

For monorepos where agents should operate in a specific subdirectory, use `working_dir`:

```toml
[[projects]]
name = "frontend"
git_roots = ["~/src/monorepo"]
working_dir = "packages/frontend"

[[projects]]
name = "backend"
git_roots = ["~/src/monorepo"]
working_dir = "packages/backend"
agent_command = ["copilot"]
```

Both projects share the same checkout but agents start in different subdirectories. Each project can have its own agent command, setup commands, and worktree limits.

### Admin mode (Windows)

On Windows, git worktrees that use symlinks may require administrator privileges. Set `admin_required = true` to have herd request elevation:

```toml
[[projects]]
name = "windows-app"
git_roots = ["C:\\src\\windows-app"]
admin_required = true
```

---

## Examples

### Simple single project

A minimal setup for one project using the default Copilot agent:

```toml
[defaults]
main_branch = "main"

[[projects]]
name = "my-app"
git_roots = ["~/src/my-app"]
setup_commands = ["npm install"]
auto_cleanup = true
```

### Multiple projects with different agents

Two projects, each using a different AI agent:

```toml
[defaults]
main_branch = "main"
clone_base_dir = "~/src"
auto_cleanup = true
max_worktrees = 8

[defaults.agent_types.copilot]
name = "GitHub Copilot"
command = ["copilot"]
resume_args = ["--resume"]

[defaults.agent_types.claude]
name = "Claude Code"
command = ["claude-code"]
resume_args = ["--continue"]
env = { CLAUDE_MODEL = "claude-sonnet-4-20250514" }

[[projects]]
name = "web-frontend"
remote_url = "git@github.com:acme/web-frontend.git"
git_roots = ["~/src/web-frontend"]
agent_command = ["copilot"]
setup_commands = ["npm ci", "npm run build"]

[[projects]]
name = "ml-pipeline"
remote_url = "git@github.com:acme/ml-pipeline.git"
git_roots = ["~/src/ml-pipeline"]
agent_command = ["claude-code"]
setup_commands = ["pip install -e '.[dev]'"]
max_worktrees = 3
```

### Enterprise monorepo with custom tooling

A large monorepo with multiple sub-projects, custom worktree scripts, and cleanup hooks:

```toml
[defaults]
main_branch = "trunk"
agent_command = ["copilot"]
clone_base_dir = "~/work"
auto_cleanup = true
max_worktrees = 12
setup_commands = ["./tools/bootstrap.sh"]

[[projects]]
name = "platform-ui"
git_roots = ["~/work/platform"]
working_dir = "apps/ui"
setup_commands = ["pnpm install --filter @platform/ui..."]
cleanup_commands = ["pnpm run clean"]
worktree_create_command = ["./tools/worktree-create.sh"]
worktree_remove_command = ["./tools/worktree-remove.sh"]
max_worktrees = 6

[[projects]]
name = "platform-api"
git_roots = ["~/work/platform"]
working_dir = "services/api"
setup_commands = ["./gradlew :services:api:build"]
cleanup_commands = ["docker compose -f services/api/docker-compose.yml down"]
max_worktrees = 4

[[projects]]
name = "platform-infra"
git_roots = ["~/work/platform"]
working_dir = "infra"
agent_command = ["claude-code"]
setup_commands = ["terraform init"]
max_worktrees = 2
admin_required = true
```

### Multi-root setup

A project with multiple local git roots (e.g., separate directories for different tasks or machines synced via a shared filesystem):

```toml
[defaults]
main_branch = "main"
agent_command = ["copilot"]

[[projects]]
name = "shared-lib"
remote_url = "git@github.com:acme/shared-lib.git"
git_roots = [
  "~/src/shared-lib",
  "~/work/shared-lib-review",
  "/mnt/shared/shared-lib",
]
setup_commands = ["make deps"]
auto_cleanup = true
max_worktrees = 5
clone_base_dir = "~/src"
```

Herd can use any of the listed git roots as the base repository for worktree operations. This is useful when you maintain separate clones for different workflows (e.g., one for active development, one for code review).
