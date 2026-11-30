//! Find (F3): case-folded scan of the rows' text, the current match, select it and show it
//! (`select_between` + `ensure_index_visible`). Older history is asked of the thread, not here.

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;

/// A match: the row and the byte range in its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub row: usize,
    pub range: std::ops::Range<usize>,
}

#[derive(Clone)]
pub struct FindController {
    pub query: rtwk::editing::TextEditingController,
    pub matches: Rc<ValueNotifier<Vec<Match>>>,
    pub current: Rc<ValueNotifier<Option<usize>>>,
}

impl FindController {
    /// Scans `texts` for the query, case-folded.
    pub fn search(&self, texts: &[String]) {}
    /// The next (`true`) or previous match; wraps.
    pub fn step(&self, forward: bool) {}
}

impl Default for FindController {
    fn default() -> Self {
        FindController {
            query: rtwk::editing::TextEditingController::new(""),
            matches: Rc::new(ValueNotifier::new(Vec::new())),
            current: Rc::new(ValueNotifier::new(None)),
        }
    }
}
