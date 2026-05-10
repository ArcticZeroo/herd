use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use tokio::sync::mpsc;

use crate::tui::actions::Action;
use crate::tui::state::AppState;
use crate::tui::theme::Theme;
use crate::tui::widgets::dir_picker::{DirPicker, PickerEvent};

use super::View;

#[derive(Debug, Clone, Copy, PartialEq)]
enum BrowserMode {
    Normal,
    AddProject,
    AddGitRoot,
}

#[derive(Debug)]
pub struct ProjectBrowserView {
    mode: BrowserMode,
    picker: Option<DirPicker>,
    message: Option<(String, bool)>,
}

impl Default for ProjectBrowserView {
    fn default() -> Self {
        Self {
            mode: BrowserMode::Normal,
            picker: None,
            message: None,
        }
    }
}

impl View for ProjectBrowserView {
    fn render(&self, frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
        let has_notification = state.notification.is_some();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(if has_notification {
                vec![
                    Constraint::Length(1),
                    Constraint::Min(5),
                    Constraint::Length(1),
                    Constraint::Length(1),
                ]
            } else {
                vec![
                    Constraint::Length(1),
                    Constraint::Min(5),
                    Constraint::Length(1),
                ]
            })
            .split(area);

        let tab_line = Line::from(vec![
            Span::styled("  [1] Dashboard ", theme.dimmed()),
            Span::styled(" [2] Projects ", theme.header().add_modifier(Modifier::UNDERLINED)),
            Span::styled("  [/] Search ", theme.dimmed()),
        ]);
        frame.render_widget(Paragraph::new(tab_line).style(theme.header()), chunks[0]);

        // If picker is active, split the main area
        if let Some(ref picker) = self.picker {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Percentage(50),
                    Constraint::Percentage(50),
                ])
                .split(chunks[1]);

            self.render_project_list(frame, split[0], state, theme);

            // Picker title
            let picker_title = match self.mode {
                BrowserMode::AddProject => " Register New Project — select directory ",
                BrowserMode::AddGitRoot => " Add Git Root — select directory ",
                _ => " Select Directory ",
            };
            let picker_block = Block::default()
                .title(picker_title)
                .borders(Borders::ALL)
                .border_style(theme.border_style(true));
            let picker_inner = picker_block.inner(split[1]);
            frame.render_widget(picker_block, split[1]);

            // Render message if any
            if let Some((ref msg, is_error)) = self.message {
                let style = if is_error {
                    ratatui::style::Style::default().fg(ratatui::style::Color::Red)
                } else {
                    ratatui::style::Style::default().fg(ratatui::style::Color::Green)
                };
                let msg_area = Rect {
                    x: picker_inner.x,
                    y: picker_inner.y,
                    width: picker_inner.width,
                    height: 1,
                };
                frame.render_widget(Paragraph::new(Line::from(Span::styled(msg, style))), msg_area);
                let rest = Rect {
                    x: picker_inner.x,
                    y: picker_inner.y + 1,
                    width: picker_inner.width,
                    height: picker_inner.height.saturating_sub(1),
                };
                picker.render(frame, rest, theme);
            } else {
                picker.render(frame, picker_inner, theme);
            }
        } else {
            self.render_project_list(frame, chunks[1], state, theme);
        }

        // Notification bar (separate row above hints)
        if has_notification {
            if let Some(ref notif) = state.notification {
                crate::tui::widgets::NotificationBar::render(frame, chunks[2], notif, theme);
            }
        }

        // Hint bar (always visible)
        let hint_chunk = if has_notification { chunks[3] } else { chunks[2] };
        if self.picker.is_some() {
            let hints = Line::from(vec![
                Span::styled(" [Tab]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" complete  ", theme.dimmed()),
                Span::styled("[Ctrl+B]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" browse  ", theme.dimmed()),
                Span::styled("[Enter]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" select  ", theme.dimmed()),
                Span::styled("[Esc]", ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" cancel", theme.dimmed()),
            ]);
            frame.render_widget(Paragraph::new(hints).style(theme.base()), hint_chunk);
        } else {
            use crate::tui::keybindings::keys as K;
            let hints = Line::from(vec![
                Span::styled(format!(" [{}]", K::NEW_TASK), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" new task  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::NEW_PROJECT), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" new project  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::ADD_GIT_ROOT), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" add git root  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::ENTER), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" expand  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::HELP), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" help  ", theme.dimmed()),
                Span::styled(format!("[{}]", K::QUIT), ratatui::style::Style::default().fg(theme.accent)),
                Span::styled(" quit", theme.dimmed()),
            ]);
            frame.render_widget(Paragraph::new(hints).style(theme.base()), hint_chunk);
        }
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) -> bool {
        // If picker is active, route keys to it
        if let Some(ref mut picker) = self.picker {
            match picker.handle_key(key) {
                PickerEvent::Selected(path) => {
                    self.handle_picker_result(path, state, action_tx);
                    return true;
                }
                PickerEvent::Cancelled => {
                    self.picker = None;
                    self.mode = BrowserMode::Normal;
                    self.message = None;
                    return true;
                }
                PickerEvent::Consumed => return true,
                PickerEvent::Ignored => return false,
            }
        }

        // Normal mode key handling
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('j') | KeyCode::Down) => {
                if !state.projects.is_empty() {
                    state.project_browser.selected_project =
                        (state.project_browser.selected_project + 1)
                            .min(state.projects.len() - 1);
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('k') | KeyCode::Up) => {
                state.project_browser.selected_project =
                    state.project_browser.selected_project.saturating_sub(1);
                true
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                let idx = state.project_browser.selected_project;
                let expanded = state.project_browser.expanded.entry(idx).or_insert(false);
                *expanded = !*expanded;
                // Lazily detect git worktrees on first expand
                if *expanded && !state.project_browser.git_worktrees.contains_key(&idx) {
                    if let Some(project) = state.projects.get(idx) {
                        if let Some(ref working_dir) = project.working_dir {
                            let wts = herd_core::git_detect::git_detect_worktrees(working_dir);
                            state.project_browser.git_worktrees.insert(idx, wts);
                        }
                    }
                }
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('t')) => {
                let _ = action_tx.send(Action::PushView(super::ViewId::TaskWizard));
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('n')) => {
                self.mode = BrowserMode::AddProject;
                self.picker = Some(DirPicker::new(""));
                self.message = None;
                true
            }
            (KeyModifiers::NONE, KeyCode::Char('a')) => {
                if state.projects.is_empty() {
                    let _ = action_tx.send(Action::ShowNotification(
                        "No projects to add git root to. Register a project first.".to_string(),
                    ));
                } else {
                    self.mode = BrowserMode::AddGitRoot;
                    self.picker = Some(DirPicker::new(""));
                    self.message = None;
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

    fn captures_input(&self) -> bool {
        self.picker.is_some()
    }

    fn on_enter(
        &mut self,
        _state: &mut AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) {
        let _ = action_tx.send(Action::LoadProjects);
    }
}

impl ProjectBrowserView {
    fn render_project_list(
        &self,
        frame: &mut Frame,
        area: Rect,
        state: &AppState,
        theme: &Theme,
    ) {
        let mut items: Vec<ListItem> = Vec::new();
        for (i, project) in state.projects.iter().enumerate() {
            let expanded = state.project_browser.expanded.get(&i).copied().unwrap_or(false);
            let icon = if expanded { "▾" } else { "▸" };

            items.push(ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  {icon} {} ", project.name),
                    ratatui::style::Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    project.remote_url.as_deref().unwrap_or("(local)"),
                    theme.dimmed(),
                ),
            ])));

            if expanded {
                // Show worktrees if cached
                if let Some(wts) = state.project_browser.git_worktrees.get(&i) {
                    if wts.len() > 1 {
                        for wt in wts {
                            let branch_label = wt
                                .branch
                                .as_deref()
                                .unwrap_or(if wt.is_detached { "(detached)" } else { "(bare)" });
                            let path_display = wt.path.display();
                            items.push(ListItem::new(Line::from(vec![
                                Span::raw("    ├─ 🌿 "),
                                Span::styled(
                                    format!("{branch_label} "),
                                    ratatui::style::Style::default()
                                        .fg(theme.accent),
                                ),
                                Span::styled(
                                    format!("({path_display})"),
                                    theme.dimmed(),
                                ),
                            ])));
                        }
                    }
                }

                let has_worktrees = state
                    .project_browser
                    .git_worktrees
                    .get(&i)
                    .is_some_and(|wts| wts.len() > 1);

                let project_tasks: Vec<_> = state
                    .tasks
                    .iter()
                    .filter(|t| t.project_id == project.id)
                    .collect();

                if project_tasks.is_empty() && !has_worktrees {
                    items.push(ListItem::new(Line::from(vec![
                        Span::raw("    "),
                        Span::styled("No tasks", theme.dimmed()),
                    ])));
                } else {
                    if has_worktrees && !project_tasks.is_empty() {
                        items.push(ListItem::new(Line::from(vec![
                            Span::raw("    "),
                            Span::styled("tasks:", theme.dimmed()),
                        ])));
                    }
                    for task in &project_tasks {
                        let status_icon = match task.status {
                            herd_core::model::TaskStatus::Active => "●",
                            herd_core::model::TaskStatus::Paused => "○",
                            herd_core::model::TaskStatus::Done => "✓",
                            herd_core::model::TaskStatus::Failed => "✗",
                            _ => "◌",
                        };
                        let prefix = if has_worktrees { "    │  ├─ " } else { "    ├─ " };
                        items.push(ListItem::new(Line::from(vec![
                            Span::raw(prefix),
                            Span::styled(
                                format!("{:<12}", task.branch),
                                ratatui::style::Style::default().fg(theme.fg),
                            ),
                            Span::styled(
                                format!("{status_icon} {}", task.name),
                                ratatui::style::Style::default().fg(theme.fg_dim),
                            ),
                        ])));
                    }
                }
            }
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Projects ")
            .border_style(theme.border_style(self.picker.is_none()));

        if items.is_empty() {
            let empty_lines = vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  No projects registered. Press [n] to add one.",
                    ratatui::style::Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
                )),
            ];
            frame.render_widget(
                Paragraph::new(empty_lines).block(block),
                area,
            );
        } else {
            let list = List::new(items)
                .block(block)
                .highlight_style(theme.selected());
            frame.render_widget(list, area);
        }
    }

    fn handle_picker_result(
        &mut self,
        raw_path: std::path::PathBuf,
        state: &AppState,
        action_tx: &mpsc::UnboundedSender<Action>,
    ) {
        use herd_core::config::mutation::{
            add_git_root_to_config, add_project_to_config, find_duplicate_project,
        };
        use herd_core::config::schema::{HerdConfig, ProjectConfig};
        use herd_core::git_detect;

        let abs_path = match dunce::canonicalize(&raw_path) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some((format!("Invalid path: {e}"), true));
                return;
            }
        };

        if !abs_path.is_dir() {
            self.message = Some(("Path is not a directory".to_string(), true));
            return;
        }

        let config_path = HerdConfig::default_path();
        if !config_path.exists() {
            if let Some(parent) = config_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&config_path, "[defaults]\nmain_branch = \"main\"\n");
        }

        match self.mode {
            BrowserMode::AddProject => {
                let is_git = git_detect::is_git_repo(&abs_path);
                let remote_url = if is_git { git_detect::git_detect_remote(&abs_path) } else { None };
                let main_branch = if is_git { git_detect::git_detect_main_branch(&abs_path) } else { None };
                let auto_name = if is_git {
                    git_detect::git_detect_repo_name(&abs_path)
                } else {
                    abs_path.file_name().and_then(|n| n.to_str()).map(|s| s.to_string())
                };
                let project_name = auto_name.unwrap_or_else(|| "my-project".to_string());

                match find_duplicate_project(&config_path, remote_url.as_deref(), Some(&abs_path)) {
                    Ok(Some(existing)) => {
                        self.message = Some((format!("Already registered as '{existing}'"), true));
                        return;
                    }
                    Err(e) => {
                        self.message = Some((format!("Config error: {e}"), true));
                        return;
                    }
                    Ok(None) => {}
                }

                let action_remote_url = remote_url.clone();
                let action_main_branch = main_branch.clone();
                let project = ProjectConfig {
                    name: project_name.clone(),
                    remote_url,
                    main_branch,
                    git_roots: vec![abs_path.clone()],
                    setup_commands: vec![],
                    agent_command: None,
                    agent_type: None,
                    working_dir: None,
                    admin_required: false,
                    max_worktrees: None,
                    worktree_create_command: None,
                    worktree_remove_command: None,
                    cleanup_commands: vec![],
                    auto_cleanup: None,
                };

                match add_project_to_config(&config_path, &project) {
                    Ok(()) => {
                        let worktrees = git_detect::git_detect_worktrees(&abs_path);
                        if worktrees.len() > 1 {
                            let wt_count = worktrees.len() - 1;
                            let _ = action_tx.send(Action::ShowNotification(
                                format!("Found {wt_count} existing worktree(s)"),
                            ));
                        }
                        let _ = action_tx.send(Action::RegisterProject {
                            name: project_name,
                            path: abs_path.to_string_lossy().to_string(),
                            remote_url: action_remote_url,
                            main_branch: action_main_branch,
                        });
                        self.picker = None;
                        self.mode = BrowserMode::Normal;
                        self.message = None;
                    }
                    Err(e) => {
                        self.message = Some((format!("Failed: {e}"), true));
                    }
                }
            }
            BrowserMode::AddGitRoot => {
                let selected_idx = state.project_browser.selected_project;
                let project_name = state
                    .projects
                    .get(selected_idx)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();

                if project_name.is_empty() {
                    self.message = Some(("No project selected".to_string(), true));
                    return;
                }

                match add_git_root_to_config(&config_path, &project_name, &abs_path) {
                    Ok(()) => {
                        let _ = action_tx.send(Action::AddGitRootToProject {
                            project_name,
                            path: abs_path.to_string_lossy().to_string(),
                        });
                        self.picker = None;
                        self.mode = BrowserMode::Normal;
                        self.message = None;
                    }
                    Err(e) => {
                        self.message = Some((format!("Failed: {e}"), true));
                    }
                }
            }
            BrowserMode::Normal => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_mode_is_normal() {
        let view = ProjectBrowserView::default();
        assert_eq!(view.mode, BrowserMode::Normal);
    }

    #[test]
    fn test_captures_input_false_without_picker() {
        let view = ProjectBrowserView::default();
        assert!(!view.captures_input());
    }

    #[test]
    fn test_captures_input_true_with_picker() {
        let mut view = ProjectBrowserView::default();
        view.picker = Some(DirPicker::new(""));
        assert!(view.captures_input());
    }
}
