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

pub(crate) struct TaskItem {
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
            let title = format!("{} [{}] — {}",
                task.name,
                task.branch,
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
    // Layout: header, top-divider, items, bottom-divider, input/filter, footer
    let max_items = (rows as usize).saturating_sub(6);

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
        queue!(stdout, style::Print(padded), ResetColor)?;
        queue!(stdout, style::Print("\r\n"))?;
    }

    for _ in visible.len()..max_items {
        queue!(stdout, style::Print("\r\n"))?;
    }

    // Input / filter line (absolute positioning)
    queue!(stdout,
        cursor::MoveTo(0, rows - 3),
        SetForegroundColor(Color::DarkGrey),
        style::Print(&divider),
        cursor::MoveTo(0, rows - 2),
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
        queue!(stdout, cursor::MoveTo(cursor_col, rows - 2), cursor::Show)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::style::Color;

    fn make_task_item(status: TaskStatus, agent_status: AgentStatus) -> TaskItem {
        TaskItem {
            id: uuid::Uuid::new_v4(),
            name: "Fix login bug".to_string(),
            project_name: "myproject".to_string(),
            branch: "fix-login".to_string(),
            status,
            agent_status,
        }
    }

    #[test]
    fn test_task_item_matches_empty_query() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        assert!(item.matches(""));
    }

    #[test]
    fn test_task_item_matches_by_name() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        assert!(item.matches("login"));
        assert!(item.matches("Fix"));
    }

    #[test]
    fn test_task_item_matches_by_project() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        assert!(item.matches("myproject"));
    }

    #[test]
    fn test_task_item_matches_by_branch() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        assert!(item.matches("fix-log"));
    }

    #[test]
    fn test_task_item_matches_case_insensitive() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        assert!(item.matches("FIX LOGIN"));
        assert!(item.matches("MYPROJECT"));
        assert!(item.matches("FIX-LOGIN"));
    }

    #[test]
    fn test_task_item_no_match() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        assert!(!item.matches("foobar"));
        assert!(!item.matches("nonexistent"));
    }

    #[test]
    fn test_status_display_running() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::Running);
        let (text, color) = item.status_display();
        assert_eq!(text, "● running");
        assert_eq!(color, Color::Green);
    }

    #[test]
    fn test_status_display_active_not_running() {
        let item = make_task_item(TaskStatus::Active, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "○ active");
        assert_eq!(color, Color::Yellow);
    }

    #[test]
    fn test_status_display_paused() {
        let item = make_task_item(TaskStatus::Paused, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "⏸ paused");
        assert_eq!(color, Color::DarkGrey);
    }

    #[test]
    fn test_status_display_done() {
        let item = make_task_item(TaskStatus::Done, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "✓ done");
        assert_eq!(color, Color::Cyan);
    }

    #[test]
    fn test_status_display_failed() {
        let item = make_task_item(TaskStatus::Failed, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "✗ failed");
        assert_eq!(color, Color::Red);
    }

    #[test]
    fn test_status_display_pending() {
        let item = make_task_item(TaskStatus::Pending, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "· pending");
        assert_eq!(color, Color::DarkGrey);
    }

    #[test]
    fn test_status_display_provisioning() {
        let item = make_task_item(TaskStatus::Provisioning, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "⟳ provisioning");
        assert_eq!(color, Color::Yellow);
    }

    #[test]
    fn test_status_display_cancelled() {
        let item = make_task_item(TaskStatus::Cancelled, AgentStatus::NotStarted);
        let (text, color) = item.status_display();
        assert_eq!(text, "✗ cancelled");
        assert_eq!(color, Color::DarkGrey);
    }

    #[test]
    fn test_status_display_running_overrides_status() {
        // Running agent should show "running" regardless of task status
        for status in [TaskStatus::Paused, TaskStatus::Failed, TaskStatus::Pending] {
            let item = make_task_item(status, AgentStatus::Running);
            let (text, color) = item.status_display();
            assert_eq!(text, "● running");
            assert_eq!(color, Color::Green);
        }
    }

    #[test]
    fn test_truncate_str_no_truncation() {
        assert_eq!(truncate_str("hello", 10), "hello");
        assert_eq!(truncate_str("abc", 3), "abc");
    }

    #[test]
    fn test_truncate_str_with_ellipsis() {
        assert_eq!(truncate_str("hello world", 5), "hell…");
        assert_eq!(truncate_str("longname", 4), "lon…");
    }

    #[test]
    fn test_truncate_str_short_max() {
        // max_len <= 3 uses simple truncation without ellipsis
        assert_eq!(truncate_str("hello", 2), "he");
        assert_eq!(truncate_str("hello", 3), "hel");
    }
}
