//! Dashboard view — the default home screen.
//!
//! Layout:
//! ```text
//! ┌─ herd ─────────────────────────────────────────────────────────┐
//! │ [1] Dashboard  [2] Projects  [/] Search              3 active │
//! ├────────────────────────────────────────────┬───────────────────┤
//! │  ▸ my-project (2 tasks)                    │ Task Details      │
//! │    ● fix-auth     active  running  2m ago  │                   │
//! │    ○ add-tests    paused  idle     1h ago  │ Branch: fix-auth  │
//! │  ▸ other-proj (1 task)                     │ Status: active    │
//! │    ● refactor-db  active  running  5m ago  │ Agent:  running   │
//! │                                            │ Started: 10m ago  │
//! │                                            │                   │
//! ├────────────────────────────────────────────┴───────────────────┤
//! │ [n]ew  [Enter] attach  [p]ause  [d]one  [r]efresh  [?] help  │
//! └───────────────────────────────────────────────────────────────-┘
//! ```

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::model::{AgentStatus, TaskStatus};
use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;

use super::View;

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
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // tab bar
                Constraint::Min(5),   // main content
                Constraint::Length(1), // status / hint bar
            ])
            .split(area);

        // ── Tab bar ─────────────────────────────────────────
        self.render_tab_bar(frame, chunks[0], state, theme);

        // ── Main content: task list + details split ─────────
        let main_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(chunks[1]);

        self.render_task_list(frame, main_chunks[0], state, theme);
        self.render_detail_pane(frame, main_chunks[1], state, theme);

        // ── Hint bar ────────────────────────────────────────
        self.render_hint_bar(frame, chunks[2], theme);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        let flat_tasks = flatten_task_indices(state);
        let task_count = flat_tasks.len();

        match (key.modifiers, key.code) {
            // Navigation
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down) => {
                if task_count > 0 {
                    state.dashboard.selected_index =
                        (state.dashboard.selected_index + 1).min(task_count - 1);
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

            // Actions
            (KeyModifiers::NONE, KeyCode::Enter) => {
                if let Some(task_id) = selected_task_id(state, &flat_tasks) {
                    let _ = action_tx.send(Action::AttachToTask(task_id));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('n')) => {
                let _ = action_tx.send(Action::PushView(super::ViewId::TaskWizard));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('p')) => {
                if let Some(task_id) = selected_task_id(state, &flat_tasks) {
                    let current = state.tasks.iter().find(|t| t.id == task_id);
                    let new_status = match current.map(|t| &t.status) {
                        Some(TaskStatus::Active) => TaskStatus::Paused,
                        Some(TaskStatus::Paused) => TaskStatus::Active,
                        _ => return true,
                    };
                    let _ = action_tx.send(Action::SetTaskStatus(task_id, new_status));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('d')) => {
                if let Some(task_id) = selected_task_id(state, &flat_tasks) {
                    let _ = action_tx.send(Action::SetTaskStatus(task_id, TaskStatus::Done));
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('r')) => {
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
        let mut items: Vec<ListItem> = Vec::new();

        for (project, tasks) in &groups {
            // Project header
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

            // Tasks under project
            for task in tasks {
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
                        if code == &Some(0) { "exited" } else { "failed" }
                    }
                };

                items.push(ListItem::new(Line::from(vec![
                    Span::raw("    "),
                    Span::styled(
                        format!("{status_icon} "),
                        theme.task_status_style(&task.status),
                    ),
                    Span::styled(
                        format!("{:<16}", task.name),
                        ratatui::style::Style::default().fg(theme.fg),
                    ),
                    Span::styled(
                        format!("{:<8}", format!("{:?}", task.status).to_lowercase()),
                        theme.task_status_style(&task.status),
                    ),
                    Span::styled(
                        format!("{:<10}", agent_label),
                        theme.agent_status_style(&task.agent_status),
                    ),
                    Span::styled(task.time_since_activity(), theme.dimmed()),
                ])));
            }
        }

        if items.is_empty() {
            items.push(ListItem::new(Span::styled(
                "  No tasks. Press [n] to create one.",
                theme.dimmed(),
            )));
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Tasks ")
            .border_style(theme.border_style(self.focus == DashboardFocus::TaskList));

        let list = List::new(items)
            .block(block)
            .highlight_style(theme.selected());

        frame.render_widget(list, area);
    }

    fn render_detail_pane(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let flat = flatten_task_indices(state);
        let selected = flat.get(state.dashboard.selected_index);

        let content = if let Some(task_id) = selected {
            if let Some(task) = state.tasks.iter().find(|t| &t.id == task_id) {
                vec![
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
                                AgentStatus::Exited { code } =>
                                    format!("exited ({})", code.map_or("?".into(), |c| c.to_string())),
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
                    Line::from(""),
                    if let Some(desc) = &task.description {
                        Line::from(vec![
                            Span::styled("  ", theme.dimmed()),
                            Span::styled(desc, ratatui::style::Style::default().fg(theme.fg_dim)),
                        ])
                    } else {
                        Line::from("")
                    },
                ]
            } else {
                vec![Line::from(Span::styled("  No task selected", theme.dimmed()))]
            }
        } else {
            vec![Line::from(Span::styled("  No task selected", theme.dimmed()))]
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Details ")
            .border_style(theme.border_style(self.focus == DashboardFocus::Details));

        frame.render_widget(Paragraph::new(content).block(block), area);
    }

    fn render_hint_bar(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let hints = Line::from(vec![
            Span::styled(" [n]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("ew  ", theme.dimmed()),
            Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" attach  ", theme.dimmed()),
            Span::styled("[p]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("ause  ", theme.dimmed()),
            Span::styled("[d]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("one  ", theme.dimmed()),
            Span::styled("[r]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled("efresh  ", theme.dimmed()),
            Span::styled("[?]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" help", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(hints).style(theme.base()), area);
    }
}

/// Build a flat list of task IDs in display order (for index-based selection).
fn flatten_task_indices(state: &AppState) -> Vec<uuid::Uuid> {
    let mut ids = Vec::new();
    for (_, tasks) in state.tasks_by_project() {
        for task in tasks {
            ids.push(task.id);
        }
    }
    ids
}

fn selected_task_id(state: &AppState, flat: &[uuid::Uuid]) -> Option<uuid::Uuid> {
    flat.get(state.dashboard.selected_index).copied()
}
