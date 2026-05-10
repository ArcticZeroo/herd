#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SearchFilter {
    #[default]
    All,
    Mine,
    Discovered,
}

impl SearchFilter {
    pub fn next(self) -> Self {
        match self {
            SearchFilter::All => SearchFilter::Mine,
            SearchFilter::Mine => SearchFilter::Discovered,
            SearchFilter::Discovered => SearchFilter::All,
        }
    }
}

#[derive(Debug, Default)]
pub struct TaskSearchState {
    pub query: String,
    pub cursor_pos: usize,
    pub selected_index: usize,
    pub filter: SearchFilter,
}
