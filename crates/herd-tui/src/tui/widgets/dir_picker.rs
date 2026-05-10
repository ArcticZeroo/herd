use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::style::Style;
use std::path::{Path, PathBuf};

use crate::tui::theme::Theme;

/// Mode the picker is currently in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PickerMode {
    /// Text input with tab-completion
    Input,
    /// Full directory browser tree
    Browser,
}

/// Result of handling a key event.
#[derive(Debug)]
pub enum PickerEvent {
    /// Key was consumed, no result yet
    Consumed,
    /// User selected/confirmed a directory
    Selected(PathBuf),
    /// User cancelled (Esc in browser mode goes back to input)
    Cancelled,
    /// Key was not consumed by the picker
    Ignored,
}

/// A reusable directory picker component.
#[derive(Debug)]
pub struct DirPicker {
    pub mode: PickerMode,
    /// Current text input value
    pub input: String,
    /// Tab-completion state
    completions: Vec<String>,
    completion_index: usize,
    /// Browser state
    browser_entries: Vec<DirEntry>,
    browser_selected: usize,
    browser_path: PathBuf,
    /// Whether we're showing the drive list (Windows)
    browsing_drives: bool,
    /// Message to display (e.g., "no matches")
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
struct DirEntry {
    name: String,
    path: PathBuf,
    #[allow(dead_code)]
    is_dir: bool,
    #[allow(dead_code)]
    expanded: bool,
    depth: usize,
}

impl DirPicker {
    /// Create a new picker starting with the given input text.
    pub fn new(initial: &str) -> Self {
        Self {
            mode: PickerMode::Input,
            input: initial.to_string(),
            completions: Vec::new(),
            completion_index: 0,
            browser_entries: Vec::new(),
            browser_selected: 0,
            browser_path: PathBuf::new(),
            browsing_drives: false,
            message: None,
        }
    }

    /// Handle a key event. Returns what happened.
    pub fn handle_key(&mut self, key: KeyEvent) -> PickerEvent {
        // Ctrl+B or F2 toggles mode
        if key.code == KeyCode::F(2)
            || (key.code == KeyCode::Char('b') && key.modifiers.contains(KeyModifiers::CONTROL))
        {
            return self.toggle_mode();
        }

        match self.mode {
            PickerMode::Input => self.handle_input_key(key),
            PickerMode::Browser => self.handle_browser_key(key),
        }
    }

    /// Render the picker in the given area.
    pub fn render(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        match self.mode {
            PickerMode::Input => self.render_input(frame, area, theme),
            PickerMode::Browser => self.render_browser(frame, area, theme),
        }
    }

    /// Get the current input value.
    pub fn value(&self) -> &str {
        &self.input
    }

    /// Whether this picker is capturing all input (always true when visible).
    pub fn captures_input(&self) -> bool {
        true
    }

    fn toggle_mode(&mut self) -> PickerEvent {
        match self.mode {
            PickerMode::Input => {
                self.mode = PickerMode::Browser;
                let path = if self.input.is_empty() {
                    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                } else {
                    let p = PathBuf::from(&self.input);
                    if p.is_dir() {
                        p
                    } else {
                        p.parent()
                            .map(|pp| pp.to_path_buf())
                            .unwrap_or_else(|| {
                                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                            })
                    }
                };
                self.browser_path = path;
                self.load_browser_entries();
            }
            PickerMode::Browser => {
                self.mode = PickerMode::Input;
                self.input = self.browser_path.to_string_lossy().to_string();
            }
        }
        PickerEvent::Consumed
    }

    fn handle_input_key(&mut self, key: KeyEvent) -> PickerEvent {
        match key.code {
            KeyCode::Tab => {
                if self.completions.is_empty() {
                    self.compute_completions();
                    if self.completions.is_empty() {
                        self.message = Some("No matches".to_string());
                        return PickerEvent::Consumed;
                    }
                } else {
                    self.completion_index =
                        (self.completion_index + 1) % self.completions.len();
                }

                if let Some(completion) = self.completions.get(self.completion_index) {
                    self.input = completion.clone();
                    // If only one match and it's a dir, append separator
                    if self.completions.len() == 1 {
                        let p = Path::new(&self.input);
                        if p.is_dir()
                            && !self.input.ends_with('\\')
                            && !self.input.ends_with('/')
                        {
                            self.input.push(std::path::MAIN_SEPARATOR);
                        }
                    }
                    self.message = Some(format!(
                        "{}/{}",
                        self.completion_index + 1,
                        self.completions.len()
                    ));
                }
                PickerEvent::Consumed
            }
            KeyCode::Enter => {
                let path = PathBuf::from(&self.input);
                PickerEvent::Selected(path)
            }
            KeyCode::Backspace => {
                self.input.pop();
                self.completions.clear();
                self.message = None;
                PickerEvent::Consumed
            }
            KeyCode::Char(c) => {
                self.input.push(c);
                self.completions.clear();
                self.message = None;
                PickerEvent::Consumed
            }
            KeyCode::Esc => PickerEvent::Cancelled,
            _ => PickerEvent::Ignored,
        }
    }

    fn handle_browser_key(&mut self, key: KeyEvent) -> PickerEvent {
        match key.code {
            KeyCode::Up => {
                if self.browser_selected > 0 {
                    self.browser_selected -= 1;
                }
                PickerEvent::Consumed
            }
            KeyCode::Down => {
                if self.browser_selected + 1 < self.browser_entries.len() {
                    self.browser_selected += 1;
                }
                PickerEvent::Consumed
            }
            KeyCode::Enter => {
                if self.browsing_drives {
                    // Selected a drive — navigate into it
                    if let Some(entry) = self.browser_entries.get(self.browser_selected) {
                        self.browser_path = entry.path.clone();
                        self.browsing_drives = false;
                        self.load_browser_entries();
                    }
                    return PickerEvent::Consumed;
                }
                if let Some(entry) = self.browser_entries.get(self.browser_selected) {
                    if entry.name == "." {
                        return PickerEvent::Selected(self.browser_path.clone());
                    } else if entry.name == ".." {
                        if self.browser_path.parent().is_some()
                            && self.browser_path.parent() != Some(Path::new(""))
                        {
                            self.browser_path =
                                self.browser_path.parent().unwrap().to_path_buf();
                            self.load_browser_entries();
                        } else {
                            self.browsing_drives = true;
                            self.load_drive_entries();
                        }
                        return PickerEvent::Consumed;
                    } else if entry.name.contains("Switch drive") {
                        self.browsing_drives = true;
                        self.load_drive_entries();
                        return PickerEvent::Consumed;
                    } else {
                        self.browser_path = entry.path.clone();
                        self.load_browser_entries();
                        return PickerEvent::Consumed;
                    }
                }
                PickerEvent::Consumed
            }
            KeyCode::Backspace => {
                if self.browsing_drives {
                    return PickerEvent::Consumed;
                }
                if self.browser_path.parent().is_some()
                    && self.browser_path.parent() != Some(Path::new(""))
                {
                    self.browser_path =
                        self.browser_path.parent().unwrap().to_path_buf();
                    self.load_browser_entries();
                } else {
                    self.browsing_drives = true;
                    self.load_drive_entries();
                }
                PickerEvent::Consumed
            }
            KeyCode::Esc => {
                self.mode = PickerMode::Input;
                self.input = self.browser_path.to_string_lossy().to_string();
                PickerEvent::Cancelled
            }
            _ => PickerEvent::Ignored,
        }
    }

    fn compute_completions(&mut self) {
        let (parent, partial) = if self.input.ends_with('\\') || self.input.ends_with('/') {
            (PathBuf::from(&self.input), String::new())
        } else {
            let path = Path::new(&self.input);
            let parent = path
                .parent()
                .unwrap_or(Path::new("."))
                .to_path_buf();
            let partial = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_lowercase();
            (parent, partial)
        };

        let entries = match std::fs::read_dir(&parent) {
            Ok(entries) => entries,
            Err(_) => {
                self.completions.clear();
                return;
            }
        };

        self.completions = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_lowercase();
                partial.is_empty() || name.starts_with(&partial)
            })
            .map(|e| {
                let full = parent.join(e.file_name());
                full.to_string_lossy().to_string()
            })
            .collect();

        self.completions.sort();
        self.completion_index = 0;
    }

    fn load_browser_entries(&mut self) {
        self.browser_entries.clear();

        // "switch drive" shortcut at top — rare but immediately accessible
        #[cfg(windows)]
        {
            self.browser_entries.push(DirEntry {
                name: "⇐ Switch drive".to_string(),
                path: PathBuf::new(),
                is_dir: true,
                expanded: false,
                depth: 0,
            });
        }

        // "select current" entry
        self.browser_entries.push(DirEntry {
            name: ".".to_string(),
            path: self.browser_path.clone(),
            is_dir: true,
            expanded: false,
            depth: 0,
        });

        // "go up" — at drive root this navigates to drive list
        self.browser_entries.push(DirEntry {
            name: "..".to_string(),
            path: self.browser_path.parent().map(|p| p.to_path_buf())
                .unwrap_or_default(),
            is_dir: true,
            expanded: false,
            depth: 0,
        });

        // List subdirectories
        if let Ok(entries) = std::fs::read_dir(&self.browser_path) {
            let mut dirs: Vec<_> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .map(|e| DirEntry {
                    name: e.file_name().to_string_lossy().to_string(),
                    path: e.path(),
                    is_dir: true,
                    expanded: false,
                    depth: 0,
                })
                .collect();
            dirs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            self.browser_entries.extend(dirs);
        }

        // Default selection to "." (skip "switch drive" entry on Windows)
        #[cfg(windows)]
        { self.browser_selected = 1; }
        #[cfg(not(windows))]
        { self.browser_selected = 0; }
    }

    /// List available drives (Windows). Falls back to just "/" on non-Windows.
    fn load_drive_entries(&mut self) {
        self.browser_entries.clear();

        #[cfg(windows)]
        {
            // Check drives A-Z
            for letter in b'A'..=b'Z' {
                let drive = format!("{}:\\", letter as char);
                let path = PathBuf::from(&drive);
                if path.exists() {
                    self.browser_entries.push(DirEntry {
                        name: drive,
                        path,
                        is_dir: true,
                        expanded: false,
                        depth: 0,
                    });
                }
            }
        }

        #[cfg(not(windows))]
        {
            self.browser_entries.push(DirEntry {
                name: "/".to_string(),
                path: PathBuf::from("/"),
                is_dir: true,
                expanded: false,
                depth: 0,
            });
        }

        self.browser_selected = 0;
    }

    fn render_input(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let block = Block::default()
            .title(" Directory ")
            .borders(Borders::ALL)
            .border_style(theme.border_style(true));

        let inner = block.inner(area);
        frame.render_widget(block, area);

        if inner.height == 0 || inner.width == 0 {
            return;
        }

        // Render input line with cursor
        let cursor_char = "█";
        let input_line = Line::from(vec![
            Span::styled(&self.input, Style::default().fg(theme.fg)),
            Span::styled(cursor_char, Style::default().fg(theme.accent)),
        ]);
        let input_paragraph = Paragraph::new(input_line);
        let input_area = Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        };
        frame.render_widget(input_paragraph, input_area);

        // Render hint/message below
        if inner.height > 1 {
            let hint_area = Rect {
                x: inner.x,
                y: inner.y + 1,
                width: inner.width,
                height: inner.height - 1,
            };

            let hint_text = if let Some(ref msg) = self.message {
                msg.clone()
            } else {
                "Tab: complete | Enter: select | Ctrl+B/F2: browse".to_string()
            };

            let hint = Paragraph::new(Line::from(Span::styled(
                hint_text,
                theme.dimmed(),
            )));
            frame.render_widget(hint, hint_area);
        }
    }

    fn render_browser(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let title = if self.browsing_drives {
            " 💽 Select a drive ".to_string()
        } else {
            format!(" 📁 {} ", self.browser_path.display())
        };
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(theme.border_style(true));

        let inner = block.inner(area);
        frame.render_widget(block, area);

        if inner.height == 0 || inner.width == 0 {
            return;
        }

        let items: Vec<ListItem> = self
            .browser_entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let prefix = "  ".repeat(entry.depth);
                let label = if self.browsing_drives {
                    format!("{prefix}💽 {}", entry.name)
                } else if entry.name.contains("Switch drive") {
                    format!("{prefix}💽 {}", entry.name)
                } else {
                    match entry.name.as_str() {
                        "." => format!("{prefix}[.] (select this directory)"),
                        ".." => format!("{prefix}[..] (go up)"),
                        _ => format!("{prefix}📂 {}", entry.name),
                    }
                };

                let style = if i == self.browser_selected {
                    theme.selected()
                } else {
                    Style::default().fg(theme.fg)
                };

                ListItem::new(Line::from(Span::styled(label, style)))
            })
            .collect();

        let list = List::new(items);
        frame.render_widget(list, inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn key_ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn test_new_picker() {
        let picker = DirPicker::new("");
        assert_eq!(picker.mode, PickerMode::Input);
        assert_eq!(picker.input, "");
        assert!(picker.completions.is_empty());
        assert_eq!(picker.completion_index, 0);
        assert!(picker.message.is_none());
        assert!(picker.captures_input());

        let picker2 = DirPicker::new("C:\\Users");
        assert_eq!(picker2.value(), "C:\\Users");
    }

    #[test]
    fn test_tab_completion_basic() {
        let temp = tempfile::tempdir().unwrap();
        let sub_a = temp.path().join("alpha");
        let sub_b = temp.path().join("beta");
        std::fs::create_dir(&sub_a).unwrap();
        std::fs::create_dir(&sub_b).unwrap();

        // Set input to temp dir path with trailing separator to list all
        let mut picker = DirPicker::new(
            &format!("{}{}", temp.path().display(), std::path::MAIN_SEPARATOR),
        );
        picker.compute_completions();
        assert_eq!(picker.completions.len(), 2);
        assert!(picker.completions.iter().any(|c| c.contains("alpha")));
        assert!(picker.completions.iter().any(|c| c.contains("beta")));

        // Test partial match
        let mut picker2 = DirPicker::new(
            &format!("{}{}al", temp.path().display(), std::path::MAIN_SEPARATOR),
        );
        picker2.compute_completions();
        assert_eq!(picker2.completions.len(), 1);
        assert!(picker2.completions[0].contains("alpha"));
    }

    #[test]
    fn test_browser_load() {
        let temp = tempfile::tempdir().unwrap();
        let sub_a = temp.path().join("dir_a");
        let sub_b = temp.path().join("dir_b");
        let _file = temp.path().join("file.txt");
        std::fs::create_dir(&sub_a).unwrap();
        std::fs::create_dir(&sub_b).unwrap();
        std::fs::write(temp.path().join("file.txt"), "hello").unwrap();

        let mut picker = DirPicker::new("");
        picker.browser_path = temp.path().to_path_buf();
        picker.load_browser_entries();

        // On Windows: "⇐ Switch drive", ".", "..", "dir_a", "dir_b"
        // On non-Windows: ".", "..", "dir_a", "dir_b"
        // (file.txt excluded since it's not a dir)
        let names: Vec<&str> = picker
            .browser_entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert!(names.contains(&"."));
        assert!(names.contains(&".."));
        assert!(names.contains(&"dir_a"));
        assert!(names.contains(&"dir_b"));
        // Files should NOT appear
        assert!(!names.contains(&"file.txt"));
    }

    #[test]
    fn test_picker_mode_switch() {
        let mut picker = DirPicker::new("");
        assert_eq!(picker.mode, PickerMode::Input);

        // Ctrl+B switches to browser
        let event = picker.handle_key(key_ctrl('b'));
        assert!(matches!(event, PickerEvent::Consumed));
        assert_eq!(picker.mode, PickerMode::Browser);

        // F2 switches back to input
        let event = picker.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        assert!(matches!(event, PickerEvent::Consumed));
        assert_eq!(picker.mode, PickerMode::Input);
    }

    #[test]
    fn test_input_char_handling() {
        let mut picker = DirPicker::new("");

        picker.handle_key(key(KeyCode::Char('h')));
        picker.handle_key(key(KeyCode::Char('e')));
        picker.handle_key(key(KeyCode::Char('l')));
        picker.handle_key(key(KeyCode::Char('l')));
        picker.handle_key(key(KeyCode::Char('o')));
        assert_eq!(picker.value(), "hello");

        picker.handle_key(key(KeyCode::Backspace));
        assert_eq!(picker.value(), "hell");
    }

    #[test]
    fn test_enter_in_input_mode() {
        let mut picker = DirPicker::new("C:\\some\\path");
        let event = picker.handle_key(key(KeyCode::Enter));
        match event {
            PickerEvent::Selected(path) => {
                assert_eq!(path, PathBuf::from("C:\\some\\path"));
            }
            _ => panic!("Expected PickerEvent::Selected"),
        }
    }
}
