//! `herd config` — view and manage project configuration.
//!
//! Shows registered projects and their settings. Allows basic edits
//! like setting the agent command, main branch, etc.

use std::io::{self, Write};

use anyhow::{Context, Result};
use crossterm::{
    cursor, execute, queue,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    style::{self, Color, SetForegroundColor, ResetColor},
    terminal::{self, Clear, ClearType},
};

use herd_core::config::schema::HerdConfig;

/// Run the config viewer/editor.
pub fn run_config() -> Result<()> {
    let config_path = HerdConfig::default_path();
    if !config_path.exists() {
        eprintln!("No config found at {}. Run `herd init` first.", config_path.display());
        return Ok(());
    }

    let config = HerdConfig::load(&config_path)
        .context("failed to load config")?;

    if config.projects.is_empty() {
        eprintln!("No projects registered. Use `herd register` to add one.");
        return Ok(());
    }

    let action = run_interactive(&config)?;

    match action {
        ConfigAction::Edit(idx) => {
            eprintln!("To edit project '{}', modify the config file directly:", config.projects[idx].name);
            eprintln!("  {}", config_path.display());
        }
        ConfigAction::Remove(idx) => {
            let name = &config.projects[idx].name;
            herd_core::config::mutation::remove_project_from_config(&config_path, name)
                .context("failed to remove project")?;
            eprintln!("Removed project '{}'.", name);
        }
        ConfigAction::OpenConfig => {
            eprintln!("Config file: {}", config_path.display());
            #[cfg(target_os = "windows")]
            {
                let _ = std::process::Command::new("notepad")
                    .arg(&config_path)
                    .spawn();
            }
        }
        ConfigAction::Cancelled => {}
    }

    Ok(())
}

enum ConfigAction {
    Edit(usize),
    Remove(usize),
    OpenConfig,
    Cancelled,
}

fn run_interactive(config: &HerdConfig) -> Result<ConfigAction> {
    let mut selected: usize = 0;
    let mut stdout = io::stdout();

    terminal::enable_raw_mode()?;
    execute!(stdout, terminal::EnterAlternateScreen, cursor::Hide)?;

    let result = config_loop(&mut stdout, config, &mut selected);

    execute!(stdout, cursor::Show, terminal::LeaveAlternateScreen)?;
    terminal::disable_raw_mode()?;

    result
}

fn config_loop(
    stdout: &mut io::Stdout,
    config: &HerdConfig,
    selected: &mut usize,
) -> Result<ConfigAction> {
    loop {
        draw_config(stdout, config, *selected)?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match (key.modifiers, key.code) {
                (KeyModifiers::NONE, KeyCode::Esc) |
                (KeyModifiers::CONTROL, KeyCode::Char('c')) => {
                    return Ok(ConfigAction::Cancelled);
                }
                (KeyModifiers::NONE, KeyCode::Up) => {
                    if *selected > 0 { *selected -= 1; }
                }
                (KeyModifiers::NONE, KeyCode::Down) => {
                    if *selected + 1 < config.projects.len() { *selected += 1; }
                }
                (KeyModifiers::NONE, KeyCode::Char('e') | KeyCode::Enter) => {
                    return Ok(ConfigAction::Edit(*selected));
                }
                (KeyModifiers::NONE, KeyCode::Char('r')) => {
                    return Ok(ConfigAction::Remove(*selected));
                }
                (KeyModifiers::NONE, KeyCode::Char('o')) => {
                    return Ok(ConfigAction::OpenConfig);
                }
                _ => {}
            }
        }
    }
}

fn draw_config(
    stdout: &mut io::Stdout,
    config: &HerdConfig,
    selected: usize,
) -> Result<()> {
    let (cols, rows) = terminal::size()?;
    let max_items = (rows as usize).saturating_sub(6);

    queue!(stdout, cursor::MoveTo(0, 0), Clear(ClearType::All))?;

    // Header
    queue!(stdout,
        SetForegroundColor(Color::Cyan),
        style::Print("  herd config"),
        ResetColor,
        style::Print(format!("  ({} projects)\r\n", config.projects.len())),
    )?;

    let divider: String = "─".repeat(cols as usize);
    queue!(stdout,
        SetForegroundColor(Color::DarkGrey),
        style::Print(&divider),
        style::Print("\r\n"),
        ResetColor,
    )?;

    // Project list with details
    let start = if selected >= max_items { selected - max_items + 1 } else { 0 };
    let end = config.projects.len().min(start + max_items);

    for i in start..end {
        let proj = &config.projects[i];
        let is_selected = i == selected;

        if is_selected {
            queue!(stdout,
                SetForegroundColor(Color::Black),
                style::SetBackgroundColor(Color::Cyan),
            )?;
        }

        let name_col = format!(" {} ", proj.name);
        let branch = proj.main_branch.as_deref().unwrap_or("main");
        let agent = proj.agent_command.as_ref()
            .map(|v| v.join(" "))
            .unwrap_or_else(|| "copilot".to_string());
        let roots = proj.git_roots.len();

        let detail = format!(
            "branch={} agent={} roots={}",
            branch, agent, roots,
        );

        let line = format!("{:<30} {}", name_col, detail);
        let padded = format!("{:<width$}", line, width = cols as usize);
        queue!(stdout, style::Print(padded))?;

        if is_selected {
            queue!(stdout, ResetColor)?;
        }
        queue!(stdout, style::Print("\r\n"))?;

        // Show detail for selected project
        if is_selected && !is_selected {
            // Reserved for expanded detail view
        }
    }

    for _ in (end - start)..max_items {
        queue!(stdout, style::Print("\r\n"))?;
    }

    // Selected project detail panel
    if selected < config.projects.len() {
        let proj = &config.projects[selected];
        queue!(stdout,
            SetForegroundColor(Color::DarkGrey),
            style::Print(&divider),
            style::Print("\r\n"),
            ResetColor,
        )?;

        // Show git roots
        for root in &proj.git_roots {
            queue!(stdout,
                SetForegroundColor(Color::DarkGrey),
                style::Print(format!("  📁 {}\r\n", root.display())),
                ResetColor,
            )?;
        }
        if let Some(url) = &proj.remote_url {
            queue!(stdout,
                SetForegroundColor(Color::DarkGrey),
                style::Print(format!("  🔗 {}\r\n", url)),
                ResetColor,
            )?;
        }
        if proj.admin_required {
            queue!(stdout,
                SetForegroundColor(Color::Yellow),
                style::Print("  ⚠ Requires administrator\r\n"),
                ResetColor,
            )?;
        }
    }

    // Footer
    queue!(stdout,
        cursor::MoveTo(0, rows - 1),
        SetForegroundColor(Color::DarkGrey),
        style::Print("  [e]dit  [r]emove  [o]pen config  ↑↓ navigate  esc quit"),
        ResetColor,
    )?;

    stdout.flush()?;
    Ok(())
}
