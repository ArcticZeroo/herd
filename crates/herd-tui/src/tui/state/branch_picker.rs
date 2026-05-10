/// State for the fzf-style branch picker.
#[derive(Debug, Default)]
pub struct BranchPickerState {
    /// All known branches (populated async).
    pub all_branches: Vec<herd_core::git_detect::BranchInfo>,
    /// True while the background fetch is in progress.
    pub loading: bool,
    /// Filtered view indices into `all_branches`.
    pub filtered_indices: Vec<usize>,
    /// Selected index within `filtered_indices`.
    pub selected: usize,
    /// The text the user has typed (doubles as filter and new-branch name).
    pub input: String,
}

impl BranchPickerState {
    pub fn refilter(&mut self) {
        let query = self.input.to_lowercase();
        if query.is_empty() {
            self.filtered_indices = (0..self.all_branches.len()).collect();
        } else {
            self.filtered_indices = self
                .all_branches
                .iter()
                .enumerate()
                .filter(|(_, b)| b.name.to_lowercase().contains(&query))
                .map(|(i, _)| i)
                .collect();
        }
        // When input is non-empty, row 0 = "create", so reset to 0 (the create option).
        // When input is empty, clamp to list bounds.
        if !self.input.trim().is_empty() {
            self.selected = 0;
        } else if self.filtered_indices.is_empty() {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(self.filtered_indices.len() - 1);
        }
    }

    /// Total number of rows (create row + filtered branches).
    pub fn total_rows(&self) -> usize {
        let has_create = !self.input.trim().is_empty();
        let base = self.filtered_indices.len();
        if has_create { 1 + base } else { base }
    }

    pub fn input_matches_existing(&self) -> bool {
        let q = self.input.trim();
        if q.is_empty() {
            return false;
        }
        self.all_branches.iter().any(|b| b.name == q)
    }

    pub fn selected_branch(&self) -> Option<&herd_core::git_detect::BranchInfo> {
        self.filtered_indices
            .get(self.selected)
            .and_then(|&idx| self.all_branches.get(idx))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WizardStep {
    #[default]
    SelectProject,
    BranchPicker,
    InitialPrompt,
}

impl WizardStep {
    pub fn next(self) -> Option<Self> {
        match self {
            Self::SelectProject => Some(Self::BranchPicker),
            Self::BranchPicker => Some(Self::InitialPrompt),
            Self::InitialPrompt => None,
        }
    }

    pub fn prev(self) -> Option<Self> {
        match self {
            Self::SelectProject => None,
            Self::BranchPicker => Some(Self::SelectProject),
            Self::InitialPrompt => Some(Self::BranchPicker),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::SelectProject => "Select Project",
            Self::BranchPicker => "Branch",
            Self::InitialPrompt => "Initial Prompt",
        }
    }
}

#[derive(Debug, Default)]
pub struct TaskWizardState {
    pub step: WizardStep,
    pub selected_project: Option<usize>,
    pub branch_name: String,
    pub initial_prompt: String,
    /// Branch picker state (populated async after project selection).
    pub branch_picker: BranchPickerState,
    /// When true, an existing worktree will be reused (no creation needed).
    pub using_existing_worktree: bool,
}
