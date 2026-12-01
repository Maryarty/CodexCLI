//! Find (F3): a case-folded scan of the rows' region text (what the list's selection text is, a
//! row's lines), the current match shown by selecting it in the page's `SelectionArea`
//! (`modes.area.select_between` over `list.selection_point`) and scrolling to it
//! (`list.ensure_index_visible`). The query is a `TextEditingController` that the footer's
//! `TextField` edits. Older history is asked of the thread through the host's `older` (the page
//! raises `Intent::LoadOlderHistory`); a page that joins calls [`FindController::refresh`] again
//! and the search goes on.
//!
//! The controller keeps no copy of the thread and no row index: what it remembers of the match on
//! the screen is the row's key and the byte range, and the points it asked the area to select.
//! The owner of the modes calls [`refresh`](FindController::refresh) when the query, the rows or
//! the history change; a key of the mode is looked up in [`KEYS`] ([`command_of`]) and run with
//! [`run`](FindController::run), each with a [`Host`] that shows the rows as they are now.

use std::ops::Range;
use std::rc::Rc;

use rtwk::Key;
use rtwk::editing::{TextBuffer, TextEditingController, TextEditingValue};
use rtwk::focus::{FocusNode, KeyPress};
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::{SelectionAreaController, SelectionPoint};

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::fixed::{FIND_NEWER, FIND_OLDER, SEARCH_ACCEPT, SEARCH_CANCEL};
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

/// What the mode asks of the one who owns the modes after a command.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Stay,
    /// Find ended (already cleaned); `latest` (Esc over a read match) follows the tail, else the
    /// list is back where it was when Find began.
    Leave {
        latest: bool,
    },
}

/// What a key of the mode asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Cancel,
    Accept,
    Older,
    Newer,
}

/// The keys of the mode: Enter and Esc (Ctrl+C) are the search keys of the fixed table, and
/// `ctrl+p` / `ctrl+n` step to the older and newer match.
pub const KEYS: &[(ActionId, Verb)] = &[
    (SEARCH_CANCEL, Verb::Cancel),
    (SEARCH_ACCEPT, Verb::Accept),
    (FIND_OLDER, Verb::Older),
    (FIND_NEWER, Verb::Newer),
];

/// The command a key press is in [`KEYS`]. While typing, the query's field has every other key.
pub fn command_of(key: &KeyPress) -> Option<Verb> {
    KEYS.iter()
        .find(|(id, _)| pressed_fixed(*id, key))
        .map(|(_, command)| *command)
}

/// The rows Find searches, as they are now, and what it may ask of the page.
pub struct Host<'a, 'd> {
    pub doc: &'a Doc<'d>,
    pub history: HistoryState,
    /// What identifies a row across rebuilds (the plan's `Row::key`).
    pub key: &'a dyn Fn(usize) -> Key,
    /// Asks the thread for its next older page.
    pub older: &'a dyn Fn(),
    /// Makes row `row` show what a match in it needs (opens the fold that hides it).
    pub reveal: &'a dyn Fn(usize),
}

/// The longest query in bytes: an edit or paste past this bound is rejected/truncated and says so.
pub const QUERY_BYTES: usize = 4096;

/// The match on the screen: its row and range, and what the area was asked to select for it.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    key: Key,
    range: Range<usize>,
    asked: Option<(SelectionPoint, SelectionPoint)>,
}

#[derive(Clone)]
pub struct FindController {
    pub query: TextEditingController,
    /// The query field's focus: the footer's `TextField` takes it when it mounts (the footer
    /// gives it a scope of its own).
    pub field: FocusNode,
    pub phase: Rc<ValueNotifier<Phase>>,
    pub progress: Rc<ValueNotifier<Progress>>,
    pub matches: Rc<ValueNotifier<Vec<Match>>>,
    /// The index in `matches` of the match on the screen.
    pub current: Rc<ValueNotifier<Option<usize>>>,
    /// True when the last edit or paste hit the 4 KiB query bound.
    pub limited: Rc<ValueNotifier<bool>>,
    /// The last accepted value within `QUERY_BYTES`, restored if a typed edit exceeds it.
    last_value: Rc<ValueNotifier<TextEditingValue>>,
    /// The match on the screen, so it is found again when rows move under it (an older page
    /// joins, an answer streams on).
    shown: Rc<ValueNotifier<Option<Shown>>>,
    /// The query the last scan was for.
    scanned: Rc<ValueNotifier<String>>,
    /// A step to an older match waits for history.
    wants_older: Rc<ValueNotifier<bool>>,
    /// The first row on the screen when Find began, and how many of its rows are above the window.
    origin: Rc<ValueNotifier<Option<(usize, usize)>>>,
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
            limited: Rc::new(ValueNotifier::new(false)),
            last_value: Rc::new(ValueNotifier::new(TextEditingValue::default())),
            shown: Rc::new(ValueNotifier::new(None)),
            scanned: Rc::new(ValueNotifier::new(String::new())),
            wants_older: Rc::new(ValueNotifier::new(false)),
            origin: Rc::new(ValueNotifier::new(None)),
        }
    }
}

/// The longest prefix of `text` within `limit` bytes that ends on a grapheme boundary.
fn fitting(text: &str, limit: usize) -> usize {
    let buffer = TextBuffer::new(text);
    let mut end = 0;
    while end < text.len() {
        let next = buffer.character_end_after(end);
        if next <= end || next > limit {
            break;
        }
        end = next;
    }
    end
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
            // the row at the top and the rows of it above the window: a cell taller than one
            // row may be cut there
            let first = host.doc.list.visible_items().map(|seen| {
                (
                    seen.first,
                    usize::try_from(seen.first_rows_above).unwrap_or(0),
                )
            });
            self.origin.set_value(first);
        }
        self.phase.set_value(Phase::Editing);
        self.refresh(host);
    }

    /// Closes Find: no query, no match on the screen; `back` puts the list where it was.
    pub fn end(&self, doc: &Doc, back: bool) {
        self.finish(doc, back, true);
    }

    /// Closes Find, optionally leaving `doc.area` untouched for a caller (such as Select mode)
    /// that is about to place its own caret or selection in the same turn.
    pub fn finish(&self, doc: &Doc, back: bool, clear_area: bool) {
        self.phase.set_value(Phase::Closed);
        self.query.clear();
        self.limited.set_value(false);
        self.last_value.set_value(TextEditingValue::default());
        self.matches.set_value(Vec::new());
        self.current.set_value(None);
        self.progress.set_value(Progress::Idle);
        self.wants_older.set_value(false);
        self.scanned.set_value(String::new());
        let had = self.shown.with(Option::is_some);
        self.shown.set_value(None);
        if clear_area && had {
            doc.area.clear();
        }
        let origin = self.origin.value();
        self.origin.set_value(None);
        if let Some((row, above)) = origin.filter(|_| back) {
            doc.list.jump_to_index_rows(row, above);
        }
    }

    /// The match currently shown on the screen, if any.
    pub fn current_match(&self) -> Option<Match> {
        let i = self.current.value()?;
        self.matches.with(|found| found.get(i).cloned())
    }

    /// Pastes `text` into the query, normalizing CR/CRLF to `\n` and keeping only whole graphemes
    /// that fit within `QUERY_BYTES` without discarding the suffix after the caret.
    pub fn paste(&self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let remaining = QUERY_BYTES.saturating_sub(self.query.text().len());
        let end = fitting(&normalized, remaining);
        if end > 0 {
            self.query.insert(&normalized[..end]);
            self.last_value.set_value(self.query.value());
        }
        self.limited.set_value(end < normalized.len());
    }

    /// Enforces `QUERY_BYTES` on edits made through the text field.
    fn clamp_query(&self) {
        let current = self.query.value();
        if current.text().len() > QUERY_BYTES {
            let saved = self.last_value.value();
            self.query.set_value(saved);
            self.limited.set_value(true);
            return;
        }
        let changed = self.last_value.with(|last| last.text() != current.text());
        if changed {
            self.last_value.set_value(current);
            self.limited.set_value(false);
        }
    }

    /// The reader selected something else: the selection owns the highlight until a step. It is
    /// not the one Find asked for when the area's ends are not the points Find gave it.
    pub fn paused(&self, area: &SelectionAreaController) -> bool {
        let held = area.start().zip(area.end());
        self.shown
            .with(|shown| shown.as_ref().map(|s| s.asked))
            .is_some_and(|asked| area.has_selection() && held != asked)
    }

    /// Scans again (the query, the rows or the history changed): the match on the screen stays
    /// the one it was, a new query starts from the newest match, and a walk to older history
    /// goes on with the page that came.
    pub fn refresh(&self, host: &Host) {
        if self.phase.value() == Phase::Closed {
            return;
        }
        let (keep, same) = self.read(host);
        if same && keep.is_some() && self.paused(host.doc.area) {
            self.current.set_value(keep);
            return;
        }
        self.settle(host, keep);
    }

    /// The matches now, and which of them is the one on the screen.
    fn read(&self, host: &Host) -> (Option<usize>, bool) {
        self.clamp_query();
        let texts: Vec<String> = (0..host.doc.rows).map(|r| (host.doc.text)(r)).collect();
        let query = self.query.text();
        let same = self.scanned.with(|scanned| **scanned == *query);
        self.scanned.set_value(query.to_string());
        let found = scan(&texts, &query);
        let keep = self.shown.with(|shown| {
            let shown = shown.as_ref().filter(|_| same)?;
            let held = |m: &Match| m.range == shown.range && (host.key)(m.row) == shown.key;
            found.iter().position(held)
        });
        self.matches.set_value(found);
        (keep, same)
    }

    /// Shows match `i` of the ones found.
    fn land(&self, host: &Host, i: usize) {
        self.wants_older.set_value(false);
        self.progress.set_value(Progress::Found);
        self.current.set_value(Some(i));
        let at = self.matches.with(|found| found[i].clone());
        self.show(host, &at);
    }

    /// Moves to the match the search is after, or says why there is none.
    fn settle(&self, host: &Host, keep: Option<usize>) {
        let found = self.matches.with(Vec::len);
        let older = self.wants_older.value();
        let target = match keep {
            Some(i) if older => i.checked_sub(1),
            Some(i) => Some(i),
            None => found.checked_sub(1),
        };
        if let Some(i) = target {
            self.land(host, i);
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
        self.wants_older.set_value(false);
        let idle = self.query.text().is_empty();
        self.progress.set_value(if idle {
            Progress::Idle
        } else {
            Progress::Exhausted
        });
    }

    /// Selects the match in the area and brings its row on the screen.
    fn show(&self, host: &Host, at: &Match) {
        (host.reveal)(at.row);
        let doc = host.doc;
        let point = |byte| doc.list.selection_point(at.row, byte);
        let asked = point(at.range.start).zip(point(at.range.end));
        if let Some((from, to)) = asked {
            doc.area.select_between(from, to);
        }
        doc.list.ensure_index_visible(at.row);
        self.shown.set_value(Some(Shown {
            key: (host.key)(at.row),
            range: at.range.clone(),
            asked,
        }));
    }

    /// The next older (`ctrl+p`) or newer (`ctrl+n`) match from the one on the screen; past the
    /// oldest one the thread is asked for its older history, and on a failed ask this retries.
    pub fn step(&self, host: &Host, older: bool) {
        let (keep, _) = self.read(host);
        let found = self.matches.with(Vec::len);
        let target = match keep {
            Some(i) if older => i.checked_sub(1),
            Some(i) => Some(i + 1).filter(|n| *n < found),
            None => found.checked_sub(1),
        };
        if let Some(i) = target {
            self.land(host, i);
            return;
        }
        self.current.set_value(keep);
        let history = host.history;
        if older && history != HistoryState::Complete {
            self.wants_older.set_value(true);
            self.progress.set_value(Progress::Awaiting);
            if history != HistoryState::Loading {
                (host.older)();
            }
        } else if found > 0 || !self.query.text().is_empty() {
            self.progress.set_value(Progress::Exhausted);
        }
    }

    /// Runs a command of [`KEYS`].
    pub fn run(&self, host: &Host, command: Verb) -> Step {
        let phase = self.phase.value();
        match command {
            _ if phase == Phase::Closed => {}
            Verb::Cancel if self.paused(host.doc.area) => {
                // the match goes back over the reader's selection
                let (keep, _) = self.read(host);
                self.settle(host, keep);
            }
            Verb::Cancel => {
                let latest = phase == Phase::Reading;
                self.end(host.doc, !latest);
                return Step::Leave { latest };
            }
            Verb::Accept => {
                // accepting a match reads it; an empty or unmatched query stays open
                let (current, progress) = (self.current.value(), self.progress.value());
                let typed = !self.query.text().is_empty();
                let accept = typed && (current.is_some() || progress == Progress::Idle);
                if accept && phase == Phase::Editing {
                    self.phase.set_value(Phase::Reading);
                    if current.is_none() {
                        self.progress.set_value(Progress::Idle);
                    }
                }
            }
            Verb::Older => self.step(host, true),
            Verb::Newer => self.step(host, false),
        }
        Step::Stay
    }
}
