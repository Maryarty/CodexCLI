//! Select mode (oracle `transcript_view/select_mode.rs`, `select_mode/motion.rs`): a caret that
//! the keyboard moves over the text of the transcript, a mark that starts a range at it, and the
//! keys that copy the range or let it go. `leader [` (the keymap's `select_transcript`) begins it.
//!
//! The model is a controller (Flutter's `ValueNotifier<SelectState>`), one per thread, held by
//! the thread's `ThreadUi` (`ThreadUi::held`; `of` finds it from the finder that travels with
//! the thread's controllers): the key action begins it, the page's key handler moves it (`key`),
//! the pane gives it the rows (`RowTexts`, the transcript as the list's selection reads it) and
//! shows it by asking the selection area for the caret's grapheme, or the marked range (`show`),
//! and the footer says what the keys do (`hints`). Nothing here is drawn: the area paints the
//! range REVERSED as the oracle does, and the caret's cell reversed, bold and underlined as a
//! decoration (`decorate`; the oracle's `render_select_cursor`).
//!
//! The caret and the mark are bytes of ONE text, the list's (`RowTexts::flat`: the rows joined by
//! a line break, the text the area selects in), moved with the editing buffer's own grapheme and
//! word steps; what is the oracle's is the rules: a caret stops on the lines that are not gutters,
//! left, right and the word steps skip blank lines, up and down keep a display column. A page is
//! the rows in view of the list, less one, and half a page half of them, rounded up; the pager's
//! keys (rebound or not) move the caret where the mode's own do not name them.
//!
//! A Find accepted in the mode closes and leaves its query here (the oracle keeps it open and
//! reading, and shows the mode's footer all the same): `n` looks for the match before the caret,
//! `N` for the one after the grapheme it is on, and the caret goes to it (`find::repeat`).

#[path = "select/keyboard.rs"]
mod keyboard;

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use rtwk::focus::{KeyCombo, KeyPress};
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::{SelectionDecoration, SelectionPoint, SelectionTarget};
use rtwk::render::{Pen, RenderId};
use rtwk::style::{Attrs, Style};

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    GLOBAL_SELECT_TRANSCRIPT, PAGER_HALF_PAGE_DOWN, PAGER_HALF_PAGE_UP, PAGER_JUMP_BOTTOM,
    PAGER_JUMP_TOP, PAGER_PAGE_DOWN, PAGER_PAGE_UP, PAGER_SCROLL_DOWN, PAGER_SCROLL_UP,
};

use Motion::{Beginning, End, Left, LineEnd, LineStart, Right, Rows};
use Motion::{WordBackward, WordEnd, WordForward};

use super::TranscriptMode;
use super::find::{self, Direction, Finder, Flat, RowTexts};
use crate::keymap::{chords_of, pressed};
use crate::widgets::thread_ui::{Follow, TextSelection};

/// A place in the transcript: a row of the list (oldest first) and a byte of its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub row: usize,
    pub offset: usize,
}

/// What a mark selects by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    /// `v` and Space: from the mark through the grapheme the caret is on.
    Character,
    /// `V`: whole lines.
    Line,
}

#[derive(Clone, Copy, Debug)]
struct Mark {
    anchor: usize,
    unit: Unit,
}

/// What the page does about a key of select mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The model moved: nothing else to do.
    Moved,
    /// `y` and the copy chords: copy what is marked.
    Copy,
    /// Enter with a mark: copy it and go to the last row once it is delivered.
    CopyAndFollow,
    /// Enter without a mark, `q`, Esc without a mark: the mode ends.
    Exit,
    /// `/`: Find opens over the transcript.
    Find,
}

/// What a key means in select mode, before the caret's text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Copy,
    Enter,
    Esc,
    Quit,
    Find,
    Mark(Unit),
    Swap,
    Repeat(bool),
    Extend(Motion),
    Go(Motion),
    /// A page of the list's height, less one row, towards the sign's end.
    Page(isize),
    /// Half the list's height, rounded up.
    Half(isize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Left,
    Right,
    Rows(isize),
    WordForward,
    WordBackward,
    WordEnd,
    LineStart,
    LineEnd,
    Beginning,
    End,
}

/// The mode's keys (the table of `handle_select_mode_key`).
const KEYS: &[(&[&str], Do)] = &[
    (
        &["ctrl+c", "super+c", "ctrl+shift+c", "ctrl+insert", "y"],
        Do::Copy,
    ),
    (&["enter"], Do::Enter),
    (&["esc"], Do::Esc),
    (&["q"], Do::Quit),
    (&["/"], Do::Find),
    (&["v", "space"], Do::Mark(Unit::Character)),
    (&["shift+v", "V"], Do::Mark(Unit::Line)),
    (&["o"], Do::Swap),
    (&["n"], Do::Repeat(false)),
    (&["shift+n", "N"], Do::Repeat(true)),
    (&["shift+left"], Do::Extend(Left)),
    (&["shift+right"], Do::Extend(Right)),
    (&["shift+up"], Do::Extend(Rows(-1))),
    (&["shift+down"], Do::Extend(Rows(1))),
    (&["left", "h"], Do::Go(Left)),
    (&["right", "l"], Do::Go(Right)),
    (&["up", "k"], Do::Go(Rows(-1))),
    (&["down", "j"], Do::Go(Rows(1))),
    (&["w"], Do::Go(WordForward)),
    (&["b"], Do::Go(WordBackward)),
    (&["e"], Do::Go(WordEnd)),
    (&["home", "0"], Do::Go(LineStart)),
    (&["end", "$", "shift+$"], Do::Go(LineEnd)),
    (&["pageup", "ctrl+b"], Do::Page(-1)),
    (&["pagedown", "ctrl+f"], Do::Page(1)),
    (&["ctrl+u"], Do::Half(-1)),
    (&["ctrl+d"], Do::Half(1)),
    (&["g", "ctrl+home"], Do::Go(Beginning)),
    (&["shift+g", "G", "ctrl+end"], Do::Go(End)),
];

/// What `key` does in select mode, if it does anything.
fn what(key: &KeyPress) -> Option<Do> {
    let accepts = |spec: &&str| KeyCombo::parse(spec).is_ok_and(|combo| combo.accepts_press(key));
    KEYS.iter()
        .find_map(|(specs, what)| specs.iter().any(accepts).then_some(*what))
}

/// The state of select mode (drawn state: ADR-013).
#[derive(Default)]
struct Data {
    active: bool,
    keyboard: Option<keyboard::Range>,
    /// The caret has not been placed: the pane does it with the first rows it reads.
    placed: bool,
    /// The first frame of select mode can take over the native area's range.
    adopt: bool,
    cursor: usize,
    mark: Option<Mark>,
    /// The display column up and down keep.
    column: Option<usize>,
    follow: Option<Follow>,
    rows: Option<Rc<RowTexts>>,
    /// What the area was last asked to select, and the revision of the rows it was asked on.
    shown: Option<(Range<usize>, u64)>,
    /// The caret's cell the area was last asked to decorate, and the revision it was asked on.
    decorated: Option<(Range<usize>, u64)>,
    /// The list's render object, once a selection of it has told it.
    list: Option<RenderId>,
    /// The caret moved: the pane scrolls it into view.
    reveal: bool,
    watched: bool,
    /// The pane refused the mode (nothing selectable); the host that held it reads this once.
    refused: bool,
    /// The query of the Find that was accepted in this mode, lowercased: what `n` and `N` look for
    /// (the oracle keeps that Find open and reading; here it closes and leaves its query).
    query: String,
    /// `g` asked for the first row while older pages are still to come
    /// (`TranscriptHistoryState::LoadingBeginning`): the caret goes to the first row once the last
    /// page is in; any other key of the mode ends the wait.
    beginning: bool,
}

struct Inner {
    data: RefCell<Data>,
    ticks: Rc<ValueNotifier<u32>>,
    /// The area's listener is ours: it is not asked again.
    attached: Cell<bool>,
}

/// The select mode of one thread's transcript: a handle that is equal to its clones.
#[derive(Clone)]
pub struct Select(Rc<Inner>);

impl PartialEq for Select {
    fn eq(&self, other: &Select) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for Select {
    fn default() -> Select {
        Select(Rc::new(Inner {
            data: RefCell::default(),
            ticks: Rc::new(ValueNotifier::new(0)),
            attached: Cell::new(false),
        }))
    }
}

/// The select mode of the thread whose finder this is (made on first ask, held with the thread's
/// controllers: `ThreadUi::held`).
pub fn of(finder: &Finder) -> Select {
    finder.held(Select::default)
}

/// What a key does of the chord that begins select mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    /// The leader: the next key may complete the chord.
    Waiting,
    /// The chord is complete: `select_transcript` (`begin_select_mode`).
    Begin,
}

/// `select_transcript` is a chord (the leader, then `[` by default): `leader` is the flag the
/// host keeps between the two keys. `None` where the key is no part of it.
pub fn chord(keymap: &Keymap, leader: &Cell<bool>, key: &KeyPress) -> Option<Chord> {
    let chords = chords_of(keymap, GLOBAL_SELECT_TRANSCRIPT);
    if leader.replace(false) {
        chords
            .iter()
            .any(|(_, done)| done.accepts_press(key))
            .then_some(Chord::Begin)
    } else if chords.iter().any(|(prefix, _)| prefix.accepts_press(key)) {
        leader.set(true);
        Some(Chord::Waiting)
    } else {
        None
    }
}

/// What the pager's keys (`keymap.pager`: rebound or not) do in select mode: they move the caret
/// where the mode's own keys do not name them (`pager_motion`).
fn pager(keymap: &Keymap, key: &KeyPress) -> Option<Do> {
    [
        (PAGER_JUMP_TOP, Do::Go(Motion::Beginning)),
        (PAGER_JUMP_BOTTOM, Do::Go(Motion::End)),
        (PAGER_SCROLL_UP, Do::Go(Motion::Rows(-1))),
        (PAGER_SCROLL_DOWN, Do::Go(Motion::Rows(1))),
        (PAGER_PAGE_UP, Do::Page(-1)),
        (PAGER_PAGE_DOWN, Do::Page(1)),
        (PAGER_HALF_PAGE_UP, Do::Half(-1)),
        (PAGER_HALF_PAGE_DOWN, Do::Half(1)),
    ]
    .into_iter()
    .find_map(|(id, what)| pressed(keymap, id, key).then_some(what))
}

impl Select {
    /// Notifies when the mode begins, ends or moves.
    pub fn listenable(&self) -> Rc<ValueNotifier<u32>> {
        self.0.ticks.clone()
    }

    fn notify(&self) {
        self.0.ticks.set_value(self.0.ticks.value().wrapping_add(1));
    }

    /// Edits the state, then tells the listeners: the one way a method here changes it.
    fn set(&self, change: impl FnOnce(&mut Data)) {
        change(&mut self.0.data.borrow_mut());
        self.notify();
    }

    /// Select mode is on.
    pub fn active(&self) -> bool {
        self.0.data.borrow().active
    }

    /// Whether a range is marked.
    pub fn marked(&self) -> bool {
        self.0.data.borrow().mark.is_some()
    }

    /// `select_transcript`: the mode begins where the reader is; the caret is placed with the
    /// first rows the pane reads.
    pub fn begin(&self, follow: &Follow) {
        if self.active() {
            return;
        }
        self.set(|data| {
            *data = Data {
                active: true,
                adopt: true,
                follow: Some(follow.clone()),
                watched: data.watched,
                ..Data::default()
            }
        });
    }

    /// The mode ends: nothing is marked and the area lets go.
    pub fn end(&self, selection: &TextSelection) {
        if self.active() {
            self.leave();
            selection.controller().clear();
        }
    }

    /// The mode ends, what is selected left as it is: a copy that follows clears it when it is
    /// delivered.
    pub fn leave(&self) {
        self.set(|data| {
            data.active = false;
            data.mark = None;
            data.shown = None;
            data.rows = None;
            data.query.clear();
        });
    }

    /// Whether a Find was accepted in this mode: its query is what `n` and `N` look for, and what
    /// Enter on an empty query goes back to.
    pub fn remembers(&self) -> bool {
        let data = self.0.data.borrow();
        data.active && !data.query.is_empty()
    }

    /// What the footer says: the keys of the mode, by whether a range is marked.
    pub fn hints(&self) -> Option<bool> {
        let data = self.0.data.borrow();
        data.active.then_some(data.mark.is_some())
    }

    /// The caret goes to the match of an accepted Find (`accept_search_into_select_mode`; a range
    /// that was marked stays, its active end moves), and `query` is what `n` and `N` look for.
    pub fn land(&self, hit: Pos, query: &str) {
        if !self.active() {
            return;
        }
        self.set(|data| {
            let at = data
                .rows
                .as_ref()
                .map(|rows| place(rows.flat(), rows.flat_offset(hit.row, hit.offset)));
            data.query = find::fold(query);
            data.cursor = at.unwrap_or(data.cursor);
            data.column = None;
            data.reveal = true;
            data.shown = None;
        });
    }

    /// A key of the mode: what the page does of it, or `None` where the key is not the mode's.
    pub fn key(&self, keymap: &Keymap, key: &KeyPress) -> Option<Step> {
        if !self.active() {
            return None;
        }
        let what = what(key).or_else(|| pager(keymap, key))?;
        let rows = self.0.data.borrow().rows.clone()?;
        let marked = self.marked();
        self.0.data.borrow_mut().beginning = false;
        let step = match what {
            Do::Copy if marked => Step::Copy,
            Do::Enter if marked => Step::CopyAndFollow,
            Do::Esc if marked => {
                self.clear_mark();
                Step::Moved
            }
            Do::Enter | Do::Esc | Do::Quit => Step::Exit,
            Do::Find => Step::Find,
            Do::Mark(unit) => {
                self.mark(unit);
                Step::Moved
            }
            Do::Swap => {
                self.swap();
                Step::Moved
            }
            Do::Repeat(newer) => {
                self.again(&rows, newer);
                Step::Moved
            }
            Do::Extend(motion) => {
                if !marked {
                    self.mark(Unit::Character);
                }
                self.go(&rows, motion);
                Step::Moved
            }
            Do::Go(motion) => {
                self.go(&rows, motion);
                self.0.data.borrow_mut().beginning = motion == Motion::Beginning;
                Step::Moved
            }
            Do::Page(pages) => {
                self.go(&rows, Motion::Rows(pages * (self.height() - 1).max(1)));
                Step::Moved
            }
            Do::Half(pages) => {
                self.go(
                    &rows,
                    Motion::Rows(pages * ((self.height() + 1) / 2).max(1)),
                );
                Step::Moved
            }
            Do::Copy => Step::Moved,
        };
        self.notify();
        Some(step)
    }

    /// A key of the mode, while Find is not asking (`handle_select_mode_key`): the model takes it
    /// and the mode does what the step says (a copy lets the mark go, Enter's copy leaves the mode
    /// with what it selected, Exit ends it, `/` opens Find from where the reader is); `host` is
    /// told the step first, for what is the host's (the copy itself, the way out). Whether the key
    /// was the mode's; a key that is not goes on.
    pub fn take(
        &self,
        keymap: &Keymap,
        key: &KeyPress,
        selection: &TextSelection,
        finder: &Finder,
        host: &dyn Fn(Step),
    ) -> bool {
        if !self.active() || finder.active() {
            return false;
        }
        let Some(step) = self.key(keymap, key) else {
            return false;
        };
        host(step);
        match step {
            Step::Moved => {}
            Step::Copy => self.copied(),
            Step::CopyAndFollow => self.leave(),
            Step::Exit => self.end(selection),
            Step::Find => {
                if let Some(follow) = self.reader() {
                    finder.begin(&follow, selection);
                }
            }
        }
        true
    }

    /// A copy was asked for: what was marked is let go, the caret stays on its grapheme.
    pub fn copied(&self) {
        self.set(|data| {
            data.mark = None;
            data.column = None;
            data.shown = None;
        });
    }

    fn clear_mark(&self) {
        let mut data = self.0.data.borrow_mut();
        data.mark = None;
        data.column = None;
        data.shown = None;
    }

    fn mark(&self, unit: Unit) {
        let mut data = self.0.data.borrow_mut();
        data.column = None;
        data.shown = None;
        data.mark = match data.mark {
            Some(held) if held.unit == unit => None,
            Some(held) => Some(Mark { unit, ..held }),
            None => Some(Mark {
                anchor: data.cursor,
                unit,
            }),
        };
    }

    fn swap(&self) {
        let mut data = self.0.data.borrow_mut();
        if let Some(mark) = data.mark {
            let cursor = std::mem::replace(&mut data.cursor, mark.anchor);
            data.mark = Some(Mark {
                anchor: cursor,
                ..mark
            });
            data.column = None;
            data.shown = None;
            data.reveal = true;
        }
    }

    /// The rows in view: the list's own height, where it has been laid out (a page and half a
    /// page are `area.height` in the oracle's select mode).
    fn height(&self) -> isize {
        let follow = self.0.data.borrow().follow.clone();
        let height = follow.map_or(0, |follow| {
            follow
                .scroll()
                .as_scroll_controller()
                .try_position()
                .map_or(0, |position| position.viewport_dimension())
        });
        isize::try_from(height).unwrap_or(0)
    }

    fn go(&self, rows: &RowTexts, motion: Motion) {
        let (cursor, column) = {
            let data = self.0.data.borrow();
            (data.cursor, data.column)
        };
        let (to, column) = moved(rows.flat(), cursor, column, motion, false);
        self.move_to(to, column);
    }

    /// The caret goes to `to` and the pane scrolls it into view.
    fn move_to(&self, to: usize, column: Option<usize>) {
        let mut data = self.0.data.borrow_mut();
        data.cursor = to;
        data.column = column;
        data.shown = None;
        data.reveal = true;
    }

    /// `n` (older) and `N` (newer): the next match of the accepted Find's query from the caret
    /// (`repeat_select_search`): before it for older, after the grapheme it is on for newer, never
    /// wrapping. The caret goes to the match, a range marked going on from it.
    fn again(&self, rows: &RowTexts, newer: bool) {
        let (query, cursor) = {
            let data = self.0.data.borrow();
            (data.query.clone(), data.cursor)
        };
        if query.is_empty() {
            return;
        }
        let flat = rows.flat();
        let (from, direction) = if newer {
            let after = flat
                .line_at(cursor)
                .map_or(cursor, |line| flat.grapheme_end(cursor, line));
            (after, Direction::Newer)
        } else {
            (cursor, Direction::Older)
        };
        let (row, offset) = rows.row_at(from);
        if let Some(hit) = find::repeat(rows, &query, (row, offset), direction) {
            self.move_to(
                place(flat, rows.flat_offset(hit.row, hit.range.start)),
                None,
            );
        }
    }

    /// The pane gives the mode the rows it reads (while it is on). Places the caret the first
    /// time. Whether the mode stays: it ends where nothing is selectable.
    pub fn read(&self, rows: &Rc<RowTexts>) -> bool {
        let stops = &rows.flat().stops;
        let mut data = self.0.data.borrow_mut();
        if !data.active {
            return false;
        }
        data.rows = Some(rows.clone());
        // nothing to select (no line with a character in it): `begin_select_mode` is refused
        if stops.iter().all(Range::is_empty) {
            data.active = false;
            data.refused = true;
            drop(data);
            self.notify();
            return false;
        }
        if !std::mem::replace(&mut data.placed, true) {
            let last = stops.iter().rev().find(|line| !line.is_empty());
            data.cursor = last.or(stops.last()).map_or(0, |line| line.start);
        }
        // rows that changed under the caret: it stays on a place that is still there
        if rows.flat().line_at(data.cursor).is_none() {
            let near = stops.iter().rev().find(|line| line.start <= data.cursor);
            data.cursor = near.or(stops.first()).map_or(0, |line| line.start);
        }
        true
    }

    /// `g` waits for the older pages to bring the first row.
    pub fn beginning(&self) -> bool {
        let data = self.0.data.borrow();
        data.active && data.beginning
    }

    /// The last page is in: the caret goes to the first row (`complete_select_beginning`).
    pub fn finish_beginning(&self) {
        let rows = {
            let mut data = self.0.data.borrow_mut();
            std::mem::take(&mut data.beginning)
                .then(|| data.rows.clone())
                .flatten()
        };
        if let Some(rows) = rows {
            self.go(&rows, Motion::Beginning);
            self.notify();
        }
    }

    /// The pages were refused: the wait for the first row ends where the caret is.
    pub fn cancel_beginning(&self) {
        self.0.data.borrow_mut().beginning = false;
    }

    /// The row the caret is on, once, when it moved (the pane scrolls it into view).
    pub fn reveal(&self) -> Option<usize> {
        let mut data = self.0.data.borrow_mut();
        let moved = std::mem::take(&mut data.reveal);
        let rows = data.rows.as_ref()?;
        moved.then(|| rows.row_at(data.cursor).0)
    }

    /// What the area is to select: the caret's grapheme, or the marked range.
    fn range(&self, flat: &Flat) -> Option<Range<usize>> {
        let data = self.0.data.borrow();
        let cursor = data.cursor;
        let (lo, hi) = match data.mark {
            Some(mark) => (mark.anchor.min(cursor), mark.anchor.max(cursor)),
            None => (cursor, cursor),
        };
        let (first, last) = (flat.line_at(lo)?, flat.line_at(hi)?);
        match data.mark.map(|mark| mark.unit) {
            Some(Unit::Line) => Some(first.start..last.end),
            _ => {
                let end = flat.grapheme_end(hi, last);
                (end > hi || lo < hi).then_some(lo..end)
            }
        }
    }

    /// The caret's cell, bold and underlined whatever else is selected (the oracle's
    /// `render_select_cursor`): the area draws the pen over the cell's text and the selection's
    /// REVERSED over both. `rows` is what the pane reads, none where it reads nothing; the
    /// mode being off, the decoration is let go. Asked only when the cell or the rows changed.
    ///
    /// Flutter: a `TextSpan` of the caret's grapheme in `SelectableRegion`'s second highlight.
    pub fn decorate(&self, rows: Option<&Rc<RowTexts>>, selection: &TextSelection) {
        let rows = rows.filter(|_| self.active());
        let cell = rows.and_then(|rows| {
            let flat = rows.flat();
            let cursor = self.0.data.borrow().cursor;
            let line = flat.line_at(cursor)?;
            let end = flat.grapheme_end(cursor, line);
            (end > cursor).then(|| (cursor..end, rows.revision_of()))
        });
        {
            let mut data = self.0.data.borrow_mut();
            if data.decorated == cell {
                return;
            }
            data.decorated.clone_from(&cell);
        }
        let decorations = match (cell, rows) {
            (Some((cell, _)), Some(rows)) => {
                let (row, start) = rows.row_at(cell.start);
                let end = start + cell.len();
                vec![
                    SelectionDecoration::new(SelectionTarget::of(rows), start..end, caret_pen())
                        .item(row),
                ]
            }
            _ => Vec::new(),
        };
        selection.controller().set_decorations(decorations);
    }

    /// Shows what the mode holds in the selection area: the caret's grapheme or the marked range
    /// (a range across rows is a selection of the list as a whole: its object is learned from the
    /// first selection of it, so a range across rows shows from the second frame on).
    pub fn show(&self, rows: &Rc<RowTexts>, selection: &TextSelection) {
        let controller = selection.controller();
        if !self.0.attached.replace(true) {
            // a selection that is let go from outside (a delivered copy, a click) is asked for
            // again: the caret is always shown
            let (watched, again) = (controller.clone(), self.clone());
            controller.add_listener(Rc::new(move || {
                if !watched.has_selection() && again.active() {
                    again.set(|data| data.shown = None);
                }
            }));
        }
        let entering = std::mem::take(&mut self.0.data.borrow_mut().adopt);
        if entering
            && let Some((start, end)) = controller.start().zip(controller.end())
            && let Some((range, whole_lines)) = mouse_range(
                rows.flat(),
                &controller.text(),
                (start.object == end.object).then_some(start.offset),
            )
        {
            let flat = rows.flat();
            let mut data = self.0.data.borrow_mut();
            let unit = if whole_lines {
                Unit::Line
            } else {
                Unit::Character
            };
            data.mark = Some(Mark {
                anchor: range.start,
                unit,
            });
            data.cursor = flat.buffer.character_start_before(range.end);
            data.reveal = false;
        }
        let wanted = self.range(rows.flat());
        self.show_range(rows, selection, wanted, !entering);
    }

    fn show_range(
        &self,
        rows: &Rc<RowTexts>,
        selection: &TextSelection,
        wanted: Option<Range<usize>>,
        learn_list: bool,
    ) {
        let controller = selection.controller();
        if learn_list && self.0.data.borrow().list.is_none() {
            // Once the mode's selectable list has applied a range, its render object can be
            // used for ranges extending across rows.
            self.0.data.borrow_mut().list = controller.start().map(|point| point.object);
        }
        let key = wanted.map(|range| (range, rows.revision_of()));
        if key.is_some() && self.0.data.borrow().shown == key {
            return;
        }
        let Some((range, _)) = key.clone() else {
            controller.clear();
            self.0.data.borrow_mut().shown = None;
            return;
        };
        let ((first, from), (last, to)) = (rows.row_at(range.start), rows.row_at(range.end));
        let list = self.0.data.borrow().list;
        if first == last {
            controller.select(SelectionTarget::of(rows), first, from, to);
        } else if let Some(object) = list {
            let point = |offset| SelectionPoint { object, offset };
            controller.select_between(point(range.start), point(range.end));
        } else {
            // Seed the selectable list's render object by selecting a nonempty part of it.
            let row = if to == 0 { first } else { last };
            controller.select(SelectionTarget::of(rows), row, 0, rows.row_text(row).len());
            self.notify();
            return;
        }
        self.0.data.borrow_mut().shown = key;
    }

    /// The reader whose list the mode began over (Find opens from it).
    pub fn reader(&self) -> Option<Follow> {
        self.0.data.borrow().follow.clone()
    }

    /// Whether the pane refused the mode, once: it began where nothing is selectable
    /// (`begin_select_mode` is refused, and a sheet that was to hold it is done).
    pub fn refused(&self) -> bool {
        std::mem::take(&mut self.0.data.borrow_mut().refused)
    }

    /// Whether the mode's listener has been put on the pane (`watched`), once.
    pub fn watching(&self) -> bool {
        !std::mem::replace(&mut self.0.data.borrow_mut().watched, true)
    }
}

/// The ordinary transcript selects its rendered children, so what the area holds is a text. Match
/// it against the logical text of the select mode, excluding gutters: the range of the list's text
/// it is, and whether it is whole lines. A renderer's byte offset can identify repeated words on
/// one line; repeated matches at the same offset have no unambiguous anchor.
fn mouse_range(flat: &Flat, selected: &str, offset: Option<usize>) -> Option<(Range<usize>, bool)> {
    let selected = selected.trim_end_matches('\n');
    if selected.is_empty() {
        return None;
    }
    let mut text = String::new();
    let mut starts = Vec::new();
    for line in &flat.stops {
        starts.push(text.len());
        text.push_str(&flat.text[line.clone()]);
        text.push('\n');
    }
    let locate = |at: usize| {
        let nth = starts.partition_point(|start| *start <= at) - 1;
        (&flat.stops[nth], flat.stops[nth].start + at - starts[nth])
    };
    // A selected substring may overlap another occurrence ("aa" in "aaa").
    let first_char = selected.chars().next()?.len_utf8();
    let mut after = 0;
    let mut matches = std::iter::from_fn(|| {
        let start = text.get(after..)?.find(selected)? + after;
        after = start + first_char;
        Some(start)
    })
    .peekable();
    let first = matches.next()?;
    let start = if matches.peek().is_some() {
        let offset = offset?;
        let mut at_offset = std::iter::once(first)
            .chain(matches)
            .filter(|&index| locate(index).1 - locate(index).0.start == offset);
        let only = at_offset.next()?;
        at_offset.next().is_none().then_some(only)?
    } else {
        first
    };
    let ((first, from), (last, to)) = (locate(start), locate(start + selected.len()));
    Some((from..to, from == first.start && to == last.end))
}

/// Where a caret stands for a match that starts at `at`: on the grapheme there, where that is a
/// stop; the end of a line is not (the match began on its line break): the next line's start, or
/// the last grapheme where none follows (`move_select_cursor_to_search_match`).
fn place(flat: &Flat, at: usize) -> usize {
    let next = || flat.stops.iter().find(|line| line.start > at);
    let Some(line) = flat.line_at(at) else {
        // a match in a gutter: the next line there is a stop on
        return next().or(flat.stops.last()).map_or(at, |line| line.start);
    };
    if line.is_empty() {
        line.start
    } else if at >= line.end {
        next().map_or_else(|| last_grapheme(flat, line), |line| line.start)
    } else {
        let end = flat.grapheme_end(at, line);
        flat.buffer
            .character_start_before_in(end, line.start, line.end)
    }
}

/// The start of the last grapheme of `line` (its start where it is empty).
fn last_grapheme(flat: &Flat, line: &Range<usize>) -> usize {
    flat.buffer
        .character_start_before_in(line.end, line.start, line.end)
}

/// What the caret's cell is drawn in whatever else is selected: the oracle's `render_select_cursor`
/// patches reversed, bold and underlined on it, so it stays reversed while Find shows a match
/// elsewhere.
fn caret_pen() -> Pen {
    Style::new()
        .attrs(Attrs::REVERSE | Attrs::BOLD | Attrs::UNDERLINE)
        .pen()
}

/// The display column of `offset` in `line`.
fn column_of(flat: &Flat, line: &Range<usize>, offset: usize) -> usize {
    rtwk_core::unicode::string_width(
        &flat.text[line.start..offset.max(line.start)],
        rtwk_core::unicode::TextMode::Graphemes,
        1,
    )
}

/// The byte of `line` at display column `column`, or its last grapheme (`boundary`: its end).
fn offset_at(flat: &Flat, line: &Range<usize>, column: usize, boundary: bool) -> usize {
    let mut offset = line.start;
    while offset < line.end {
        let next = flat.grapheme_end(offset, line);
        if next <= offset || column_of(flat, line, next) > column {
            break;
        }
        if next >= line.end {
            return if boundary {
                line.end
            } else {
                last_grapheme(flat, line)
            };
        }
        offset = next;
    }
    offset
}

/// Where `motion` takes the caret from `cursor`, and the display column to keep (up and down).
/// `boundary`: the caret may stand after the last grapheme of a line (a range's active end).
fn moved(
    flat: &Flat,
    cursor: usize,
    column: Option<usize>,
    motion: Motion,
    boundary: bool,
) -> (usize, Option<usize>) {
    let stops = &flat.stops;
    let Some(here) = flat
        .index_at(cursor)
        .or_else(|| (!stops.is_empty()).then_some(0))
    else {
        return (cursor, None);
    };
    let (line, buffer) = (&stops[here], &flat.buffer);
    let (start, end) = (line.start, line.end);
    // the blank lines between are not stops
    let before = || stops[..here].iter().rev().find(|line| !line.is_empty());
    let after = || stops[here + 1..].iter().find(|line| !line.is_empty());
    let to = match motion {
        Motion::Left if cursor > start => buffer.character_start_before_in(cursor, start, end),
        Motion::Left => before().map_or(cursor, |line| {
            if boundary {
                line.end
            } else {
                last_grapheme(flat, line)
            }
        }),
        Motion::Right => {
            let next = flat.grapheme_end(cursor, line);
            if next < end || (boundary && next > cursor) {
                next
            } else {
                after().map_or(cursor, |line| line.start)
            }
        }
        Motion::Rows(by) => {
            let target = here.saturating_add_signed(by).min(stops.len() - 1);
            if target == here {
                return (cursor, column);
            }
            let column = column.unwrap_or_else(|| column_of(flat, line, cursor));
            return (
                offset_at(flat, &stops[target], column, boundary),
                Some(column),
            );
        }
        Motion::LineStart => start,
        Motion::LineEnd => last_grapheme(flat, line),
        Motion::Beginning => stops[0].start,
        Motion::End => last_grapheme(flat, &stops[stops.len() - 1]),
        Motion::WordForward => {
            let word_end = buffer.word_end_after_in(cursor, false, start, end);
            if word_end < end {
                let next_end = buffer.word_end_after_in(word_end, false, start, end);
                let next = buffer.word_start_before_in(next_end, false, start, end);
                next.max(word_end.min(next_end))
            } else {
                after().map_or(cursor, |line| line.start)
            }
        }
        Motion::WordBackward if cursor > start => {
            buffer.word_start_before_in(cursor, false, start, end)
        }
        Motion::WordBackward => before().map_or(cursor, |line| {
            buffer.word_start_before_in(line.end, false, line.start, line.end)
        }),
        Motion::WordEnd => {
            let word_end = buffer.word_end_after_in(cursor, false, start, end);
            if word_end > flat.grapheme_end(cursor, line) {
                buffer.character_start_before_in(word_end, start, end)
            } else {
                after().map_or(cursor, |line| {
                    let word_end =
                        buffer.word_end_after_in(line.start, false, line.start, line.end);
                    buffer.character_start_before_in(word_end, line.start, line.end)
                })
            }
        }
    };
    (to, None)
}

/// The caret as a mode of the transcript (`mode_list!`): no fixture states of its own.
pub struct Mode;

impl TranscriptMode for Mode {
    const NAME: &'static str = "caret";
}
