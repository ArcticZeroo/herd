//! fzf-style interactive task picker using crossterm.
//!
//! Displays a filterable list of tasks grouped by project.
//! Enter opens the selected task (ensuring agent is running).
//! Ctrl+N creates a new task.
//! Esc/Ctrl+C quits.

use std::io::{self, Write};

use anyhow::{Context, Result};
use crossterm::{
    cursor, execute, queue,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    style::{self, Color, SetForegroundColor, ResetColor},
    terminal::{self, Clear, ClearType},
};

use herd_core::model::{Project, Task, TaskId, TaskStatus};

use crate::client::{DaemonClient, DaemonConfig};
use crate::daemon_lifecycle::{self, DaemonStatus};
use crate::terminal as wt;

/// A picker item combining task + project info for display.
pub(crate) struct PickerItem {
    task_id: TaskId,
    task_name: String,
    project_name: String,
    branch: String,
    status: TaskStatus,
    agent_running: bool,
}

impl PickerItem {
    fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let q = query.to_lowercase();
        self.task_name.to_lowercase().contains(&q)
            || self.project_name.to_lowercase().contains(&q)
            || self.branch.to_lowercase().contains(&q)
    }
}

/// Run the interactive task picker. Returns when user selects a task or quits.
pub async fn run_picker(endpoint: &str) -> Result<()> {
    // Ensure daemon is running
    match daemon_lifecycle::ensure_daemon(endpoint).await {
        Ok(DaemonStatus::Ready) => {}
        Ok(DaemonStatus::Started) => {
            eprintln!("Started herd daemon.");
        }
        Ok(DaemonStatus::Restarted) => {
            eprintln!("Restarted daemon (updated to v{}).", env!("CARGO_PKG_VERSION"));
        }
        Ok(DaemonStatus::VersionMismatch { daemon_version, our_version, active_agents }) => {
            eprintln!(
                "⚠  Daemon v{} is outdated (you have v{}), but {} active agent(s) prevent restart.",
                daemon_version, our_version, active_agents
            );
        }
        Ok(DaemonStatus::ClientOutdated { daemon_version, our_version }) => {
            eprintln!(
                "⚠  Your CLI (v{}) is older than the daemon (v{}). Consider updating.",
                our_version, daemon_version
            );
        }
        Err(e) => {
            anyhow::bail!("Could not start daemon: {e}");
        }
    }

    let config = DaemonConfig { endpoint: endpoint.to_string() };
    let client = DaemonClient::connect(config).await?;

    // Fetch tasks and projects
    let projects = client.list_projects().await.unwrap_or_default();
    let tasks = client.list_tasks(None).await.unwrap_or_default();

    if tasks.is_empty() {
        eprintln!("No tasks found. Use `herd new` to create one.");
        return Ok(());
    }

    // Build picker items
    let items = build_picker_items(&tasks, &projects);

    // Detect current project from cwd
    let cwd = std::env::current_dir().ok();
    let current_project = cwd.as_ref().and_then(|cwd| {
        let cwd_str = cwd.to_string_lossy().to_lowercase();
        projects.iter().find(|p| {
            // Match if cwd is inside any of the project's known paths
            // Simple heuristic: project name appears in cwd path
            cwd_str.contains(&p.name.to_lowercase())
        }).map(|p| p.name.clone())
    });

    // Run the interactive picker
    let selected = run_interactive_picker(&items, current_project.as_deref())?;

    match selected {
        PickerResult::Selected(task_id) => {
            let task = tasks.iter().find(|t| t.id == task_id)
                .context("selected task not found")?;
            let project = projects.iter().find(|p| p.id == task.project_id);

            // Ensure agent is running
            ensure_agent_running(&client, task).await?;

            // Open in Windows Terminal
            let worktree_path = task.worktree_path.as_deref().unwrap_or(".");
            let title = format!("{} [{}] — {}",
                task.name,
                task.branch,
                project.map(|p| p.name.as_str()).unwrap_or("unknown"),
            );
            let herd_exe = wt::herd_exe_path()?;
            wt::open_in_wt(
                &task.id.to_string(),
                worktree_path,
                &title,
                &herd_exe.to_string_lossy(),
                &client.endpoint(),
            )?;
            eprintln!("Opened terminal for: {}", task.name);
        }
        PickerResult::CreateNew => {
            eprintln!("Use `herd new` to create a task.");
        }
        PickerResult::Cancelled => {}
    }

    Ok(())
}

/// Ensure the agent for a task is running. If not, start it via StartTask.
async fn ensure_agent_running(client: &DaemonClient, task: &Task) -> Result<()> {
    match task.status {
        TaskStatus::Active => {
            // Check if agent is actually running
            if !matches!(task.agent_status, herd_core::model::AgentStatus::Running) {
                eprintln!("Starting agent...");
                client.set_task_status(task.id, TaskStatus::Active).await?;
            }
        }
        TaskStatus::Paused | TaskStatus::Failed => {
            eprintln!("Resuming agent...");
            client.set_task_status(task.id, TaskStatus::Active).await?;
        }
        TaskStatus::Pending | TaskStatus::Provisioning => {
            eprintln!("Starting task...");
            client.set_task_status(task.id, TaskStatus::Active).await?;
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn build_picker_items(tasks: &[Task], projects: &[Project]) -> Vec<PickerItem> {
    tasks.iter().map(|t| {
        let project_name = projects.iter()
            .find(|p| p.id == t.project_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "?".to_string());
        let agent_running = matches!(t.agent_status, herd_core::model::AgentStatus::Running);
        PickerItem {
            task_id: t.id,
            task_name: t.name.clone(),
            project_name,
            branch: t.branch.clone(),
            status: t.status.clone(),
            agent_running,
        }
    }).collect()
}

enum PickerResult {
    Selected(TaskId),
    CreateNew,
    Cancelled,
}

fn run_interactive_picker(items: &[PickerItem], default_filter: Option<&str>) -> Result<PickerResult> {
    let mut query = default_filter.unwrap_or("").to_string();
    let mut selected_idx: usize = 0;
    let mut stdout = io::stdout();

    terminal::enable_raw_mode()?;
    execute!(stdout, terminal::EnterAlternateScreen, cursor::Hide)?;

    let result = picker_loop(&mut stdout, items, &mut query, &mut selected_idx);

    execute!(stdout, cursor::Show, terminal::LeaveAlternateScreen)?;
    terminal::disable_raw_mode()?;

    result
}

fn picker_loop(
    stdout: &mut io::Stdout,
    items: &[PickerItem],
    query: &mut String,
    selected_idx: &mut usize,
) -> Result<PickerResult> {
    loop {
        // Filter items
        let filtered: Vec<usize> = items.iter().enumerate()
            .filter(|(_, item)| item.matches(query))
            .map(|(i, _)| i)
            .collect();

        // Clamp selection
        if filtered.is_empty() {
            *selected_idx = 0;
        } else if *selected_idx >= filtered.len() {
            *selected_idx = filtered.len() - 1;
        }

        draw_picker(stdout, items, &filtered, query, *selected_idx)?;

        // Handle input
        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match (key.modifiers, key.code) {
                (KeyModifiers::NONE, KeyCode::Esc) |
                (KeyModifiers::CONTROL, KeyCode::Char('c')) => {
                    return Ok(PickerResult::Cancelled);
                }
                (KeyModifiers::CONTROL, KeyCode::Char('n')) => {
                    return Ok(PickerResult::CreateNew);
                }
                (KeyModifiers::NONE, KeyCode::Enter) => {
                    if let Some(&item_idx) = filtered.get(*selected_idx) {
                        return Ok(PickerResult::Selected(items[item_idx].task_id));
                    }
                }
                (KeyModifiers::NONE, KeyCode::Up) |
                (KeyModifiers::CONTROL, KeyCode::Char('p')) => {
                    if *selected_idx > 0 {
                        *selected_idx -= 1;
                    }
                }
                (KeyModifiers::NONE, KeyCode::Down) => {
                    if *selected_idx + 1 < filtered.len() {
                        *selected_idx += 1;
                    }
                }
                (KeyModifiers::NONE, KeyCode::Backspace) => {
                    query.pop();
                    *selected_idx = 0;
                }
                (KeyModifiers::CONTROL, KeyCode::Char('u')) => {
                    query.clear();
                    *selected_idx = 0;
                }
                (KeyModifiers::NONE, KeyCode::Char(c)) |
                (KeyModifiers::SHIFT, KeyCode::Char(c)) => {
                    query.push(c);
                    *selected_idx = 0;
                }
                _ => {}
            }
        }
    }
}

fn draw_picker(
    stdout: &mut io::Stdout,
    items: &[PickerItem],
    filtered: &[usize],
    query: &str,
    selected: usize,
) -> Result<()> {
    let (cols, rows) = terminal::size()?;
    // Layout: header, top-divider, items, bottom-divider, input, footer
    let max_items = (rows as usize).saturating_sub(6);

    queue!(stdout, cursor::MoveTo(0, 0), Clear(ClearType::All))?;

    // Header
    queue!(stdout,
        SetForegroundColor(Color::Cyan),
        style::Print("  herd — task picker"),
        ResetColor,
        style::Print(format!("  ({} tasks)\r\n", filtered.len())),
    )?;

    // Divider
    queue!(stdout, SetForegroundColor(Color::DarkGrey))?;
    let divider: String = "─".repeat(cols as usize);
    queue!(stdout, style::Print(&divider), style::Print("\r\n"), ResetColor)?;

    // Items (show a window around the selected index)
    let start = if selected >= max_items {
        selected - max_items + 1
    } else {
        0
    };
    let visible = &filtered[start..filtered.len().min(start + max_items)];

    for (display_idx, &item_idx) in visible.iter().enumerate() {
        let actual_idx = start + display_idx;
        let item = &items[item_idx];
        let is_selected = actual_idx == selected;

        if is_selected {
            queue!(stdout,
                SetForegroundColor(Color::Black),
                style::SetBackgroundColor(Color::Cyan),
            )?;
        }

        // Status indicator
        let status_char = match (&item.status, item.agent_running) {
            (_, true) => "●",
            (TaskStatus::Active, false) => "○",
            (TaskStatus::Paused, _) => "⏸",
            (TaskStatus::Done, _) => "✓",
            (TaskStatus::Failed, _) => "✗",
            _ => "·",
        };

        // Format the line
        let name_width = 40.min(cols as usize / 3);
        let project_width = 20.min(cols as usize / 5);
        let branch_width = 30.min(cols as usize / 4);

        let name = truncate_str(&item.task_name, name_width);
        let project = truncate_str(&item.project_name, project_width);
        let branch = truncate_str(&item.branch, branch_width);

        let line = format!(
            " {status_char} {name:<name_width$}  {project:<project_width$}  {branch}",
            name_width = name_width,
            project_width = project_width,
        );
        // Pad to full width to fill the selection highlight
        let padded = format!("{:<width$}", line, width = cols as usize);
        queue!(stdout, style::Print(padded))?;

        if is_selected {
            queue!(stdout, ResetColor)?;
        }
        queue!(stdout, style::Print("\r\n"))?;
    }

    // Pad remaining lines
    let used = visible.len();
    for _ in used..max_items {
        queue!(stdout, style::Print("\r\n"))?;
    }

    // Input line (row = rows - 3 for divider, rows - 2 for input)
    queue!(stdout,
        cursor::MoveTo(0, rows - 3),
        SetForegroundColor(Color::DarkGrey),
        style::Print(&divider),
        cursor::MoveTo(0, rows - 2),
        ResetColor,
        SetForegroundColor(Color::Green),
        style::Print("❯ "),
        ResetColor,
        style::Print(query),
    )?;

    // Footer (last row)
    queue!(stdout,
        cursor::MoveTo(0, rows - 1),
        SetForegroundColor(Color::DarkGrey),
        style::Print("  enter: open  ctrl+n: new task  esc: quit  ↑↓: navigate"),
        ResetColor,
    )?;

    // Position cursor at end of query on the input line (one above footer)
    let cursor_col = 2 + query.len() as u16;
    let input_row = rows - 2;
    queue!(stdout, cursor::MoveTo(cursor_col, input_row), cursor::Show)?;

    stdout.flush()?;
    Ok(())
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else if max_len > 3 {
        format!("{}…", &s[..max_len - 1])
    } else {
        s[..max_len].to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_truncate_str() {
        assert_eq!(truncate_str("hello", 10), "hello");
        assert_eq!(truncate_str("hello world", 5), "hell…");
        assert_eq!(truncate_str("ab", 2), "ab");
    }

    #[test]
    fn test_picker_item_matches() {
        let item = PickerItem {
            task_id: uuid::Uuid::new_v4(),
            task_name: "Fix login bug".to_string(),
            project_name: "myproject".to_string(),
            branch: "fix-login".to_string(),
            status: TaskStatus::Active,
            agent_running: true,
        };
        assert!(item.matches(""));
        assert!(item.matches("login"));
        assert!(item.matches("myproject"));
        assert!(item.matches("fix-log"));
        assert!(!item.matches("foobar"));
    }

    #[test]
    fn test_picker_item_matches_case_insensitive() {
        let item = PickerItem {
            task_id: uuid::Uuid::new_v4(),
            task_name: "Fix Login Bug".to_string(),
            project_name: "MyProject".to_string(),
            branch: "fix-LOGIN".to_string(),
            status: TaskStatus::Active,
            agent_running: false,
        };
        assert!(item.matches("fix login"));
        assert!(item.matches("MYPROJECT"));
        assert!(item.matches("FIX-login"));
    }

    #[test]
    fn test_picker_item_matches_special_chars() {
        let item = PickerItem {
            task_id: uuid::Uuid::new_v4(),
            task_name: "fix/issue#42".to_string(),
            project_name: "my-project_v2".to_string(),
            branch: "feature/auth-oauth2.0".to_string(),
            status: TaskStatus::Pending,
            agent_running: false,
        };
        assert!(item.matches("#42"));
        assert!(item.matches("my-project_v2"));
        assert!(item.matches("oauth2.0"));
        assert!(!item.matches("oauth3"));
    }

    #[test]
    fn test_build_picker_items_maps_correctly() {
        use herd_core::model::{Project, AgentStatus};

        let project = Project::new("testproject");
        let project_id = project.id;

        let mut task = Task::new("My Task", project_id, "feat-branch");
        task.status = TaskStatus::Active;
        task.agent_status = AgentStatus::Running;

        let items = build_picker_items(&[task.clone()], &[project]);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].task_name, "My Task");
        assert_eq!(items[0].project_name, "testproject");
        assert_eq!(items[0].branch, "feat-branch");
        assert!(items[0].agent_running);
        assert_eq!(items[0].task_id, task.id);
    }

    #[test]
    fn test_build_picker_items_unknown_project() {
        let task = Task::new("Orphan Task", uuid::Uuid::new_v4(), "main");
        let items = build_picker_items(&[task], &[]);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].project_name, "?");
    }

    #[test]
    fn test_build_picker_items_multiple_tasks() {
        use herd_core::model::Project;

        let p1 = Project::new("alpha");
        let p2 = Project::new("beta");

        let t1 = Task::new("Task A", p1.id, "branch-a");
        let t2 = Task::new("Task B", p2.id, "branch-b");
        let t3 = Task::new("Task C", p1.id, "branch-c");

        let items = build_picker_items(&[t1, t2, t3], &[p1, p2]);

        assert_eq!(items.len(), 3);
        assert_eq!(items[0].project_name, "alpha");
        assert_eq!(items[1].project_name, "beta");
        assert_eq!(items[2].project_name, "alpha");
    }

    #[test]
    fn test_filtering_empty_query_matches_all() {
        use herd_core::model::Project;

        let project = Project::new("proj");
        let t1 = Task::new("Task A", project.id, "main");
        let t2 = Task::new("Task B", project.id, "dev");

        let items = build_picker_items(&[t1, t2], &[project]);
        let filtered: Vec<_> = items.iter().filter(|i| i.matches("")).collect();
        assert_eq!(filtered.len(), 2);
    }

    #[test]
    fn test_filtering_partial_match_on_branch() {
        use herd_core::model::Project;

        let project = Project::new("proj");
        let t1 = Task::new("Task A", project.id, "feature/login");
        let t2 = Task::new("Task B", project.id, "bugfix/crash");

        let items = build_picker_items(&[t1, t2], &[project]);
        let filtered: Vec<_> = items.iter().filter(|i| i.matches("login")).collect();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].task_name, "Task A");
    }

    #[test]
    fn test_filtering_no_match() {
        use herd_core::model::Project;

        let project = Project::new("proj");
        let t1 = Task::new("Task A", project.id, "main");

        let items = build_picker_items(&[t1], &[project]);
        let filtered: Vec<_> = items.iter().filter(|i| i.matches("zzzzz")).collect();
        assert_eq!(filtered.len(), 0);
    }
}
