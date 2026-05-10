/// Central keybinding label constants. Use these in hint bars and messages
/// so that changes to keybindings only need to happen in one place.
pub mod keys {
    // Global
    pub const QUIT: &str = "q / Ctrl+c";
    pub const ESC: &str = "Esc";
    pub const TAB_DASHBOARD: &str = "1";
    pub const TAB_PROJECTS: &str = "2";
    pub const ARROWS_SWITCH: &str = "← / →";
    pub const SEARCH: &str = "/";
    pub const HELP: &str = "?";
    pub const LOGS: &str = "l";
    pub const REFRESH: &str = "F5";

    // Shared
    pub const NEW_TASK: &str = "t";
    pub const ADOPT_SESSION: &str = "r";
    pub const MOVE_DOWN: &str = "j / ↓";
    pub const MOVE_UP: &str = "k / ↑";
    pub const ENTER: &str = "Enter";

    // Dashboard
    pub const PAUSE_RESUME: &str = "p";
    pub const MARK_DONE: &str = "d";
    pub const DELETE_TASK: &str = "x";
    pub const TAB_FOCUS: &str = "Tab";

    // Project browser
    pub const NEW_PROJECT: &str = "n";
    pub const ADD_GIT_ROOT: &str = "a";

    // Wizard
    pub const BACK: &str = "Shift+Tab";
}

#[derive(Debug, Clone)]
pub struct KeyBinding {
    pub keys: &'static str,
    pub description: &'static str,
    pub context: KeyContext,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyContext {
    Global,
    Dashboard,
    ProjectBrowser,
    TaskSearch,
    AgentAttach,
    Wizard,
}

impl KeyContext {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Dashboard => "Dashboard",
            Self::ProjectBrowser => "Projects",
            Self::TaskSearch => "Search",
            Self::AgentAttach => "Agent",
            Self::Wizard => "Wizard",
        }
    }
}

pub fn all_bindings() -> Vec<KeyBinding> {
    use keys::*;
    vec![
        KeyBinding { keys: QUIT, description: "Quit", context: KeyContext::Global },
        KeyBinding { keys: ESC, description: "Back / close overlay", context: KeyContext::Global },
        KeyBinding { keys: TAB_DASHBOARD, description: "Dashboard", context: KeyContext::Global },
        KeyBinding { keys: TAB_PROJECTS, description: "Projects", context: KeyContext::Global },
        KeyBinding { keys: ARROWS_SWITCH, description: "Switch between views", context: KeyContext::Global },
        KeyBinding { keys: SEARCH, description: "Search tasks", context: KeyContext::Global },
        KeyBinding { keys: HELP, description: "Help", context: KeyContext::Global },
        KeyBinding { keys: LOGS, description: "Logs", context: KeyContext::Global },
        KeyBinding { keys: REFRESH, description: "Refresh data", context: KeyContext::Global },
        KeyBinding { keys: MOVE_DOWN, description: "Move down", context: KeyContext::Dashboard },
        KeyBinding { keys: MOVE_UP, description: "Move up", context: KeyContext::Dashboard },
        KeyBinding { keys: ENTER, description: "Attach to task", context: KeyContext::Dashboard },
        KeyBinding { keys: NEW_TASK, description: "New task", context: KeyContext::Dashboard },
        KeyBinding { keys: PAUSE_RESUME, description: "Pause / resume task", context: KeyContext::Dashboard },
        KeyBinding { keys: MARK_DONE, description: "Mark task done", context: KeyContext::Dashboard },
        KeyBinding { keys: DELETE_TASK, description: "Delete task", context: KeyContext::Dashboard },
        KeyBinding { keys: ADOPT_SESSION, description: "Adopt Copilot session", context: KeyContext::Dashboard },
        KeyBinding { keys: TAB_FOCUS, description: "Cycle focus (list ↔ details)", context: KeyContext::Dashboard },
        KeyBinding { keys: MOVE_DOWN, description: "Move down", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: MOVE_UP, description: "Move up", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: ENTER, description: "Expand / collapse", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: NEW_TASK, description: "New task for project", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: NEW_PROJECT, description: "Register new project", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: ADD_GIT_ROOT, description: "Add git root to project", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: ADOPT_SESSION, description: "Adopt Copilot session", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "Type", description: "Filter tasks", context: KeyContext::TaskSearch },
        KeyBinding { keys: "↑ / ↓", description: "Navigate results", context: KeyContext::TaskSearch },
        KeyBinding { keys: ENTER, description: "Attach to selected", context: KeyContext::TaskSearch },
        KeyBinding { keys: ESC, description: "Close search", context: KeyContext::TaskSearch },
        KeyBinding { keys: "o", description: "Open in terminal", context: KeyContext::AgentAttach },
        KeyBinding { keys: "f", description: "Toggle follow mode", context: KeyContext::AgentAttach },
        KeyBinding { keys: MOVE_DOWN, description: "Scroll down", context: KeyContext::AgentAttach },
        KeyBinding { keys: MOVE_UP, description: "Scroll up", context: KeyContext::AgentAttach },
        KeyBinding { keys: "G", description: "Jump to bottom", context: KeyContext::AgentAttach },
        KeyBinding { keys: "g", description: "Jump to top", context: KeyContext::AgentAttach },
        KeyBinding { keys: BACK, description: "Previous step", context: KeyContext::Wizard },
        KeyBinding { keys: ENTER, description: "Confirm step / create", context: KeyContext::Wizard },
        KeyBinding { keys: ESC, description: "Cancel wizard", context: KeyContext::Wizard },
    ]
}
