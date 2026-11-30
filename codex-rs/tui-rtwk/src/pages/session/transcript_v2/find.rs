//! Find (F3): a case-folded scan of the rows' text, the current match shown by selecting it
//! (`select_between`) and scrolling to it (`ensure_index_visible`), the query a
//! `TextEditingController` that the footer's `TextField` edits. Older history is asked of the
//! thread through the host's `older` (the page raises `Intent::LoadOlderHistory`); a page that
//! joins calls [`FindController::refresh`] again and the search goes on.
//!
//! The controller keeps no copy of the thread: the owner of the modes calls [`refresh`] when the
//! query, the rows or the history change, and [`key`] for the keys of the mode, each with a
//! [`Host`] that shows the rows as they are now.
//!
//! [`refresh`]: FindController::refresh
//! [`key`]: FindController::key

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::TextEditingController;
use rtwk::focus::{FocusNode, KeyPress};
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::SelectionAreaController;

use codex_tui_core::keymap::fixed::{
    HISTORY_NEXT, HISTORY_PREVIOUS, POPUP_NEXT, POPUP_PREVIOUS, SEARCH_ACCEPT, SEARCH_CANCEL,
};
use codex_tui_core::threads::HistoryState;

use super::select::Doc;
use crate::keymap::pressed_fixed;

/// A match: the row (oldest first) and the byte range in its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub row: usize,
    pub range: Range<usize>,
}

/// Where Find is: not open, typing the query (the footer's field has the keys), or reading the
/// match it found (Enter accepted it; the transcript's own keys work again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Closed,
    Editing,
    Reading,
}

/// What the search has found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    /// No query yet (or none asked since the reader moved away).
    #[default]
    Idle,
    /// A match is shown.
    Found,
    /// The next match is in history the thread does not hold yet.
    Awaiting,
    /// Nothing more in the direction asked (a match may still be shown).
    Exhausted,
}

/// What a key of the mode asks of the one who owns the modes.
#[derive(Debug, PartialEq, Eq)]
pub enum Keyed {
    /// Not a key of the mode (the footer's field or the transcript takes it).
    Pass,
    Taken,
    /// Find ended (already cleaned); `latest` (Esc over a read match) follows the tail, else the
    /// list is back where it was when Find began.
    Leave {
        latest: bool,
    },
}

/// The rows Find searches, as they are now, and what it may ask of the page.
pub struct Host<'a, 'd> {
    pub doc: &'a Doc<'d>,
    pub history: HistoryState,
    /// Asks the thread for its next older page.
    pub older: &'a dyn Fn(),
    /// Makes row `row` show what a match in it needs (opens the fold that hides it).
    pub reveal: &'a dyn Fn(usize),
}

/// A match as text: its row's text and the byte range in it.
type Shown = (String, Range<usize>);

#[derive(Clone)]
pub struct FindController {
    pub query: TextEditingController,
    /// The query field's focus: the footer's `TextField` has it, the mode takes it on `begin`.
    pub field: FocusNode,
    pub phase: Rc<ValueNotifier<Phase>>,
    pub progress: Rc<ValueNotifier<Progress>>,
    pub matches: Rc<ValueNotifier<Vec<Match>>>,
    /// The index in `matches` of the match on the screen.
    pub current: Rc<ValueNotifier<Option<usize>>>,
    /// The match on the screen as text (its row's text and the range), so it is found again when
    /// rows move under it (an older page joins, an answer streams on).
    shown: Rc<RefCell<Option<Shown>>>,
    /// The query the last scan was for.
    scanned: Rc<RefCell<String>>,
    /// A step to an older match waits for history.
    wants_older: Rc<Cell<bool>>,
    /// The list's offset when Find began.
    origin: Rc<Cell<Option<i64>>>,
}

impl Default for FindController {
    fn default() -> Self {
        FindController {
            query: TextEditingController::new(""),
            field: FocusNode::new(),
            phase: Rc::new(ValueNotifier::new(Phase::Closed)),
            progress: Rc::new(ValueNotifier::new(Progress::Idle)),
            matches: Rc::new(ValueNotifier::new(Vec::new())),
            current: Rc::new(ValueNotifier::new(None)),
            shown: Rc::default(),
            scanned: Rc::default(),
            wants_older: Rc::default(),
            origin: Rc::default(),
        }
    }
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The matches of `query` in `texts`, case-folded, in order, not overlapping.
pub fn scan(texts: &[String], query: &str) -> Vec<Match> {
    let q: Vec<char> = query.chars().map(fold).collect();
    let mut found = Vec::new();
    if q.is_empty() {
        return found;
    }
    for (row, text) in texts.iter().enumerate() {
        let hay: Vec<(usize, char)> = text.char_indices().map(|(i, c)| (i, fold(c))).collect();
        let mut at = 0;
        while at + q.len() <= hay.len() {
            if !hay[at..at + q.len()]
                .iter()
                .map(|h| h.1)
                .eq(q.iter().copied())
            {
                at += 1;
                continue;
            }
            let after = at + q.len();
            let end = hay.get(after).map_or(text.len(), |h| h.0);
            found.push(Match {
                row,
                range: hay[at].0..end,
            });
            at = after;
        }
    }
    found
}

impl FindController {
    /// Opens Find (or goes back to typing): the query stays, the search runs again.
    pub fn begin(&self, host: &Host) {
        if self.phase.value() == Phase::Closed {
            let at = host.doc.list.try_position().ok();
            self.origin.set(at.map(|p| p.pixels()));
        }
        self.phase.set_value(Phase::Editing);
        self.field.request_focus();
        self.refresh(host);
    }

    /// Closes Find: no query, no match on the screen; `back` puts the list where it was.
    pub fn end(&self, doc: &Doc, back: bool) {
        self.phase.set_value(Phase::Closed);
        self.query.clear();
        self.matches.set_value(Vec::new());
        self.current.set_value(None);
        self.progress.set_value(Progress::Idle);
        self.wants_older.set(false);
        self.scanned.borrow_mut().clear();
        if self.shown.take().is_some() {
            doc.area.clear();
        }
        if let Some(offset) = self
            .origin
            .take()
            .filter(|_| back && doc.list.has_clients())
        {
            doc.list.jump_to(offset);
        }
    }

    /// The reader selected something else: the selection owns the highlight until a step.
    fn paused(&self, area: &SelectionAreaController) -> bool {
        let shown = self.shown.borrow();
        shown
            .as_ref()
            .is_some_and(|(row, range)| area.has_selection() && area.text() != row[range.clone()])
    }

    /// Scans again (the query, the rows or the history changed): the match on the screen stays
    /// the one it was, a new query starts from the newest match, and a walk to older history
    /// goes on with the page that came.
    pub fn refresh(&self, host: &Host) {
        if self.phase.value() == Phase::Closed {
            return;
        }
        let (texts, keep, same) = self.read(host);
        if same && keep.is_some() && self.paused(host.doc.area) {
            self.current.set_value(keep);
            return;
        }
        self.settle(host, &texts, keep);
    }

    /// The matches now, and which of them is the one on the screen.
    fn read(&self, host: &Host) -> (Vec<String>, Option<usize>, bool) {
        let texts: Vec<String> = (0..host.doc.rows).map(|r| (host.doc.text)(r)).collect();
        let query = self.query.text();
        let same = *self.scanned.borrow() == *query;
        *self.scanned.borrow_mut() = query.to_string();
        let found = scan(&texts, &query);
        let keep = self
            .shown
            .borrow()
            .as_ref()
            .filter(|_| same)
            .and_then(|(row, range)| {
                let held = |m: &Match| texts[m.row] == *row && m.range == *range;
                found.iter().position(held)
            });
        self.matches.set_value(found);
        (texts, keep, same)
    }

    /// Moves to the match the search is after, or says why there is none.
    fn settle(&self, host: &Host, texts: &[String], keep: Option<usize>) {
        let found = self.matches.value();
        let older = self.wants_older.get();
        let target = match keep {
            Some(i) if older => i.checked_sub(1),
            Some(i) => Some(i),
            None => found.len().checked_sub(1),
        };
        if let Some(i) = target {
            self.wants_older.set(false);
            self.progress.set_value(Progress::Found);
            self.current.set_value(Some(i));
            self.show(host, texts, &found[i]);
            return;
        }
        self.current.set_value(keep);
        let walk = matches!(host.history, HistoryState::Partial | HistoryState::Failed);
        let wait = walk || host.history == HistoryState::Loading;
        if wait && (keep.is_none() || older) && !self.query.text().is_empty() {
            self.progress.set_value(Progress::Awaiting);
            if host.history == HistoryState::Partial {
                (host.older)();
            }
            return;
        }
        self.wants_older.set(false);
        let idle = self.query.text().is_empty();
        self.progress.set_value(if idle {
            Progress::Idle
        } else {
            Progress::Exhausted
        });
    }

    fn show(&self, host: &Host, texts: &[String], at: &Match) {
        (host.reveal)(at.row);
        let doc = host.doc;
        let item = doc.rows - 1 - at.row;
        let ends = (
            doc.list.selection_point(item, at.range.start),
            doc.list.selection_point(item, at.range.end),
        );
        if let (Some(from), Some(to)) = ends {
            doc.area.select_between(from, to);
        }
        doc.list.ensure_index_visible(item);
        *self.shown.borrow_mut() = Some((texts[at.row].clone(), at.range.clone()));
    }

    /// The next older (`ctrl+p`) or newer (`ctrl+n`) match from the one on the screen; past the
    /// oldest one the thread is asked for its older history, and on a failed ask this retries.
    pub fn step(&self, host: &Host, older: bool) {
        let (texts, keep, _) = self.read(host);
        let found = self.matches.value();
        let target = match keep {
            Some(i) if older => i.checked_sub(1),
            Some(i) => Some(i + 1).filter(|n| *n < found.len()),
            None => found.len().checked_sub(1),
        };
        if let Some(i) = target {
            self.wants_older.set(false);
            self.progress.set_value(Progress::Found);
            self.current.set_value(Some(i));
            self.show(host, &texts, &found[i]);
            return;
        }
        self.current.set_value(keep);
        let history = host.history;
        if older && history != HistoryState::Complete {
            self.wants_older.set(true);
            self.progress.set_value(Progress::Awaiting);
            if history != HistoryState::Loading {
                (host.older)();
            }
        } else if !found.is_empty() || !self.query.text().is_empty() {
            self.progress.set_value(Progress::Exhausted);
        }
    }

    /// A key of the mode. While typing, the query's field has every key but these. Enter and Esc
    /// (Ctrl+C) are the search keys of the fixed table; Ctrl+P and Ctrl+N have no row there yet.
    // sp-page (b): core `keymap::fixed` needs FIND_OLDER (ctrl+p) and FIND_NEWER (ctrl+n); until
    // then they are the popup's previous/next keys that are not the history's arrows.
    pub fn key(&self, host: &Host, key: &KeyPress) -> Keyed {
        let phase = self.phase.value();
        if phase == Phase::Closed {
            return Keyed::Pass;
        }
        if pressed_fixed(SEARCH_CANCEL, key) {
            if self.paused(host.doc.area) {
                // the match goes back over the reader's selection
                let (texts, keep, _) = self.read(host);
                self.settle(host, &texts, keep);
                return Keyed::Taken;
            }
            let latest = phase == Phase::Reading;
            self.end(host.doc, !latest);
            return Keyed::Leave { latest };
        }
        if pressed_fixed(SEARCH_ACCEPT, key) {
            // accepting a match reads it; an empty or unmatched query stays open
            let (current, progress) = (self.current.value(), self.progress.value());
            let accept =
                !self.query.text().is_empty() && (current.is_some() || progress == Progress::Idle);
            if accept && phase == Phase::Editing {
                self.phase.set_value(Phase::Reading);
                if current.is_none() {
                    self.progress.set_value(Progress::Idle);
                }
            }
            return Keyed::Taken;
        }
        // the popup's previous/next keys without the arrows
        let older = pressed_fixed(POPUP_PREVIOUS, key) && !pressed_fixed(HISTORY_PREVIOUS, key);
        if older || (pressed_fixed(POPUP_NEXT, key) && !pressed_fixed(HISTORY_NEXT, key)) {
            self.step(host, older);
            return Keyed::Taken;
        }
        Keyed::Pass
    }
}
