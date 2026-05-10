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

        // Step indicator
        let steps = [
            WizardStep::SelectProject,
            WizardStep::BranchName,
            WizardStep::InitialPrompt,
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
                    Span::raw(if i < 2 { " → " } else { "" }),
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
                            ratatui::style::Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD),
                        )),
                        Line::from(""),
                        Line::from(Span::styled(
                            "  Press Esc, go to Projects (2), and add one first.",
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
                                    format!(
                                        "  {}",
                                        p.remote_url.as_deref().unwrap_or("(local)")
                                    ),
                                    style.fg(theme.fg_dim),
                                ),
                            ]))
                        })
                        .collect();
                    frame.render_widget(List::new(items).block(content_block), chunks[1]);
                }
            }
            WizardStep::BranchName => {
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
                    Line::from(Span::styled(
                        "  This is also used as the task name.",
                        theme.dimmed(),
                    )),
                ];
                frame.render_widget(
                    Paragraph::new(content).block(content_block),
                    chunks[1],
                );
            }
            WizardStep::InitialPrompt => {
                let project_name = state
                    .task_wizard
                    .selected_project
                    .and_then(|i| state.projects.get(i))
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");

                let prompt_display = if state.task_wizard.initial_prompt.is_empty() {
                    "(none — press Enter to create without a prompt)"
                } else {
                    &state.task_wizard.initial_prompt
                };

                let content = vec![
                    Line::from(""),
                    Line::from(Span::styled(
                        "  Optional: give the agent an initial prompt.",
                        theme.dimmed(),
                    )),
                    Line::from(Span::styled(
                        "  This will be passed with -i <prompt> on startup.",
                        theme.dimmed(),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("  Prompt: ", theme.dimmed()),
                        Span::styled(
                            prompt_display,
                            ratatui::style::Style::default().fg(theme.fg),
                        ),
                        Span::styled("▎", ratatui::style::Style::default().fg(theme.accent)),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  ─────────────────────────────────",
                        theme.dimmed(),
                    )),
                    Line::from(Span::styled("  Summary:", ratatui::style::Style::default().fg(theme.accent).add_modifier(Modifier::BOLD))),
                    Line::from(vec![
                        Span::styled("    Project: ", theme.dimmed()),
                        Span::styled(project_name, ratatui::style::Style::default().fg(theme.fg)),
                    ]),
                    Line::from(vec![
                        Span::styled("    Branch:  ", theme.dimmed()),
                        Span::styled(
                            &state.task_wizard.branch_name,
                            ratatui::style::Style::default().fg(theme.accent),
                        ),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  Press Enter to create task.",
                        ratatui::style::Style::default().fg(theme.status_active),
                    )),
                ];
                frame.render_widget(
                    Paragraph::new(content).block(content_block),
                    chunks[1],
                );
            }
        }

        // Hint bar
        let hints = match step {
            WizardStep::SelectProject => Line::from(vec![
                Span::styled(" [↑/↓]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" select  ", theme.dimmed()),
                Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" next  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" cancel", theme.dimmed()),
            ]),
            WizardStep::BranchName => Line::from(vec![
                Span::styled(" [Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" next  ", theme.dimmed()),
                Span::styled("[Shift+Tab]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" back  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" cancel", theme.dimmed()),
            ]),
            WizardStep::InitialPrompt => Line::from(vec![
                Span::styled(" [Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" create task  ", theme.dimmed()),
                Span::styled("[Shift+Tab]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" back  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" cancel", theme.dimmed()),
            ]),
        };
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
            // Esc: always close the wizard
            (KeyModifiers::NONE, KeyCode::Esc) => {
                let _ = action_tx.send(Action::PopView);
                true
            }

            // Shift+Tab / Left: go back one step
            (KeyModifiers::SHIFT, KeyCode::BackTab) | (KeyModifiers::NONE, KeyCode::Left)
                if step != WizardStep::SelectProject =>
            {
                if let Some(prev) = step.prev() {
                    state.task_wizard.step = prev;
                }
                true
            }

            // Project selection: up/down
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

            // Enter: advance or create
            (KeyModifiers::NONE, KeyCode::Enter) => {
                match step {
                    WizardStep::SelectProject => {
                        if state.task_wizard.selected_project.is_some()
                            && !state.projects.is_empty()
                        {
                            state.task_wizard.step = WizardStep::BranchName;
                        }
                    }
                    WizardStep::BranchName => {
                        if !state.task_wizard.branch_name.trim().is_empty() {
                            state.task_wizard.step = WizardStep::InitialPrompt;
                        }
                    }
                    WizardStep::InitialPrompt => {
                        // Create the task
                        if let Some(idx) = state.task_wizard.selected_project {
                            if let Some(project) = state.projects.get(idx) {
                                let branch = state.task_wizard.branch_name.trim().to_string();
                                let req = CreateTaskRequest {
                                    project_id: project.id,
                                    name: branch.clone(),
                                    description: if state.task_wizard.initial_prompt.is_empty() {
                                        None
                                    } else {
                                        Some(state.task_wizard.initial_prompt.clone())
                                    },
                                    branch,
                                    agent_command: None,
                                };
                                let _ = action_tx.send(Action::CreateTask(req));
                                let _ = action_tx.send(Action::PopView);
                            }
                        }
                    }
                }
                true
            }

            // Text input for branch name
            (KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c))
                if step == WizardStep::BranchName =>
            {
                // Auto-sanitize: replace spaces with dashes for branch names
                let c = if c == ' ' { '-' } else { c };
                state.task_wizard.branch_name.push(c);
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) if step == WizardStep::BranchName => {
                state.task_wizard.branch_name.pop();
                true
            }

            // Text input for initial prompt
            (KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c))
                if step == WizardStep::InitialPrompt =>
            {
                state.task_wizard.initial_prompt.push(c);
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) if step == WizardStep::InitialPrompt => {
                state.task_wizard.initial_prompt.pop();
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
        // Auto-select first project if there's only one
        if state.projects.len() == 1 {
            state.task_wizard.selected_project = Some(0);
        } else if !state.projects.is_empty() {
            // Pre-highlight first project so Enter works immediately
            state.task_wizard.selected_project = Some(0);
        }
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
