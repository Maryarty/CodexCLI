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

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use rtwk::Key;
use rtwk::editing::{TextBuffer, TextEditingController, TextEditingValue};
use rtwk::focus::{FocusNode, KeyPress};
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::{SelectionAreaController, SelectionPoint};

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::actions::{
    EDITOR_DELETE_BACKWARD, EDITOR_DELETE_BACKWARD_WORD, EDITOR_DELETE_FORWARD,
    EDITOR_DELETE_FORWARD_WORD, EDITOR_KILL_LINE_END, EDITOR_KILL_LINE_START,
    EDITOR_KILL_WHOLE_LINE, EDITOR_MOVE_LEFT, EDITOR_MOVE_LINE_END, EDITOR_MOVE_LINE_START,
    EDITOR_MOVE_RIGHT, EDITOR_MOVE_WORD_LEFT, EDITOR_MOVE_WORD_RIGHT, EDITOR_YANK,
};
use codex_tui_core::keymap::fixed::{FIND_NEWER, FIND_OLDER, SEARCH_ACCEPT, SEARCH_CANCEL};
use codex_tui_core::threads::{HistoryState, ItemKey};

use super::modes::Opened;
use super::select::Doc;
use crate::keymap::pressed_fixed;

/// What Find temporarily discloses so a match is visible in the transcript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disclosure {
    pub open: Vec<Opened>,
    pub member: Option<(ItemKey, ItemKey)>,
}

impl Disclosure {
    pub fn into_sets(&self) -> (HashSet<Opened>, HashMap<ItemKey, ItemKey>) {
        let open = self.open.iter().cloned().collect();
        let mut member = HashMap::new();
        if let Some((head, item)) = &self.member {
            member.insert(head.clone(), item.clone());
        }
        (open, member)
    }
}

/// A match: the row (oldest first), the byte range in its revealed text, and any temporary
/// disclosure required to show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub row: usize,
    pub range: Range<usize>,
    pub disclosure: Disclosure,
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

/// Display-row span `(first_row, last_row)` (0-based within `row`, including leading chrome)
/// of `range` in `row`'s current text at the transcript's layout width.
pub type RowSpanFn<'a> = &'a dyn Fn(usize, &Range<usize>) -> (usize, usize);

/// The rows Find searches, as they are now, and what it may ask of the page.
pub struct Host<'a, 'd> {
    pub doc: &'a Doc<'d>,
    pub history: HistoryState,
    /// What identifies a row across rebuilds (the plan's `Row::key`).
    pub key: &'a dyn Fn(usize) -> Key,
    /// Where `key` sits in the current plan.
    pub position: &'a dyn Fn(&Key) -> Option<usize>,
    /// Whether the transcript is currently following the live tail.
    pub at_tail: bool,
    /// Jumps back to the live tail (when Find opened at the tail).
    pub jump_to_latest: &'a dyn Fn(),
    /// Whether row `row` currently has no top separator (i.e. `Row::Cell { first: true, .. }`).
    pub is_first: &'a dyn Fn(usize) -> bool,
    /// Full searchable scan across the plan (including hidden cell/fold details).
    pub scan: &'a dyn Fn(&str) -> Vec<Match>,
    /// Asks the thread for its next older page.
    pub older: &'a dyn Fn(),
    /// Applies Find's temporary disclosure for the active match (or empty to collapse).
    pub disclose: &'a dyn Fn(&Disclosure),
    /// Retains any mutable/live item snapshot at `row` so streaming/commits do not displace it.
    pub retain: &'a dyn Fn(usize, &Disclosure),
    /// Releases any retained live item snapshot so a step or fresh query scans current content.
    pub release_retained: &'a dyn Fn(),
    /// Display-row span `(first_row, last_row)` (0-based within `row`, including leading chrome)
    /// of `range` in `row`'s current text at the transcript's layout width.
    pub row_span: RowSpanFn<'a>,
    /// Total display-row height of `row` (including leading and trailing chrome).
    pub row_height: &'a dyn Fn(usize) -> usize,
}

/// The longest query in bytes: an edit or paste past this bound is rejected/truncated and says so.
pub const QUERY_BYTES: usize = 4096;

/// Where the reader was when Find opened, keyed stably across older-page prepends.
#[derive(Clone, Debug, PartialEq)]
struct Origin {
    key: Key,
    fallback_row: usize,
    above: usize,
    was_first: bool,
    at_tail: bool,
}

/// The match on the screen: its row and range, and what the area was asked to select for it.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    key: Key,
    range: Range<usize>,
    /// Occurrence index of this match within its row (fallback when resize shifts byte offsets).
    occurrence: usize,
    disclosure: Disclosure,
    asked: Option<(SelectionPoint, SelectionPoint)>,
    /// The previous Find selection still in `area` on the frame `select_between` is queued, so
    /// `paused()` does not misclassify an in-flight Find update as a manual selection.
    prev_asked: Option<(SelectionPoint, SelectionPoint)>,
    needs_reapply: bool,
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
    /// True when the user created a manual mouse/keyboard selection over Find.
    pub manual_selection: Rc<ValueNotifier<bool>>,
    /// True when Find should render a visible `FindFooter` in `ReaderBody` (opened via F3/global
    /// find or from Select mode; bare pager `/` uses `UnseenFindQuery`).
    pub show_footer: Rc<ValueNotifier<bool>>,
    /// Disclosures opened temporarily by Find for the current match only.
    pub disclosed: Rc<ValueNotifier<HashSet<Opened>>>,
    /// For a folded tool run (`FoldKind::Calls`), the single member temporarily revealed by Find.
    pub disclosed_member: Rc<ValueNotifier<HashMap<ItemKey, ItemKey>>>,
    /// Kill ring for editor chords/actions inside Find's query field.
    kill_ring: Rc<ValueNotifier<String>>,
    /// The last accepted value within `QUERY_BYTES`, restored if a typed edit exceeds it.
    last_value: Rc<ValueNotifier<TextEditingValue>>,
    /// The match on the screen, so it is found again when rows move under it (an older page
    /// joins, an answer streams on).
    shown: Rc<ValueNotifier<Option<Shown>>>,
    /// The query the last scan was for.
    scanned: Rc<ValueNotifier<String>>,
    /// A step to an older match waits for history.
    wants_older: Rc<ValueNotifier<bool>>,
    /// Where the reader was when Find began.
    origin: Rc<ValueNotifier<Option<Origin>>>,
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
            manual_selection: Rc::new(ValueNotifier::new(false)),
            show_footer: Rc::new(ValueNotifier::new(false)),
            disclosed: Rc::new(ValueNotifier::new(HashSet::new())),
            disclosed_member: Rc::new(ValueNotifier::new(HashMap::new())),
            kill_ring: Rc::new(ValueNotifier::new(String::new())),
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

/// The byte ranges of `query` in `text`, case-folded, in order, not overlapping.
pub fn scan_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let q: Vec<char> = query.chars().map(fold).collect();
    let mut found = Vec::new();
    if q.is_empty() {
        return found;
    }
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
        found.push(hay[at].0..end);
        at = after;
    }
    found
}

/// The matches of `query` in `texts`, case-folded, in order, not overlapping.
pub fn scan(texts: &[String], query: &str) -> Vec<Match> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    for (row, text) in texts.iter().enumerate() {
        for range in scan_ranges(text, query) {
            found.push(Match {
                row,
                range,
                disclosure: Disclosure::default(),
            });
        }
    }
    found
}

impl FindController {
    /// Opens Find (or goes back to typing): the query stays, the search runs again.
    pub fn begin(&self, host: &Host) {
        let was_closed = self.phase.value() == Phase::Closed;
        if was_closed {
            // the row at the top and the rows of it above the window: a cell taller than one
            // row may be cut there
            let first = host.doc.list.visible_items().and_then(|seen| {
                (seen.first < host.doc.rows).then(|| Origin {
                    key: (host.key)(seen.first),
                    fallback_row: seen.first,
                    above: usize::try_from(seen.first_rows_above).unwrap_or(0),
                    was_first: (host.is_first)(seen.first),
                    at_tail: host.at_tail,
                })
            });
            self.origin.set_value(first);
        }
        self.manual_selection.set_value(false);
        self.phase.set_value(Phase::Editing);
        self.refresh(host);
    }

    /// Closes Find: no query, no match on the screen; `back` puts the list where it was.
    pub fn end(&self, host: &Host, back: bool) {
        self.finish(host, back, true);
    }

    /// Closes Find, optionally leaving `doc.area` untouched for a caller (such as Select mode)
    /// that is about to place its own caret or selection in the same turn.
    pub fn finish(&self, host: &Host, back: bool, clear_area: bool) {
        self.phase.set_value(Phase::Closed);
        self.show_footer.set_value(false);
        self.manual_selection.set_value(false);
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
        (host.disclose)(&Disclosure::default());
        (host.release_retained)();
        if clear_area && (had || host.doc.area.has_selection()) {
            host.doc.area.clear();
        }
        let origin = self.origin.value();
        self.origin.set_value(None);
        if back && let Some(origin) = origin {
            restore(host, &origin);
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

    /// The reader selected something else: the selection owns the highlight until a step or edit.
    /// Manual mouse drags/clicks always pause Find even when the selected range matches Find's own
    /// byte range or when the query is empty; programmatic selections (like `select_all`) pause
    /// Find when the area's ends differ from the points Find asked for.
    pub fn paused(&self, area: &SelectionAreaController) -> bool {
        if !area.has_selection() {
            return false;
        }
        if self.manual_selection.value() {
            return true;
        }
        let held = area.start().zip(area.end());
        self.shown.with(|shown| {
            shown.as_ref().is_some_and(|s| {
                !s.needs_reapply
                    && s.asked.is_some()
                    && held != s.asked
                    && (s.prev_asked.is_none() || held != s.prev_asked)
            })
        })
    }

    /// Scans again (the query, the rows or the history changed): the match on the screen stays
    /// the one it was, a new query starts from the newest match, and a walk to older history
    /// goes on with the page that came.
    pub fn refresh(&self, host: &Host) {
        if self.phase.value() == Phase::Closed {
            return;
        }
        let query_changed = self.query_changed();
        if query_changed {
            self.manual_selection.set_value(false);
            (host.release_retained)();
        }
        let had_shown = self.shown.with(Option::is_some);
        let (keep, same) = self.read(host);
        if same && keep.is_some() && self.paused(host.doc.area) {
            self.current.set_value(keep);
            return;
        }
        if same && let Some(i) = keep && !self.wants_older.value() {
            self.progress.set_value(Progress::Found);
            self.current.set_value(Some(i));
            let at = self.matches.with(|found| found[i].clone());
            self.show(host, &at, false);
            return;
        }
        self.settle(host, keep, same, had_shown);
    }

    /// Whether the active match highlight still needs to be applied after the next layout pass.
    pub fn needs_reapply(&self) -> bool {
        self.phase.value() != Phase::Closed
            && self
                .shown
                .with(|s| s.as_ref().is_some_and(|s| s.needs_reapply))
    }

    /// Re-applies the active match highlight after list layout, disclosure rebuild, or resize.
    pub fn reapply(&self, host: &Host, resized: bool, force: bool) {
        if self.phase.value() == Phase::Closed || self.paused(host.doc.area) {
            return;
        }
        if resized {
            let had_shown = self.shown.with(Option::is_some);
            if !had_shown {
                return;
            }
            let (keep, _) = self.read(host);
            if let Some(i) = keep {
                self.current.set_value(Some(i));
                let at = self.matches.with(|found| found[i].clone());
                self.show(host, &at, true);
            }
            return;
        }
        let Some(shown) = self.shown.value().filter(|s| force || s.needs_reapply) else {
            return;
        };
        let Some(row) = (host.position)(&shown.key) else {
            return;
        };
        let visible = host
            .doc
            .list
            .visible_items()
            .is_some_and(|seen| (seen.first..=seen.last).contains(&row));
        let point = |byte| host.doc.list.selection_point(row, byte);
        let asked = point(shown.range.start).zip(point(shown.range.end));
        if let Some((from, to)) = asked {
            host.doc.area.select_between(from, to);
            self.shown.set_value(Some(Shown {
                asked: Some((from, to)),
                needs_reapply: !visible,
                ..shown
            }));
        }
    }

    fn query_changed(&self) -> bool {
        self.clamp_query();
        let query = self.query.text();
        self.scanned.with(|scanned| **scanned != *query)
    }

    /// The matches now, and which of them is the one on the screen.
    fn read(&self, host: &Host) -> (Option<usize>, bool) {
        self.clamp_query();
        let query = self.query.text();
        let same = self.scanned.with(|scanned| **scanned == *query);
        self.scanned.set_value(query.to_string());
        let found = (host.scan)(&query);
        let keep = self.shown.with(|shown| {
            let shown = shown.as_ref().filter(|_| same)?;
            let exact = |m: &Match| {
                m.range == shown.range
                    && m.disclosure.member == shown.disclosure.member
                    && (host.key)(m.row) == shown.key
            };
            found.iter().position(exact).or_else(|| {
                found
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| {
                        (host.key)(m.row) == shown.key
                            && m.disclosure.member == shown.disclosure.member
                    })
                    .nth(shown.occurrence)
                    .map(|(idx, _)| idx)
            })
        });
        self.matches.set_value(found);
        (keep, same)
    }

    /// Shows match `i` of the ones found.
    fn land(&self, host: &Host, i: usize, scroll: bool) {
        self.wants_older.set_value(false);
        self.progress.set_value(Progress::Found);
        self.current.set_value(Some(i));
        let at = self.matches.with(|found| found[i].clone());
        self.show(host, &at, scroll);
    }

    /// Moves to the match the search is after, or says why there is none.
    fn settle(&self, host: &Host, keep: Option<usize>, same: bool, had_shown: bool) {
        let found = self.matches.with(Vec::len);
        let older = self.wants_older.value();
        let target = match keep {
            Some(i) if older => i.checked_sub(1),
            Some(i) => Some(i),
            None if same && had_shown && !older => None,
            None => found.checked_sub(1),
        };
        if let Some(i) = target {
            self.land(host, i, true);
            return;
        }
        self.current.set_value(keep);
        if keep.is_none() {
            let had = self.shown.with(Option::is_some);
            let was_paused = self.paused(host.doc.area);
            self.shown.set_value(None);
            (host.disclose)(&Disclosure::default());
            if had && !was_paused {
                host.doc.area.clear();
            }
            if !same && let Some(origin) = self.origin.value() {
                restore(host, &origin);
            }
        }
        let walk = matches!(host.history, HistoryState::Partial | HistoryState::Failed);
        let wait = walk || host.history == HistoryState::Loading;
        if wait && (keep.is_none() || older) && !self.query.text().is_empty() && !(same && had_shown && !older) {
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
    fn show(&self, host: &Host, at: &Match, scroll: bool) {
        let prev_disclosure = self
            .shown
            .with(|s| s.as_ref().map(|s| s.disclosure.clone()))
            .unwrap_or_default();
        let disclosure_changed = prev_disclosure != at.disclosure;
        (host.disclose)(&at.disclosure);
        (host.retain)(at.row, &at.disclosure);
        let doc = host.doc;
        if scroll {
            reveal_match(host, at);
        }
        let prev_asked = (!self.paused(doc.area))
            .then(|| doc.area.start().zip(doc.area.end()))
            .flatten();
        let point = |byte| doc.list.selection_point(at.row, byte);
        let asked = if disclosure_changed {
            None
        } else {
            point(at.range.start).zip(point(at.range.end))
        };
        if let Some((from, to)) = asked {
            doc.area.select_between(from, to);
        } else if !self.paused(doc.area) {
            doc.area.clear();
        }
        let row_key = (host.key)(at.row);
        let occurrence = self.matches.with(|found| {
            found
                .iter()
                .filter(|m| {
                    m.row == at.row && m.disclosure.member == at.disclosure.member
                })
                .position(|m| m.range == at.range)
                .unwrap_or(0)
        });
        let visible = doc
            .list
            .visible_items()
            .is_some_and(|seen| (seen.first..=seen.last).contains(&at.row));
        self.shown.set_value(Some(Shown {
            key: row_key,
            range: at.range.clone(),
            occurrence,
            disclosure: at.disclosure.clone(),
            asked,
            prev_asked,
            needs_reapply: asked.is_none() || !visible || disclosure_changed,
        }));
    }

    /// The next older (`ctrl+p`) or newer (`ctrl+n`) match from the one on the screen; past the
    /// oldest one the thread is asked for its older history, and on a failed ask this retries.
    pub fn step(&self, host: &Host, older: bool) {
        self.manual_selection.set_value(false);
        (host.release_retained)();
        let (keep, _) = self.read(host);
        let found = self.matches.with(Vec::len);
        let target = match keep {
            Some(i) if older => i.checked_sub(1),
            Some(i) => Some(i + 1).filter(|n| *n < found),
            None => found.checked_sub(1),
        };
        if let Some(i) = target {
            self.land(host, i, true);
            return;
        }
        self.current.set_value(keep);
        if let Some(i) = keep {
            let at = self.matches.with(|found| found[i].clone());
            self.show(host, &at, false);
        }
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
                self.manual_selection.set_value(false);
                let (keep, _) = self.read(host);
                if let Some(i) = keep {
                    self.land(host, i, false);
                } else {
                    host.doc.area.clear();
                }
            }
            Verb::Cancel => {
                let latest = phase == Phase::Reading;
                self.end(host, !latest);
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

    /// Runs an editor action or chord (`EDITOR_*`) on Find's query field with its own kill ring,
    /// leaving the composer's draft and kill ring untouched.
    pub fn apply_editor_action(&self, action: ActionId) {
        let q = &self.query;
        let buf = q.buffer();
        let cursor = q.selection().extent_offset.min(buf.len());
        match action {
            EDITOR_MOVE_LEFT => q.move_caret(buf.character_start_before(cursor), false),
            EDITOR_MOVE_RIGHT => q.move_caret(buf.character_end_after(cursor), false),
            EDITOR_MOVE_WORD_LEFT => q.move_caret(buf.word_start_before(cursor, false), false),
            EDITOR_MOVE_WORD_RIGHT => q.move_caret(buf.word_end_after(cursor, false), false),
            EDITOR_MOVE_LINE_START => q.move_caret(0, false),
            EDITOR_MOVE_LINE_END => q.move_caret(buf.len(), false),
            EDITOR_DELETE_BACKWARD => q.delete_to(buf.character_start_before(cursor)),
            EDITOR_DELETE_FORWARD => q.delete_to(buf.character_end_after(cursor)),
            EDITOR_DELETE_BACKWARD_WORD => {
                let target = buf.word_start_before(cursor, false);
                if target < cursor {
                    let text = q.text().to_string();
                    self.kill_ring.set_value(text[target..cursor].to_owned());
                    q.delete_to(target);
                }
            }
            EDITOR_DELETE_FORWARD_WORD => {
                let target = buf.word_end_after(cursor, false);
                if target > cursor {
                    let text = q.text().to_string();
                    self.kill_ring.set_value(text[cursor..target].to_owned());
                    q.delete_to(target);
                }
            }
            EDITOR_KILL_LINE_START => {
                if cursor > 0 {
                    let text = q.text().to_string();
                    self.kill_ring.set_value(text[..cursor].to_owned());
                    q.delete_to(0);
                }
            }
            EDITOR_KILL_WHOLE_LINE => {
                let text = q.text().to_string();
                if !text.is_empty() {
                    self.kill_ring.set_value(text);
                    q.clear();
                }
            }
            EDITOR_KILL_LINE_END => {
                if cursor < buf.len() {
                    let text = q.text().to_string();
                    self.kill_ring.set_value(text[cursor..].to_owned());
                    q.delete_to(buf.len());
                }
            }
            EDITOR_YANK => {
                let yanked = self.kill_ring.value();
                if !yanked.is_empty() {
                    q.insert(&yanked);
                }
            }
            _ => {}
        }
    }
}

fn reveal_match(host: &Host, at: &Match) {
    let (start_row, end_row) = (host.row_span)(at.row, &at.range);
    let match_rows = end_row.saturating_sub(start_row) + 1;
    let height = host.doc.page.max(1);
    let context_rows = (height / 3).min(height.saturating_sub(match_rows));
    if start_row >= context_rows {
        host.doc
            .list
            .jump_to_index_rows(at.row, start_row - context_rows);
        return;
    }
    let mut rem = context_rows - start_row;
    let mut idx = at.row;
    while idx > 0 {
        idx -= 1;
        let h = (host.row_height)(idx).max(1);
        if h >= rem {
            host.doc.list.jump_to_index_rows(idx, h - rem);
            return;
        }
        rem -= h;
    }
    host.doc.list.jump_to_index_rows(0, 0);
}

fn restore(host: &Host, origin: &Origin) {
    if origin.at_tail {
        (host.jump_to_latest)();
    } else if let Some(row) = (host.position)(&origin.key) {
        let gained_separator = origin.was_first && origin.above == 0 && !(host.is_first)(row);
        let above = origin.above + usize::from(gained_separator);
        host.doc.list.jump_to_index_rows(row, above);
    } else if origin.fallback_row < host.doc.rows {
        host.doc
            .list
            .jump_to_index_rows(origin.fallback_row, origin.above);
    }
}
