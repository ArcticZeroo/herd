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
    vec![
        KeyBinding { keys: "q / Ctrl+c", description: "Quit", context: KeyContext::Global },
        KeyBinding { keys: "Esc", description: "Back / close overlay", context: KeyContext::Global },
        KeyBinding { keys: "1", description: "Dashboard", context: KeyContext::Global },
        KeyBinding { keys: "2", description: "Projects", context: KeyContext::Global },
        KeyBinding { keys: "← / →", description: "Switch between views", context: KeyContext::Global },
        KeyBinding { keys: "/", description: "Search tasks", context: KeyContext::Global },
        KeyBinding { keys: "?", description: "Help", context: KeyContext::Global },
        KeyBinding { keys: "l", description: "Logs", context: KeyContext::Global },
        KeyBinding { keys: "j / ↓", description: "Move down", context: KeyContext::Dashboard },
        KeyBinding { keys: "k / ↑", description: "Move up", context: KeyContext::Dashboard },
        KeyBinding { keys: "Enter", description: "Attach to task", context: KeyContext::Dashboard },
        KeyBinding { keys: "n", description: "New task", context: KeyContext::Dashboard },
        KeyBinding { keys: "p", description: "Pause / resume task", context: KeyContext::Dashboard },
        KeyBinding { keys: "d", description: "Mark task done", context: KeyContext::Dashboard },
        KeyBinding { keys: "r", description: "Refresh data", context: KeyContext::Dashboard },
        KeyBinding { keys: "Tab", description: "Cycle focus (list ↔ details)", context: KeyContext::Dashboard },
        KeyBinding { keys: "j / ↓", description: "Move down", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "k / ↑", description: "Move up", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "Enter", description: "Expand / collapse", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "t", description: "New task for project", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "n", description: "Register new project", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "a", description: "Add git root to project", context: KeyContext::ProjectBrowser },
        KeyBinding { keys: "Type", description: "Filter tasks", context: KeyContext::TaskSearch },
        KeyBinding { keys: "↑ / ↓", description: "Navigate results", context: KeyContext::TaskSearch },
        KeyBinding { keys: "Enter", description: "Attach to selected", context: KeyContext::TaskSearch },
        KeyBinding { keys: "Esc", description: "Close search", context: KeyContext::TaskSearch },
        KeyBinding { keys: "o", description: "Open in terminal", context: KeyContext::AgentAttach },
        KeyBinding { keys: "f", description: "Toggle follow mode", context: KeyContext::AgentAttach },
        KeyBinding { keys: "j / ↓", description: "Scroll down", context: KeyContext::AgentAttach },
        KeyBinding { keys: "k / ↑", description: "Scroll up", context: KeyContext::AgentAttach },
        KeyBinding { keys: "G", description: "Jump to bottom", context: KeyContext::AgentAttach },
        KeyBinding { keys: "g", description: "Jump to top", context: KeyContext::AgentAttach },
        KeyBinding { keys: "Tab", description: "Next field / step", context: KeyContext::Wizard },
        KeyBinding { keys: "Shift+Tab", description: "Previous field / step", context: KeyContext::Wizard },
        KeyBinding { keys: "Enter", description: "Confirm step", context: KeyContext::Wizard },
        KeyBinding { keys: "Esc", description: "Cancel wizard", context: KeyContext::Wizard },
    ]
}
