//! Interactive task management view for `herd tasks`.
//!
//! Displays all tasks with status indicators and supports
//! pause, delete, and open actions via keyboard shortcuts.

use std::io::{self, Write};

use anyhow::{Context, Result};
use crossterm::{
    cursor, execute, queue,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    style::{self, Color, SetForegroundColor, ResetColor},
    terminal::{self, Clear, ClearType},
};

use herd_core::model::{AgentStatus, TaskId, TaskStatus};

use crate::client::{DaemonClient, DaemonConfig};
use crate::daemon_lifecycle::{self, DaemonStatus};

struct TaskItem {
    id: TaskId,
    name: String,
    project_name: String,
    branch: String,
    status: TaskStatus,
    agent_status: AgentStatus,
}

impl TaskItem {
    fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let q = query.to_lowercase();
        self.name.to_lowercase().contains(&q)
            || self.project_name.to_lowercase().contains(&q)
            || self.branch.to_lowercase().contains(&q)
    }

    fn status_display(&self) -> (&str, Color) {
        match (&self.status, &self.agent_status) {
            (_, AgentStatus::Running) => ("● running", Color::Green),
            (TaskStatus::Active, _) => ("○ active", Color::Yellow),
            (TaskStatus::Paused, _) => ("⏸ paused", Color::DarkGrey),
            (TaskStatus::Done, _) => ("✓ done", Color::Cyan),
            (TaskStatus::Failed, _) => ("✗ failed", Color::Red),
            (TaskStatus::Pending, _) => ("· pending", Color::DarkGrey),
            (TaskStatus::Provisioning, _) => ("⟳ provisioning", Color::Yellow),
            (TaskStatus::Cancelled, _) => ("✗ cancelled", Color::DarkGrey),
        }
    }
}

/// Run the interactive task manager.
pub async fn run_tasks(endpoint: &str) -> Result<()> {
    // Ensure daemon
    match daemon_lifecycle::ensure_daemon(endpoint).await {
        Ok(DaemonStatus::Ready | DaemonStatus::Started | DaemonStatus::Restarted) => {}
        Ok(DaemonStatus::VersionMismatch { .. }) | Ok(DaemonStatus::ClientOutdated { .. }) => {}
        Err(e) => anyhow::bail!("Could not reach daemon: {e}"),
    }

    let config = DaemonConfig { endpoint: endpoint.to_string() };
    let client = DaemonClient::connect(config).await?;

    let projects = client.list_projects().await.unwrap_or_default();
    let tasks = client.list_tasks(None).await.unwrap_or_default();

    if tasks.is_empty() {
        eprintln!("No tasks found.");
        return Ok(());
    }

    let items: Vec<TaskItem> = tasks.iter().map(|t| {
        let project_name = projects.iter()
            .find(|p| p.id == t.project_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "?".to_string());
        TaskItem {
            id: t.id,
            name: t.name.clone(),
            project_name,
            branch: t.branch.clone(),
            status: t.status.clone(),
            agent_status: t.agent_status.clone(),
        }
    }).collect();

    let action = run_interactive(&items)?;

    match action {
        TaskAction::Pause(id) => {
            client.set_task_status(id, TaskStatus::Paused).await?;
            eprintln!("Paused task.");
        }
        TaskAction::Delete(id) => {
            client.delete_task(id).await?;
            eprintln!("Deleted task.");
        }
        TaskAction::Open(id) => {
            // Re-fetch the task for up-to-date info
            let task = client.get_task(id).await?
                .context("task not found")?;
            let project = projects.iter().find(|p| p.id == task.project_id);

            // Ensure agent is running
            if !matches!(task.agent_status, AgentStatus::Running) {
                client.set_task_status(id, TaskStatus::Active).await?;
            }

            let worktree_path = task.worktree_path.as_deref().unwrap_or(".");
            let title = format!("{} — {}",
                task.name,
                project.map(|p| p.name.as_str()).unwrap_or("?"),
            );
            let herd_exe = crate::terminal::herd_exe_path()?;
            crate::terminal::open_in_wt(
                &task.id.to_string(),
                worktree_path,
                &title,
                &herd_exe.to_string_lossy(),
                endpoint,
            )?;
            eprintln!("Opened terminal for: {}", task.name);
        }
        TaskAction::Done(id) => {
            client.set_task_status(id, TaskStatus::Done).await?;
            eprintln!("Marked task as done.");
        }
        TaskAction::Cancelled => {}
    }

    Ok(())
}

enum TaskAction {
    Pause(TaskId),
    Delete(TaskId),
    Open(TaskId),
    Done(TaskId),
    Cancelled,
}

fn run_interactive(items: &[TaskItem]) -> Result<TaskAction> {
    let mut query = String::new();
    let mut selected: usize = 0;
    let mut stdout = io::stdout();

    terminal::enable_raw_mode()?;
    execute!(stdout, terminal::EnterAlternateScreen, cursor::Hide)?;

    let result = task_loop(&mut stdout, items, &mut query, &mut selected);

    execute!(stdout, cursor::Show, terminal::LeaveAlternateScreen)?;
    terminal::disable_raw_mode()?;

    result
}

fn task_loop(
    stdout: &mut io::Stdout,
    items: &[TaskItem],
    query: &mut String,
    selected: &mut usize,
) -> Result<TaskAction> {
    loop {
        let filtered: Vec<usize> = items.iter().enumerate()
            .filter(|(_, item)| item.matches(query))
            .map(|(i, _)| i)
            .collect();

        if filtered.is_empty() {
            *selected = 0;
        } else if *selected >= filtered.len() {
            *selected = filtered.len() - 1;
        }

        draw_tasks(stdout, items, &filtered, query, *selected)?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match (key.modifiers, key.code) {
                (KeyModifiers::NONE, KeyCode::Esc) |
                (KeyModifiers::CONTROL, KeyCode::Char('c')) => {
                    return Ok(TaskAction::Cancelled);
                }
                (KeyModifiers::NONE, KeyCode::Up) => {
                    if *selected > 0 { *selected -= 1; }
                }
                (KeyModifiers::NONE, KeyCode::Down) => {
                    if *selected + 1 < filtered.len() { *selected += 1; }
                }
                (KeyModifiers::NONE, KeyCode::Char('p')) if query.is_empty() => {
                    if let Some(&idx) = filtered.get(*selected) {
                        return Ok(TaskAction::Pause(items[idx].id));
                    }
                }
                (KeyModifiers::NONE, KeyCode::Char('d')) if query.is_empty() => {
                    if let Some(&idx) = filtered.get(*selected) {
                        return Ok(TaskAction::Delete(items[idx].id));
                    }
                }
                (KeyModifiers::NONE, KeyCode::Char('o') | KeyCode::Enter) if query.is_empty() => {
                    if let Some(&idx) = filtered.get(*selected) {
                        return Ok(TaskAction::Open(items[idx].id));
                    }
                }
                (KeyModifiers::NONE, KeyCode::Enter) => {
                    // Enter with a query acts as "accept filter" — clear query and stay
                    // Actually if filtering, enter should open the selected item
                    if let Some(&idx) = filtered.get(*selected) {
                        return Ok(TaskAction::Open(items[idx].id));
                    }
                }
                (KeyModifiers::NONE, KeyCode::Char('m')) if query.is_empty() => {
                    if let Some(&idx) = filtered.get(*selected) {
                        return Ok(TaskAction::Done(items[idx].id));
                    }
                }
                (KeyModifiers::NONE, KeyCode::Backspace) => {
                    query.pop();
                    *selected = 0;
                }
                (KeyModifiers::CONTROL, KeyCode::Char('u')) => {
                    query.clear();
                    *selected = 0;
                }
                (KeyModifiers::NONE, KeyCode::Char('/')) if query.is_empty() => {
                    // Enter filter mode — '/' starts typing
                    // Actually we just always type, so this is a no-op
                }
                (KeyModifiers::NONE, KeyCode::Char(c)) |
                (KeyModifiers::SHIFT, KeyCode::Char(c)) => {
                    query.push(c);
                    *selected = 0;
                }
                _ => {}
            }
        }
    }
}

fn draw_tasks(
    stdout: &mut io::Stdout,
    items: &[TaskItem],
    filtered: &[usize],
    query: &str,
    selected: usize,
) -> Result<()> {
    let (cols, rows) = terminal::size()?;
    let max_items = (rows as usize).saturating_sub(5);

    queue!(stdout, cursor::MoveTo(0, 0), Clear(ClearType::All))?;

    // Header
    queue!(stdout,
        SetForegroundColor(Color::Cyan),
        style::Print("  herd tasks"),
        ResetColor,
        style::Print(format!("  ({} tasks)\r\n", filtered.len())),
    )?;

    let divider: String = "─".repeat(cols as usize);
    queue!(stdout,
        SetForegroundColor(Color::DarkGrey),
        style::Print(&divider),
        style::Print("\r\n"),
        ResetColor,
    )?;

    let start = if selected >= max_items { selected - max_items + 1 } else { 0 };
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

        let (status_text, status_color) = item.status_display();
        let name_width = 35.min(cols as usize / 3);
        let project_width = 18.min(cols as usize / 5);
        let branch_width = 25.min(cols as usize / 4);
        let status_width = 15;

        let name = truncate_str(&item.name, name_width);
        let project = truncate_str(&item.project_name, project_width);
        let branch = truncate_str(&item.branch, branch_width);

        // For selected items, use the selection color; otherwise use status color
        if !is_selected {
            queue!(stdout, SetForegroundColor(status_color))?;
        }

        let line = format!(
            " {status_text:<status_width$} {name:<name_width$}  {project:<project_width$}  {branch}",
            status_width = status_width,
            name_width = name_width,
            project_width = project_width,
        );
        let padded = format!("{:<width$}", line, width = cols as usize);
        queue!(stdout, style::Print(padded))?;

        if is_selected {
            queue!(stdout, ResetColor)?;
        } else {
            queue!(stdout, ResetColor)?;
        }
        queue!(stdout, style::Print("\r\n"))?;
    }

    for _ in visible.len()..max_items {
        queue!(stdout, style::Print("\r\n"))?;
    }

    // Input / filter line
    queue!(stdout,
        SetForegroundColor(Color::DarkGrey),
        style::Print(&divider),
        style::Print("\r\n"),
        ResetColor,
    )?;

    if query.is_empty() {
        queue!(stdout,
            SetForegroundColor(Color::DarkGrey),
            style::Print("  type to filter"),
            ResetColor,
        )?;
    } else {
        queue!(stdout,
            SetForegroundColor(Color::Green),
            style::Print("❯ "),
            ResetColor,
            style::Print(query),
        )?;
    }

    // Footer with available actions
    queue!(stdout,
        cursor::MoveTo(0, rows - 1),
        SetForegroundColor(Color::DarkGrey),
        style::Print("  [o]pen  [p]ause  [d]elete  [m]ark done  ↑↓ navigate  esc quit"),
        ResetColor,
    )?;

    if !query.is_empty() {
        let cursor_col = 2 + query.len() as u16;
        let input_row = 2 + max_items as u16 + 1;
        queue!(stdout, cursor::MoveTo(cursor_col, input_row), cursor::Show)?;
    }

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
