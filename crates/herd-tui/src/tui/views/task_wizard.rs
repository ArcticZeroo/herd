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

        // Step indicator — show logical steps (skip worktree if no worktrees)
        let visible_steps = visible_step_labels(&state.task_wizard);
        let step_spans: Vec<Span> = visible_steps
            .iter()
            .enumerate()
            .flat_map(|(i, (ws, label))| {
                let style = if *ws == step {
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else if (*ws as usize) < (step as usize) {
                    ratatui::style::Style::default().fg(theme.status_done)
                } else {
                    theme.dimmed()
                };
                let last = i == visible_steps.len() - 1;
                vec![
                    Span::styled(format!(" {}. {} ", i + 1, label), style),
                    Span::raw(if last { "" } else { " → " }),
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
                render_project_list(frame, chunks[1], state, theme, content_block);
            }
            WizardStep::SelectWorktree => {
                render_worktree_list(frame, chunks[1], state, theme, content_block);
            }
            WizardStep::BranchName => {
                render_branch_input(frame, chunks[1], state, theme, content_block);
            }
            WizardStep::InitialPrompt => {
                render_prompt_summary(frame, chunks[1], state, theme, content_block);
            }
        }

        // Hint bar
        use crate::tui::keybindings::keys as K;
        let back_hints = || {
            vec![
                Span::styled(format!("[{}]", K::BACK), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" back  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::ESC), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" cancel", theme.dimmed()),
            ]
        };
        let hints = match step {
            WizardStep::SelectProject => Line::from(vec![
                Span::styled(" [↑/↓]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" select  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" next  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::ESC), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" cancel", theme.dimmed()),
            ]),
            WizardStep::SelectWorktree => {
                let mut h = vec![
                    Span::styled(" [↑/↓]", ratatui::style::Style::default().fg(theme.accent)),
                    Span::styled(" select  ", theme.dimmed()),
                    Span::styled(format!("[{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
                    Span::styled(" next  ", theme.dimmed()),
                ];
                h.extend(back_hints());
                Line::from(h)
            }
            WizardStep::BranchName => {
                let mut h = vec![
                    Span::styled(format!(" [{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
                    Span::styled(" next  ", theme.dimmed()),
                ];
                h.extend(back_hints());
                Line::from(h)
            }
            WizardStep::InitialPrompt => {
                let mut h = vec![
                    Span::styled(format!(" [{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
                    Span::styled(" create task  ", theme.dimmed()),
                ];
                h.extend(back_hints());
                Line::from(h)
            }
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

            // Shift+Tab: go back one step
            (KeyModifiers::SHIFT, KeyCode::BackTab) if step != WizardStep::SelectProject => {
                go_back(state);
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

            // Worktree selection: up/down
            (KeyModifiers::NONE, KeyCode::Down | KeyCode::Char('j'))
                if step == WizardStep::SelectWorktree =>
            {
                // +1 for "Create new branch" option
                let max = state.task_wizard.worktrees.len();
                state.task_wizard.selected_worktree =
                    (state.task_wizard.selected_worktree + 1).min(max);
                true
            }
            (KeyModifiers::NONE, KeyCode::Up | KeyCode::Char('k'))
                if step == WizardStep::SelectWorktree =>
            {
                state.task_wizard.selected_worktree =
                    state.task_wizard.selected_worktree.saturating_sub(1);
                true
            }

            // Enter: advance or create
            (KeyModifiers::NONE, KeyCode::Enter) => {
                match step {
                    WizardStep::SelectProject => {
                        if state.task_wizard.selected_project.is_some()
                            && !state.projects.is_empty()
                        {
                            advance_from_project(state);
                        }
                    }
                    WizardStep::SelectWorktree => {
                        advance_from_worktree(state);
                    }
                    WizardStep::BranchName => {
                        if !state.task_wizard.branch_name.trim().is_empty() {
                            state.task_wizard.step = WizardStep::InitialPrompt;
                        }
                    }
                    WizardStep::InitialPrompt => {
                        submit_task(state, action_tx);
                    }
                }
                true
            }

            // Text input for branch name
            (KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c))
                if step == WizardStep::BranchName =>
            {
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
        if !state.projects.is_empty() {
            state.task_wizard.selected_project = Some(0);
        }
        let _ = action_tx.send(Action::LoadProjects);
    }
}

// ── Rendering helpers ────────────────────────────────────────────

fn render_project_list(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    block: Block,
) {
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
        frame.render_widget(Paragraph::new(content).block(block), area);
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
        frame.render_widget(List::new(items).block(block), area);
    }
}

fn render_worktree_list(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    block: Block,
) {
    let wiz = &state.task_wizard;
    let mut items: Vec<ListItem> = Vec::new();

    // Option 0: create new branch
    let sel = wiz.selected_worktree == 0;
    let icon = if sel { "▸" } else { " " };
    let style = if sel { theme.selected() } else { theme.base() };
    items.push(ListItem::new(Line::from(vec![
        Span::styled(format!("  {icon} "), style),
        Span::styled("✨ Create new branch", style.add_modifier(Modifier::BOLD)),
    ])));

    // Existing worktrees
    for (i, wt) in wiz.worktrees.iter().enumerate() {
        let idx = i + 1;
        let sel = wiz.selected_worktree == idx;
        let icon = if sel { "▸" } else { " " };
        let style = if sel { theme.selected() } else { theme.base() };
        let branch_label = wt
            .branch
            .as_deref()
            .unwrap_or("(detached)");
        let path_str = wt.path.to_string_lossy();
        items.push(ListItem::new(Line::from(vec![
            Span::styled(format!("  {icon} "), style),
            Span::styled("🌿 ", style),
            Span::styled(branch_label, style.add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {path_str}"), style.fg(theme.fg_dim)),
        ])));
    }

    frame.render_widget(List::new(items).block(block), area);
}

fn render_branch_input(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    block: Block,
) {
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
    frame.render_widget(Paragraph::new(content).block(block), area);
}

fn render_prompt_summary(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    block: Block,
) {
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

    let wt_label = if state.task_wizard.using_existing_worktree {
        "existing worktree"
    } else {
        "new worktree"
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
        Line::from(Span::styled(
            "  Summary:",
            ratatui::style::Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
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
            Span::styled(format!("  ({wt_label})"), theme.dimmed()),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  Press Enter to create task.",
            ratatui::style::Style::default().fg(theme.status_active),
        )),
    ];
    frame.render_widget(Paragraph::new(content).block(block), area);
}

// ── Step navigation helpers ──────────────────────────────────────

/// After selecting a project, detect worktrees and decide next step.
fn advance_from_project(state: &mut AppState) {
    let idx = match state.task_wizard.selected_project {
        Some(i) => i,
        None => return,
    };
    let project = match state.projects.get(idx) {
        Some(p) => p,
        None => return,
    };

    // Detect worktrees from the project's working_dir
    let worktrees = if let Some(ref wd) = project.working_dir {
        herd_core::git_detect::git_detect_worktrees(wd)
    } else {
        vec![]
    };

    // Filter out the main worktree (bare or matches working_dir) to only show extras
    let extras: Vec<_> = worktrees
        .into_iter()
        .filter(|wt| !wt.is_bare)
        .filter(|wt| {
            // Keep worktrees whose path differs from the project root
            if let Some(ref wd) = project.working_dir {
                wt.path != *wd
            } else {
                true
            }
        })
        .collect();

    if extras.is_empty() {
        // No existing worktrees — skip straight to BranchName
        state.task_wizard.worktrees = vec![];
        state.task_wizard.step = WizardStep::BranchName;
    } else {
        state.task_wizard.worktrees = extras;
        state.task_wizard.selected_worktree = 0;
        state.task_wizard.step = WizardStep::SelectWorktree;
    }
}

/// From worktree picker: either go to BranchName or skip to InitialPrompt.
fn advance_from_worktree(state: &mut AppState) {
    if state.task_wizard.selected_worktree == 0 {
        // "Create new branch" chosen
        state.task_wizard.using_existing_worktree = false;
        state.task_wizard.branch_name.clear();
        state.task_wizard.step = WizardStep::BranchName;
    } else {
        // Existing worktree chosen — use its branch as the task name
        let wt_idx = state.task_wizard.selected_worktree - 1;
        if let Some(wt) = state.task_wizard.worktrees.get(wt_idx) {
            let branch = wt.branch.clone().unwrap_or_else(|| {
                // Fallback: use last component of worktree path
                wt.path
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "task".to_string())
            });
            state.task_wizard.branch_name = branch;
            state.task_wizard.using_existing_worktree = true;
            state.task_wizard.step = WizardStep::InitialPrompt;
        }
    }
}

/// Go back one step, with special handling for the worktree skip.
fn go_back(state: &mut AppState) {
    match state.task_wizard.step {
        WizardStep::SelectProject => {}
        WizardStep::SelectWorktree => {
            state.task_wizard.step = WizardStep::SelectProject;
        }
        WizardStep::BranchName => {
            if state.task_wizard.worktrees.is_empty() {
                // Worktree step was skipped — go back to project
                state.task_wizard.step = WizardStep::SelectProject;
            } else {
                state.task_wizard.step = WizardStep::SelectWorktree;
            }
        }
        WizardStep::InitialPrompt => {
            if state.task_wizard.using_existing_worktree {
                // Came from worktree picker, go back there
                state.task_wizard.step = WizardStep::SelectWorktree;
            } else if state.task_wizard.worktrees.is_empty() {
                state.task_wizard.step = WizardStep::BranchName;
            } else {
                state.task_wizard.step = WizardStep::BranchName;
            }
        }
    }
}

/// Submit the task creation request.
fn submit_task(state: &mut AppState, action_tx: &mpsc::UnboundedSender<Action>) {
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

/// Build the step labels shown in the breadcrumb bar, skipping hidden steps.
fn visible_step_labels(
    wiz: &crate::tui::state::TaskWizardState,
) -> Vec<(WizardStep, &'static str)> {
    let mut steps = vec![(WizardStep::SelectProject, "Project")];

    if !wiz.worktrees.is_empty() {
        steps.push((WizardStep::SelectWorktree, "Worktree"));
    }

    if !wiz.using_existing_worktree {
        steps.push((WizardStep::BranchName, "Branch"));
    }

    steps.push((WizardStep::InitialPrompt, "Prompt"));
    steps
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
