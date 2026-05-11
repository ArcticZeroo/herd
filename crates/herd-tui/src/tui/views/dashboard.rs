use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use herd_core::model::{AgentStatus, TaskStatus};
use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;
use crate::tui::utils::format_relative_time;

use super::View;

/// Unified item in the flattened dashboard list.
#[derive(Debug, Clone)]
enum DashboardItem {
    Task(uuid::Uuid),
    UnmanagedSession(usize), // index into state.unmanaged_sessions
}

#[derive(Debug, Default)]
pub struct DashboardView {
    focus: DashboardFocus,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum DashboardFocus {
    #[default]
    TaskList,
    Details,
}

impl View for DashboardView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let has_notification = state.notification.is_some();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(if has_notification {
                vec![
                    Constraint::Length(1),      // tab bar
                    Constraint::Min(5),         // main content
                    Constraint::Length(1),       // notification
                    Constraint::Length(1),       // hint bar (always visible)
                ]
            } else {
                vec![
                    Constraint::Length(1),      // tab bar
                    Constraint::Min(5),         // main content
                    Constraint::Length(1),       // hint bar
                ]
            })
            .split(area);

        self.render_tab_bar(frame, chunks[0], state, theme);

        let main_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(chunks[1]);

        self.render_task_list(frame, main_chunks[0], state, theme);
        self.render_detail_pane(frame, main_chunks[1], state, theme);

        if has_notification {
            if let Some(ref notif) = state.notification {
                crate::tui::widgets::NotificationBar::render(frame, chunks[2], notif, theme);
            }
            self.render_hint_bar(frame, chunks[3], state, theme);
        } else {
            self.render_hint_bar(frame, chunks[2], state, theme);
        }
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        let flat_items = flatten_dashboard_items(state);
        let item_count = flat_items.len();

        // ── Delete confirmation mode ──
        if let Some(pending_id) = state.dashboard.confirm_delete {
            match (key.modifiers, key.code) {
                (KeyModifiers::NONE, KeyCode::Char('y') | KeyCode::Char('x') | KeyCode::Delete) => {
                    state.dashboard.confirm_delete = None;
                    let _ = action_tx.send(Action::DeleteTask(pending_id));
                }
                (KeyModifiers::NONE, KeyCode::Char('n') | KeyCode::Esc) => {
                    state.dashboard.confirm_delete = None;
                    let _ = action_tx.send(Action::ShowNotification("Delete cancelled".into()));
                }
                _ => {
                    // Any other key cancels silently
                    state.dashboard.confirm_delete = None;
                }
            }
            return true;
        }

        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down) => {
                if item_count > 0 {
                    state.dashboard.selected_index =
                        (state.dashboard.selected_index + 1).min(item_count - 1);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('k') | KeyCode::Up) => {
                state.dashboard.selected_index = state.dashboard.selected_index.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Tab) => {
                self.focus = match self.focus {
                    DashboardFocus::TaskList => DashboardFocus::Details,
                    DashboardFocus::Details => DashboardFocus::TaskList,
                };
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                if let Some(item) = flat_items.get(state.dashboard.selected_index) {
                    match item {
                        DashboardItem::Task(task_id) => {
                            let _ = action_tx.send(Action::AttachToTask(*task_id));
                        }
                        DashboardItem::UnmanagedSession(idx) => {
                            if let Some(session) = state.unmanaged_sessions.get(*idx) {
                                let _ = action_tx.send(Action::adopt_session(session));
                            }
                        }
                    }
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('t')) => {
                let _ = action_tx.send(Action::PushView(super::ViewId::TaskWizard));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('p')) => {
                if let Some(DashboardItem::Task(task_id)) = flat_items.get(state.dashboard.selected_index) {
                    let current = state.tasks.iter().find(|t| t.id == *task_id);
                    let new_status = match current.map(|t| &t.status) {
                        Some(TaskStatus::Active) => TaskStatus::Paused,
                        Some(TaskStatus::Paused) | Some(TaskStatus::Failed) => TaskStatus::Active,
                        _ => return true,
                    };
                    let _ = action_tx.send(Action::SetTaskStatus(*task_id, new_status));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('d')) => {
                if let Some(DashboardItem::Task(task_id)) = flat_items.get(state.dashboard.selected_index) {
                    let _ = action_tx.send(Action::SetTaskStatus(*task_id, TaskStatus::Done));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('x') | KeyCode::Delete) => {
                if let Some(DashboardItem::Task(task_id)) = flat_items.get(state.dashboard.selected_index) {
                    state.dashboard.confirm_delete = Some(*task_id);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::F(5)) => {
                let _ = action_tx.send(Action::LoadDashboard);
                true
            }
            _ => false,
        }
    }
}

impl DashboardView {
    fn render_tab_bar(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let active_count = state.active_task_count();
        let connected_indicator = if state.connected { "●" } else { "○" };

        let line = Line::from(vec![
            Span::styled(
                format!(" {connected_indicator} "),
                ratatui::style::Style::default().fg(if state.connected {
                    theme.status_active
                } else {
                    theme.status_failed
                }),
            ),
            Span::styled(" [1] Dashboard ", theme.header().add_modifier(Modifier::UNDERLINED)),
            Span::styled("  [2] Projects ", theme.dimmed()),
            Span::styled("  [/] Search ", theme.dimmed()),
            Span::raw("  "),
            Span::styled(
                format!("{active_count} active"),
                ratatui::style::Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        frame.render_widget(Paragraph::new(line).style(theme.header()), area);
    }

    fn render_task_list(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let groups = state.tasks_by_project();
        let selected = state.dashboard.selected_index;
        let mut items: Vec<ListItem> = Vec::new();
        // Tracks which selectable item we're on (skipping headers)
        let mut selectable_idx: usize = 0;

        for (project, tasks) in &groups {
            items.push(ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  ▸ {} ", project.name),
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("({} task{})", tasks.len(), if tasks.len() == 1_usize { "" } else { "s" }),
                    theme.dimmed(),
                ),
            ])));

            for task in tasks {
                let is_selected = selectable_idx == selected;
                selectable_idx += 1;

                let status_icon = match task.status {
                    TaskStatus::Active => "●",
                    TaskStatus::Paused => "○",
                    TaskStatus::Done => "✓",
                    TaskStatus::Failed => "✗",
                    TaskStatus::Pending | TaskStatus::Provisioning => "◌",
                    TaskStatus::Cancelled => "⊘",
                };
                let agent_label = match &task.agent_status {
                    AgentStatus::Running => "running",
                    AgentStatus::Idle => "idle",
                    AgentStatus::NotStarted => "not started",
                    AgentStatus::Exited { code } => {
                        match code {
                            Some(0) | None => "stopped",
                            Some(_) => "crashed",
                        }
                    }
                };

                let pointer = if is_selected { "▸ " } else { "  " };
                let row_style = if is_selected { theme.selected() } else { theme.base() };

                items.push(ListItem::new(Line::from(vec![
                    Span::styled(format!("  {pointer}"), row_style),
                    Span::styled(
                        format!("{status_icon} "),
                        if is_selected { row_style } else { theme.task_status_style(&task.status) },
                    ),
                    Span::styled(
                        &task.name,
                        row_style.fg(theme.fg),
                    ),
                    Span::styled(
                        format!("  {:?}", task.status).to_lowercase(),
                        if is_selected { row_style } else { theme.task_status_style(&task.status) },
                    ),
                    Span::styled(
                        format!("  {}", agent_label),
                        if is_selected { row_style } else { theme.agent_status_style(&task.agent_status) },
                    ),
                    Span::styled(format!("  {}", task.time_since_activity()), row_style.fg(theme.fg_dim)),
                ])).style(row_style));
            }
        }

        if items.is_empty() && state.unmanaged_sessions.is_empty() {
            items.push(ListItem::new(Span::styled(
                format!("  No tasks. Press [{}] to create one.", crate::tui::keybindings::keys::NEW_TASK),
                theme.dimmed(),
            )));
        }

        // Discovered Copilot sessions section
        if !state.unmanaged_sessions.is_empty() {
            items.push(ListItem::new(Line::from(vec![
                Span::styled(
                    "  ▸ Discovered Sessions ",
                    ratatui::style::Style::default()
                        .fg(theme.fg_dim)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("({})", state.unmanaged_sessions.len()),
                    theme.dimmed(),
                ),
            ])));

            for session in &state.unmanaged_sessions {
                let is_selected = selectable_idx == selected;
                selectable_idx += 1;

                let branch_label = session.branch.as_deref().unwrap_or("?");
                let summary_text: String = session
                    .summary
                    .as_deref()
                    .unwrap_or("no summary")
                    .chars()
                    .take(35)
                    .collect();
                let relative_time = format_relative_time(&session.updated_at);

                let pointer = if is_selected { "▸ " } else { "  " };
                let row_style = if is_selected { theme.selected() } else { theme.base() };

                items.push(ListItem::new(Line::from(vec![
                    Span::styled(format!("  {pointer}"), row_style),
                    Span::styled(
                        "📋 ",
                        if is_selected { row_style } else { ratatui::style::Style::default().fg(theme.fg_dim) },
                    ),
                    Span::styled(
                        branch_label,
                        if is_selected { row_style } else { ratatui::style::Style::default().fg(theme.accent) },
                    ),
                    Span::styled(
                        format!("  {summary_text}"),
                        row_style.fg(theme.fg),
                    ),
                    Span::styled(format!("  {relative_time}"), row_style.fg(theme.fg_dim)),
                ])).style(row_style));
            }
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Tasks ")
            .border_style(theme.border_style(self.focus == DashboardFocus::TaskList));

        frame.render_widget(List::new(items).block(block), area);
    }

    fn render_detail_pane(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let flat = flatten_dashboard_items(state);
        let selected = flat.get(state.dashboard.selected_index);

        let content = match selected {
            Some(DashboardItem::Task(task_id)) => {
                if let Some(task) = state.tasks.iter().find(|t| &t.id == task_id) {
                    let mut lines = vec![
                        Line::from(""),
                        Line::from(vec![
                            Span::styled("  Name:   ", theme.dimmed()),
                            Span::styled(&task.name, ratatui::style::Style::default().fg(theme.fg)),
                        ]),
                        Line::from(vec![
                            Span::styled("  Branch: ", theme.dimmed()),
                            Span::styled(
                                &task.branch,
                                ratatui::style::Style::default().fg(theme.accent),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("  Status: ", theme.dimmed()),
                            Span::styled(
                                format!("{:?}", task.status).to_lowercase(),
                                theme.task_status_style(&task.status),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("  Agent:  ", theme.dimmed()),
                            Span::styled(
                                match &task.agent_status {
                                    AgentStatus::Running => "running".to_string(),
                                    AgentStatus::Idle => "idle".to_string(),
                                    AgentStatus::NotStarted => "not started".to_string(),
                                    AgentStatus::Exited { code } => match code {
                                        Some(0) | None => "stopped".to_string(),
                                        Some(c) => format!("crashed (exit code {c})"),
                                    },
                                },
                                theme.agent_status_style(&task.agent_status),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("  Active: ", theme.dimmed()),
                            Span::styled(
                                task.time_since_activity(),
                                ratatui::style::Style::default().fg(theme.fg),
                            ),
                        ]),
                    ];
                    // Show status message (e.g. spawn failure reason) if present
                    if let Some(ref msg) = task.status_message {
                        lines.push(Line::from(""));
                        lines.push(Line::from(vec![
                            Span::styled("  ⚠  ", ratatui::style::Style::default().fg(theme.status_failed)),
                            Span::styled(msg.as_str(), ratatui::style::Style::default().fg(theme.status_failed)),
                        ]));
                    }
                    lines.push(Line::from(""));
                    if let Some(desc) = &task.description {
                        // Wrap description text — push each line separately
                        let prefix = "  ";
                        lines.push(Line::from(Span::styled(
                            format!("{prefix}{desc}"),
                            ratatui::style::Style::default().fg(theme.fg_dim),
                        )));
                    }
                    lines
                } else {
                    vec![Line::from(Span::styled("  No task selected", theme.dimmed()))]
                }
            }
            Some(DashboardItem::UnmanagedSession(idx)) => {
                if let Some(session) = state.unmanaged_sessions.get(*idx) {
                    let mut lines = vec![
                        Line::from(""),
                        Line::from(vec![
                            Span::styled("  📋 Unmanaged Copilot Session", ratatui::style::Style::default()
                                .fg(theme.fg_dim)
                                .add_modifier(Modifier::BOLD)),
                        ]),
                        Line::from(""),
                        Line::from(vec![
                            Span::styled("  ID:     ", theme.dimmed()),
                            Span::styled(&session.id[..8.min(session.id.len())], ratatui::style::Style::default().fg(theme.fg)),
                        ]),
                        Line::from(vec![
                            Span::styled("  Branch: ", theme.dimmed()),
                            Span::styled(
                                session.branch.as_deref().unwrap_or("?"),
                                ratatui::style::Style::default().fg(theme.accent),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("  CWD:    ", theme.dimmed()),
                            Span::styled(&session.cwd, ratatui::style::Style::default().fg(theme.fg)),
                        ]),
                        Line::from(vec![
                            Span::styled("  Updated:", theme.dimmed()),
                            Span::styled(
                                format!(" {}", format_relative_time(&session.updated_at)),
                                ratatui::style::Style::default().fg(theme.fg),
                            ),
                        ]),
                    ];
                    if let Some(ref repo) = session.repository {
                        lines.push(Line::from(vec![
                            Span::styled("  Repo:   ", theme.dimmed()),
                            Span::styled(repo, ratatui::style::Style::default().fg(theme.fg)),
                        ]));
                    }
                    lines.push(Line::from(""));
                    if let Some(ref summary) = session.summary {
                        lines.push(Line::from(vec![
                            Span::styled("  ", theme.dimmed()),
                            Span::styled(summary.as_str(), ratatui::style::Style::default().fg(theme.fg_dim)),
                        ]));
                    }
                    lines.push(Line::from(""));
                    lines.push(Line::from(vec![
                        Span::styled("  Press ", theme.dimmed()),
                        Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                        Span::styled(" to adopt this session as a herd task", theme.dimmed()),
                    ]));
                    lines
                } else {
                    vec![Line::from(Span::styled("  No session selected", theme.dimmed()))]
                }
            }
            None => {
                vec![Line::from(Span::styled("  No task selected", theme.dimmed()))]
            }
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Details ")
            .border_style(theme.border_style(self.focus == DashboardFocus::Details));

        frame.render_widget(Paragraph::new(content).block(block).wrap(ratatui::widgets::Wrap { trim: false }), area);
    }

    fn render_hint_bar(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        // Show confirmation prompt if pending delete
        if let Some(task_id) = state.dashboard.confirm_delete {
            let task_name = state.tasks.iter()
                .find(|t| t.id == task_id)
                .map(|t| t.name.as_str())
                .unwrap_or("task");
            let confirm = Line::from(vec![
                Span::styled(" ⚠ Delete \"", ratatui::style::Style::default().fg(theme.notification_warning)),
                Span::styled(task_name, ratatui::style::Style::default().fg(theme.notification_warning).add_modifier(Modifier::BOLD)),
                Span::styled("\"?  ", ratatui::style::Style::default().fg(theme.notification_warning)),
                Span::styled("[y]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" yes  ", theme.dimmed()),
                Span::styled("[n]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" no", theme.dimmed()),
            ]);
            frame.render_widget(Paragraph::new(confirm).style(theme.base()), area);
            return;
        }

        use crate::tui::keybindings::keys as K;
        let flat = flatten_dashboard_items(state);
        let selected = flat.get(state.dashboard.selected_index);
        let is_session = matches!(selected, Some(DashboardItem::UnmanagedSession(_)));
        let enter_label = if is_session { " adopt  " } else { " attach  " };

        // Dynamic pause/resume label based on selected task's state
        let pause_resume_label = match selected {
            Some(DashboardItem::Task(task_id)) => {
                match state.tasks.iter().find(|t| t.id == *task_id).map(|t| &t.status) {
                    Some(TaskStatus::Paused) => " resume  ",
                    Some(TaskStatus::Failed) => " retry  ",
                    _ => " pause  ",
                }
            }
            _ => " pause  ",
        };

        let hints = Line::from(vec![
            Span::styled(format!(" [{}]", K::NEW_TASK), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" new task  ", theme.dimmed()),
            Span::styled(format!("[{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(enter_label, theme.dimmed()),
            Span::styled(format!("[{}]", K::PAUSE_RESUME), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(pause_resume_label, theme.dimmed()),
            Span::styled(format!("[{}]", K::MARK_DONE), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" done  ", theme.dimmed()),
            Span::styled(format!("[{}]", K::DELETE_TASK), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" delete  ", theme.dimmed()),
            Span::styled(format!("[{}]", K::REFRESH), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" refresh  ", theme.dimmed()),
            Span::styled(format!("[{}]", K::HELP), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" help  ", theme.dimmed()),
            Span::styled(format!("[{}]", K::QUIT), ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" quit", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(hints).style(theme.base()), area);
    }
}

fn flatten_dashboard_items(state: &AppState) -> Vec<DashboardItem> {
    let mut items = Vec::new();
    for (_, tasks) in state.tasks_by_project() {
        for task in tasks {
            items.push(DashboardItem::Task(task.id));
        }
    }
    for (idx, _) in state.unmanaged_sessions.iter().enumerate() {
        items.push(DashboardItem::UnmanagedSession(idx));
    }
    items
}
