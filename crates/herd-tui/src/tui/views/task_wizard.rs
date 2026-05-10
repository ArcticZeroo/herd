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
use crate::tui::utils::centered_rect;

use super::View;

// ── Marker: file rewritten for unified branch picker ──

#[derive(Debug, Default)]
pub struct TaskWizardView;

impl View for TaskWizardView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let panel = centered_rect(60, 70, area);
        let step = state.task_wizard.step;

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(5),
                Constraint::Length(if step == WizardStep::BranchPicker { 2 } else { 1 }),
            ])
            .split(panel);

        // Step indicator breadcrumb
        let all_steps = [
            (WizardStep::SelectProject, "Project"),
            (WizardStep::BranchPicker, "Branch"),
            (WizardStep::InitialPrompt, "Prompt"),
        ];
        let step_spans: Vec<Span> = all_steps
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
                let last = i == all_steps.len() - 1;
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
            WizardStep::BranchPicker => {
                render_branch_picker(frame, chunks[1], state, theme, content_block);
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
            WizardStep::BranchPicker => {
                let mut h = vec![
                    Span::styled(" type to filter  ", theme.dimmed()),
                    Span::styled("[↑/↓]", ratatui::style::Style::default().fg(theme.accent)),
                    Span::styled(" select  ", theme.dimmed()),
                    Span::styled(format!("[{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
                    Span::styled(" confirm  ", theme.dimmed()),
                ];
                h.extend(back_hints());
                let legend = Line::from(vec![
                    Span::styled(" ✨ create  ", theme.dimmed()),
                    Span::styled("🌿 has worktree  ", theme.dimmed()),
                    Span::styled("🌐 remote-only  ", theme.dimmed()),
                    Span::styled("(no icon) local", theme.dimmed()),
                ]);
                let text = ratatui::text::Text::from(vec![legend, Line::from(h)]);
                frame.render_widget(Paragraph::new(text).style(theme.base()), chunks[2]);
                return;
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
            (KeyModifiers::NONE, KeyCode::Esc) => {
                let _ = action_tx.send(Action::PopView);
                true
            }

            (KeyModifiers::SHIFT, KeyCode::BackTab) if step != WizardStep::SelectProject => {
                go_back(state);
                true
            }

            // ── SelectProject ──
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

            // ── BranchPicker: arrows navigate the list ──
            (KeyModifiers::NONE, KeyCode::Down)
                if step == WizardStep::BranchPicker =>
            {
                let bp = &mut state.task_wizard.branch_picker;
                let max = bp.total_rows().saturating_sub(1);
                bp.selected = (bp.selected + 1).min(max);
                true
            }
            (KeyModifiers::NONE, KeyCode::Up)
                if step == WizardStep::BranchPicker =>
            {
                state.task_wizard.branch_picker.selected =
                    state.task_wizard.branch_picker.selected.saturating_sub(1);
                true
            }

            // ── BranchPicker: text input ──
            (KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c))
                if step == WizardStep::BranchPicker =>
            {
                let c = if c == ' ' { '-' } else { c };
                state.task_wizard.branch_picker.input.push(c);
                state.task_wizard.branch_picker.refilter();
                true
            }
            (KeyModifiers::NONE, KeyCode::Backspace) if step == WizardStep::BranchPicker => {
                state.task_wizard.branch_picker.input.pop();
                state.task_wizard.branch_picker.refilter();
                true
            }

            // Enter: advance or create
            (KeyModifiers::NONE, KeyCode::Enter) => {
                match step {
                    WizardStep::SelectProject => {
                        if state.task_wizard.selected_project.is_some()
                            && !state.projects.is_empty()
                        {
                            advance_from_project(state, action_tx);
                        }
                    }
                    WizardStep::BranchPicker => {
                        advance_from_branch_picker(state);
                    }
                    WizardStep::InitialPrompt => {
                        submit_task(state, action_tx);
                    }
                }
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

fn render_branch_picker(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    block: Block,
) {
    let bp = &state.task_wizard.branch_picker;

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let sub = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(inner);

    // Input line
    let input_line = Line::from(vec![
        Span::styled("  🔍 ", theme.dimmed()),
        Span::styled(
            &bp.input,
            ratatui::style::Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::UNDERLINED),
        ),
        Span::styled("▎", ratatui::style::Style::default().fg(theme.accent)),
        if bp.loading {
            Span::styled("  ⏳ loading branches…", theme.dimmed())
        } else {
            Span::styled(
                format!("  ({} branches)", bp.filtered_indices.len()),
                theme.dimmed(),
            )
        },
    ]);
    let help_line = Line::from(Span::styled(
        "  Type to create/filter. ↓ to pick existing. 🌿=worktree 🌐=remote",
        theme.dimmed(),
    ));
    frame.render_widget(Paragraph::new(vec![input_line, help_line]), sub[0]);

    // Branch list — when input is non-empty, row 0 is always "✨ Create: {input}"
    let visible_height = sub[1].height as usize;
    let typed = bp.input.trim();
    let has_create_row = !typed.is_empty();

    // The list is: [create row (if has_create_row)] + [filtered branches]
    // selected=0 when has_create_row → create option
    // selected=0 when !has_create_row → first filtered branch
    let total_rows = if has_create_row {
        1 + bp.filtered_indices.len()
    } else {
        bp.filtered_indices.len()
    };

    let scroll_offset = if total_rows == 0 {
        0
    } else if bp.selected >= visible_height {
        bp.selected - visible_height + 1
    } else {
        0
    };

    let mut items: Vec<ListItem> = Vec::new();
    let mut row_idx = 0;

    // Row 0: create option (only when user has typed something)
    if has_create_row && row_idx >= scroll_offset && items.len() < visible_height {
        let is_selected = bp.selected == 0;
        let icon = if is_selected { "▸" } else { " " };
        let style = if is_selected { theme.selected() } else { theme.base() };
        items.push(ListItem::new(Line::from(vec![
            Span::styled(format!("  {icon} "), style),
            Span::styled("✨ ", style),
            Span::styled(
                format!("Create new branch \"{}\"", typed),
                style.add_modifier(Modifier::BOLD),
            ),
        ])));
    }
    row_idx += if has_create_row { 1 } else { 0 };

    // Filtered branches
    for (fi, &branch_idx) in bp.filtered_indices.iter().enumerate() {
        let abs_row = row_idx + fi;
        if abs_row < scroll_offset {
            continue;
        }
        if items.len() >= visible_height {
            break;
        }

        let branch = &bp.all_branches[branch_idx];
        let is_selected = bp.selected == abs_row;
        let icon = if is_selected { "▸" } else { " " };
        let style = if is_selected { theme.selected() } else { theme.base() };

        let mut spans = vec![Span::styled(format!("  {icon} "), style)];

        // Icon: 🌿 = has worktree, 🌐 = remote only, (blank) = local without worktree
        if branch.worktree_path.is_some() {
            spans.push(Span::styled("🌿 ", style));
        } else if branch.is_remote {
            spans.push(Span::styled("🌐 ", style));
        } else {
            spans.push(Span::styled("   ", style));
        }

        spans.push(Span::styled(&branch.name, style.add_modifier(Modifier::BOLD)));

        if branch.is_remote {
            spans.push(Span::styled("  (remote)", style.fg(theme.fg_dim)));
        }

        if let Some(ref wt_path) = branch.worktree_path {
            spans.push(Span::styled(
                format!("  {}", wt_path.display()),
                style.fg(theme.fg_dim),
            ));
        }

        items.push(ListItem::new(Line::from(spans)));
    }

    if items.is_empty() && bp.loading {
        items.push(ListItem::new(Line::from(Span::styled(
            "  Loading branches…",
            theme.dimmed(),
        ))));
    } else if items.is_empty() {
        items.push(ListItem::new(Line::from(Span::styled(
            "  Type a branch name to get started.",
            theme.dimmed(),
        ))));
    }

    frame.render_widget(List::new(items), sub[1]);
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
        "new branch/worktree"
    };

    // Split area: instructions (2 lines) + prompt input (wrapping) + summary
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // instructions + blank line
            Constraint::Length(1), // "Prompt:" label
            Constraint::Min(3),   // prompt text (wraps) + summary below
        ])
        .split(inner);

    // Instructions
    let instructions = vec![
        Line::from(""),
        Line::from(Span::styled(
            "  Optional: give the agent an initial prompt.",
            theme.dimmed(),
        )),
        Line::from(Span::styled(
            "  This will be passed with -i <prompt> on startup.",
            theme.dimmed(),
        )),
    ];
    frame.render_widget(Paragraph::new(instructions), sections[0]);

    // Prompt label
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled("  Prompt:", theme.dimmed()))),
        sections[1],
    );

    // Prompt text (wrapping) + summary in the remaining space
    let bottom = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(2),   // prompt text area (grows with wrap)
            Constraint::Length(7), // summary section
        ])
        .split(sections[2]);

    // Prompt input with wrapping
    let prompt_text = format!("  {prompt_display}▎");
    frame.render_widget(
        Paragraph::new(prompt_text)
            .style(ratatui::style::Style::default().fg(theme.fg))
            .wrap(ratatui::widgets::Wrap { trim: false }),
        bottom[0],
    );

    // Summary
    let summary = vec![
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
    frame.render_widget(Paragraph::new(summary), bottom[1]);
}

// ── Step navigation helpers ──────────────────────────────────────

fn advance_from_project(state: &mut AppState, action_tx: &mpsc::UnboundedSender<Action>) {
    let idx = match state.task_wizard.selected_project {
        Some(i) => i,
        None => return,
    };
    let project = match state.projects.get(idx) {
        Some(p) => p,
        None => return,
    };

    state.task_wizard.branch_picker = Default::default();
    state.task_wizard.branch_name.clear();
    state.task_wizard.using_existing_worktree = false;

    if let Some(ref wd) = project.working_dir {
        let _ = action_tx.send(Action::FetchBranches {
            git_root: wd.clone(),
        });
    }

    state.task_wizard.step = WizardStep::BranchPicker;
}

/// Enter on selected row: row 0 (when input non-empty) = create new branch,
/// row 1+ = pick existing branch. When input is empty, selection maps directly
/// to filtered branches.
fn advance_from_branch_picker(state: &mut AppState) {
    let bp = &state.task_wizard.branch_picker;
    let typed = bp.input.trim().to_string();
    let has_create_row = !typed.is_empty();

    if has_create_row && bp.selected == 0 {
        // "Create new branch" selected — use typed text
        let existing = bp.all_branches.iter().find(|b| b.name == typed);
        state.task_wizard.using_existing_worktree =
            existing.map_or(false, |b| b.worktree_path.is_some());
        state.task_wizard.branch_name = typed;
    } else {
        // Picking an existing branch from the list
        let branch_list_idx = if has_create_row {
            bp.selected - 1
        } else {
            bp.selected
        };
        if let Some(&real_idx) = bp.filtered_indices.get(branch_list_idx) {
            if let Some(branch) = bp.all_branches.get(real_idx) {
                state.task_wizard.using_existing_worktree = branch.worktree_path.is_some();
                state.task_wizard.branch_name = branch.name.clone();
            } else {
                return;
            }
        } else {
            return;
        }
    }

    state.task_wizard.step = WizardStep::InitialPrompt;
}

fn go_back(state: &mut AppState) {
    match state.task_wizard.step {
        WizardStep::SelectProject => {}
        WizardStep::BranchPicker => {
            state.task_wizard.step = WizardStep::SelectProject;
        }
        WizardStep::InitialPrompt => {
            state.task_wizard.step = WizardStep::BranchPicker;
        }
    }
}

fn submit_task(state: &mut AppState, action_tx: &mpsc::UnboundedSender<Action>) {
    if let Some(idx) = state.task_wizard.selected_project {
        if let Some(project) = state.projects.get(idx) {
            let branch = state.task_wizard.branch_name.trim().to_string();
            if branch.is_empty() {
                return;
            }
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
                worktree_path: None,
                agent_session_id: None,
            };
            let _ = action_tx.send(Action::CreateTask(req));
            let _ = action_tx.send(Action::PopView);
        }
    }
}
