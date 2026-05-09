use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::client::CreateTaskRequest;
use crate::tui::actions::Action;
use crate::tui::state::{AppState, WizardStep};
use crate::tui::theme::Theme;

use super::View;

#[derive(Debug, Default)]
pub struct TaskWizardView;

impl View for TaskWizardView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let panel = centered_rect(60, 70, area);

        let step = state.task_wizard.step;

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(5), Constraint::Length(1)])
            .split(panel);

        let steps = [
            WizardStep::SelectProject,
            WizardStep::ConfigureBranch,
            WizardStep::TaskDetails,
            WizardStep::Confirm,
        ];
        let step_spans: Vec<Span> = steps
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                let style = if *s == step {
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else if (*s as usize) < (step as usize) {
                    ratatui::style::Style::default().fg(theme.status_done)
                } else {
                    theme.dimmed()
                };
                vec![
                    Span::styled(format!(" {}. {} ", i + 1, s.title()), style),
                    Span::raw(if i < 3 { " → " } else { "" }),
                ]
            })
            .collect();

        let step_block = Block::default()
            .borders(Borders::ALL)
            .title(" New Task ")
            .border_style(theme.border_style(true));
        frame.render_widget(
            Paragraph::new(Line::from(step_spans)).block(step_block),
            chunks[0],
        );

        let content_block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} ", step.title()))
            .border_style(theme.border_style(true));

        match step {
            WizardStep::SelectProject => {
                if state.projects.is_empty() {
                    let content = vec![
                        Line::from(""),
                        Line::from(Span::styled(
                            "  No projects registered yet.",
                            ratatui::style::Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
                        )),
                        Line::from(""),
                        Line::from(Span::styled(
                            "  Register a project first:",
                            theme.dimmed(),
                        )),
                        Line::from(Span::styled(
                            "    1. Press Esc to go back",
                            theme.dimmed(),
                        )),
                        Line::from(Span::styled(
                            "    2. Switch to Projects view (press 2)",
                            theme.dimmed(),
                        )),
                        Line::from(Span::styled(
                            "    3. Press 'n' to add a new project",
                            theme.dimmed(),
                        )),
                    ];
                    frame.render_widget(
                        Paragraph::new(content).block(content_block),
                        chunks[1],
                    );
                } else {
                    let items: Vec<ListItem> = state
                        .projects
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let selected = state.task_wizard.selected_project == Some(i);
                            let icon = if selected { "▸" } else { " " };
                            let style = if selected { theme.selected() } else { theme.base() };
                            ListItem::new(Line::from(vec![
                                Span::styled(format!("  {icon} "), style),
                                Span::styled(&p.name, style.add_modifier(Modifier::BOLD)),
                                Span::styled(
                                    format!("  {}", p.remote_url.as_deref().unwrap_or("(local)")),
                                    style.fg(theme.fg_dim),
                                ),
                            ]))
                        })
                        .collect();
                    frame.render_widget(List::new(items).block(content_block), chunks[1]);
                }
            }
            WizardStep::ConfigureBranch => {
                let content = vec![
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("  Branch name: ", theme.dimmed()),
                        Span::styled(
                            &state.task_wizard.branch_name,
                            ratatui::style::Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::UNDERLINED),
                        ),
                        Span::styled("▎", ratatui::style::Style::default().fg(theme.accent)),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  A git worktree will be created for this branch.",
                        theme.dimmed(),
                    )),
                ];
                frame.render_widget(
                    Paragraph::new(content).block(content_block),
                    chunks[1],
                );
            }
            WizardStep::TaskDetails => {
                let content = vec![
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("  Task name:     ", theme.dimmed()),
                        Span::styled(
                            &state.task_wizard.task_name,
                            ratatui::style::Style::default().fg(theme.fg),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled("  Description:   ", theme.dimmed()),
                        Span::styled(
                            &state.task_wizard.description,
                            ratatui::style::Style::default().fg(theme.fg),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled("  Agent command: ", theme.dimmed()),
                        Span::styled(
                            if state.task_wizard.agent_command.is_empty() {
                                "(default)"
                            } else {
                                &state.task_wizard.agent_command
                            },
                            ratatui::style::Style::default().fg(theme.fg_dim),
                        ),
                    ]),
                ];
                frame.render_widget(
                    Paragraph::new(content).block(content_block),
                    chunks[1],
                );
            }
            WizardStep::Confirm => {
                let project_name = state
                    .task_wizard
                    .selected_project
                    .and_then(|i| state.projects.get(i))
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");

                let content = vec![
                    Line::from(""),
                    Line::from(Span::styled("  Summary:", ratatui::style::Style::default().fg(theme.accent).add_modifier(Modifier::BOLD))),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("  Project:  ", theme.dimmed()),
                        Span::styled(project_name, ratatui::style::Style::default().fg(theme.fg)),
                    ]),
                    Line::from(vec![
                        Span::styled("  Branch:   ", theme.dimmed()),
                        Span::styled(&state.task_wizard.branch_name, ratatui::style::Style::default().fg(theme.accent)),
                    ]),
                    Line::from(vec![
                        Span::styled("  Name:     ", theme.dimmed()),
                        Span::styled(&state.task_wizard.task_name, ratatui::style::Style::default().fg(theme.fg)),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  Press Enter to create, Esc to cancel.",
                        ratatui::style::Style::default().fg(theme.status_active),
                    )),
                ];
                frame.render_widget(
                    Paragraph::new(content).block(content_block),
                    chunks[1],
                );
            }
        }

        let hints = Line::from(vec![
            Span::styled(" [Tab]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" next  ", theme.dimmed()),
            Span::styled("[Shift+Tab]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" prev  ", theme.dimmed()),
            Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
            Span::styled(" cancel", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(hints).style(theme.base()), chunks[2]);
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        let step = state.task_wizard.step;

        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Tab) => {
                if let Some(next) = step.next() {
                    state.task_wizard.step = next;
                }
                true
            }
            (KeyModifiers::SHIFT, KeyCode::BackTab) => {
                if let Some(prev) = step.prev() {
                    state.task_wizard.step = prev;
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                match step {
                    WizardStep::SelectProject => {
                        if state.task_wizard.selected_project.is_some() {
                            state.task_wizard.step = WizardStep::ConfigureBranch;
                        }
                    }
                    WizardStep::Confirm => {
                        if let Some(idx) = state.task_wizard.selected_project {
                            if let Some(project) = state.projects.get(idx) {
                                let req = CreateTaskRequest {
                                    project_id: project.id,
                                    name: state.task_wizard.task_name.clone(),
                                    description: if state.task_wizard.description.is_empty() {
                                        None
                                    } else {
                                        Some(state.task_wizard.description.clone())
                                    },
                                    branch: state.task_wizard.branch_name.clone(),
                                    agent_command: if state.task_wizard.agent_command.is_empty() {
                                        None
                                    } else {
                                        Some(state.task_wizard.agent_command.clone())
                                    },
                                };
                                let _ = action_tx.send(Action::CreateTask(req));
                                let _ = action_tx.send(Action::PopView);
                            }
                        }
                    }
                    _ => {
                        if let Some(next) = step.next() {
                            state.task_wizard.step = next;
                        }
                    }
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down)
                if step == WizardStep::SelectProject =>
            {
                let max = state.projects.len().saturating_sub(1);
                let current = state.task_wizard.selected_project.unwrap_or(0);
                state.task_wizard.selected_project = Some((current + 1).min(max));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('k') | KeyCode::Up)
                if step == WizardStep::SelectProject =>
            {
                let current = state.task_wizard.selected_project.unwrap_or(0);
                state.task_wizard.selected_project = Some(current.saturating_sub(1));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char(c)) => {
                match step {
                    WizardStep::ConfigureBranch => state.task_wizard.branch_name.push(c),
                    WizardStep::TaskDetails => state.task_wizard.task_name.push(c),
                    _ => return false,
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                match step {
                    WizardStep::ConfigureBranch => { state.task_wizard.branch_name.pop(); }
                    WizardStep::TaskDetails => { state.task_wizard.task_name.pop(); }
                    _ => return false,
                }
                true
            }
            _ => false,
        }
    }

    fn captures_input(&self) -> bool {
        true
    }

    fn on_enter(&mut self, state: &mut AppState, action_tx: &mpsc::UnboundedSender<Action>) {
        state.task_wizard = Default::default();
        let _ = action_tx.send(Action::LoadProjects);
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}
