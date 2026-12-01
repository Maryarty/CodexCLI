//! Select mode (`leader [`): a keyboard caret and a mark over the rows' text. rtwk's keyboard
//! caret (`SelectionArea::keyboard`, `set_caret`) is a point with an exclusive selection and
//! moves only by its own keys; the oracle's is a cell with an inclusive mark and vim motions
//! (gap row `G-new-sel-visual-caret`). So the controller keeps the caret and the mark as
//! (row, byte) and gives them to the area the way an app does ("a search selects its match"):
//! the marked range is `area.select_between` over `list.selection_point`, the caret one
//! `SelectionDecoration::caret` through `area.set_decorations`, the caret's row is kept in view
//! by `list.ensure_index_visible`. No widget of ours draws a caret.
//!
//! The text the caret walks is the rows' region text, the one the list selects in: the rows that
//! have text, joined by line breaks, in a `TextBuffer`; its lines, characters and words are the
//! motions ([`Motion`]). A key of the mode is looked up in [`KEYS`] and run with
//! [`run`](SelectController::run); the controller has no key dispatcher.

use std::cell::Cell;
use std::rc::Rc;

use rtwk::editing::TextBuffer;
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::{SelectionAreaController, SelectionDecoration};
use rtwk::render::{Pen, TextMode, string_width};
use rtwk::style::Attrs;

use rtwk::scroll::ListController;

/// Where the caret is: a row (oldest first) and a byte in its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Caret {
    pub row: usize,
    pub byte: usize,
}

/// A mark: the fixed end, and whether it marks whole lines (`V`) or characters (`v`); the caret
/// is the other end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub anchor: Caret,
    pub lines: bool,
}

/// What the mode asks of the one who owns the modes after a command.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The caret or the mark moved (or the command changed nothing).
    Moved,
    /// Copy `text`; `latest` (Enter) then follows the transcript's tail when the copy is confirmed.
    Copy { text: String, latest: bool },
    /// The mode ended (already cleaned): back to reading.
    Leave,
    /// `/`: begin Find; the caret and the mark stay held.
    Find,
}

/// The text the caret walks and the places it names: the area the page selects in and its item
/// list (its item addressing), the rows' region text as the list gives it, how many lines a page is.
pub struct Doc<'a> {
    pub area: &'a SelectionAreaController,
    pub list: &'a ListController,
    pub rows: usize,
    pub page: usize,
    pub text: &'a dyn Fn(usize) -> String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    HalfUp,
    HalfDown,
    First,
    Last,
    LineStart,
    LineEnd,
    Word,
    WordBack,
    WordEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// A motion; the flag: it extends a mark (starts one) as Shift+arrow does.
    Go(Motion, bool),
    /// `v` (false) and `V` (true).
    Mark(bool),
    Swap,
    /// Copy; the flag: and follow the tail (Enter).
    Copy(bool),
    Escape,
    Quit,
    Find,
}

/// The keys of the mode, spelled as in a keymap file (`keymap::meaning` reads them).
pub const KEYS: &[(&[&str], Verb)] = &[
    (&["left", "h"], Verb::Go(Motion::Left, false)),
    (&["right", "l"], Verb::Go(Motion::Right, false)),
    (&["up", "k"], Verb::Go(Motion::Up, false)),
    (&["down", "j"], Verb::Go(Motion::Down, false)),
    (&["shift+left"], Verb::Go(Motion::Left, true)),
    (&["shift+right"], Verb::Go(Motion::Right, true)),
    (&["shift+up"], Verb::Go(Motion::Up, true)),
    (&["shift+down"], Verb::Go(Motion::Down, true)),
    (&["pageup", "ctrl+b"], Verb::Go(Motion::PageUp, false)),
    (&["pagedown", "ctrl+f"], Verb::Go(Motion::PageDown, false)),
    (&["ctrl+u"], Verb::Go(Motion::HalfUp, false)),
    (&["ctrl+d"], Verb::Go(Motion::HalfDown, false)),
    (&["ctrl+home", "g"], Verb::Go(Motion::First, false)),
    (&["ctrl+end", "shift+g"], Verb::Go(Motion::Last, false)),
    (&["home", "0"], Verb::Go(Motion::LineStart, false)),
    (&["end", "$"], Verb::Go(Motion::LineEnd, false)),
    (&["w"], Verb::Go(Motion::Word, false)),
    (&["b"], Verb::Go(Motion::WordBack, false)),
    (&["e"], Verb::Go(Motion::WordEnd, false)),
    (&["v", "space"], Verb::Mark(false)),
    (&["shift+v"], Verb::Mark(true)),
    (&["o"], Verb::Swap),
    (
        &["y", "ctrl+c", "super+c", "ctrl+insert"],
        Verb::Copy(false),
    ),
    (&["enter"], Verb::Copy(true)),
    (&["escape"], Verb::Escape),
    (&["q"], Verb::Quit),
    (&["/"], Verb::Find),
];

#[derive(Clone)]
pub struct SelectController {
    pub caret: Rc<ValueNotifier<Caret>>,
    pub mark: Rc<ValueNotifier<Option<Mark>>>,
    /// The column up and down keep over lines shorter than it.
    column: Rc<Cell<Option<usize>>>,
}

impl Default for SelectController {
    fn default() -> Self {
        SelectController {
            caret: Rc::new(ValueNotifier::new(Caret::default())),
            mark: Rc::new(ValueNotifier::new(None)),
            column: Rc::new(Cell::new(None)),
        }
    }
}

/// The rows that have text, joined by line breaks (as the list joins its items' text): where the
/// caret can stand is a grapheme's start, or the one place of an empty line.
struct Walk {
    text: String,
    buffer: TextBuffer,
    /// The row and the offset in `text` where its text starts, in order.
    rows: Vec<(usize, usize)>,
}

impl Walk {
    fn of(doc: &Doc) -> Walk {
        let mut text = String::new();
        let mut rows = Vec::new();
        for row in 0..doc.rows {
            let own = (doc.text)(row);
            if own.is_empty() {
                continue;
            }
            if !rows.is_empty() {
                text.push('\n');
            }
            rows.push((row, text.len()));
            text.push_str(&own);
        }
        Walk {
            buffer: TextBuffer::new(&text),
            text,
            rows,
        }
    }

    /// The offset of `at` (a row that lost its text takes the next one's start).
    fn offset(&self, at: Caret) -> usize {
        match self.rows.iter().find(|(row, _)| *row >= at.row) {
            Some(&(row, start)) if row == at.row => (start + at.byte).min(self.text.len()),
            Some(&(_, start)) => start,
            None => self.text.len(),
        }
    }

    /// The caret at `offset`.
    fn caret(&self, offset: usize) -> Caret {
        let at = self.rows.partition_point(|(_, start)| *start <= offset);
        let (row, start) = self.rows[at.saturating_sub(1)];
        Caret {
            row,
            byte: offset - start,
        }
    }

    fn line(&self, offset: usize) -> usize {
        self.buffer.line_of(offset)
    }

    /// The first stop of `line`.
    fn first(&self, line: usize) -> usize {
        self.buffer.line_start(line)
    }

    /// The last stop of `line`: its last grapheme's start, the one place of an empty line.
    fn last(&self, line: usize) -> usize {
        let (start, end) = (self.buffer.line_start(line), self.buffer.line_end(line));
        if start == end {
            start
        } else {
            self.buffer.character_start_before(end)
        }
    }

    fn lines(&self) -> usize {
        self.buffer.line_count()
    }

    /// The stop of `line` at `column` cells, or the last one the line has.
    fn at_column(&self, line: usize, column: usize) -> usize {
        let (start, end) = (self.buffer.line_start(line), self.buffer.line_end(line));
        let mut stop = start;
        while stop < end {
            let next = self.buffer.character_end_after(stop);
            if width(&self.text[start..next]) > column {
                break;
            }
            stop = next;
        }
        if stop == end && stop > start {
            self.buffer.character_start_before(stop)
        } else {
            stop
        }
    }

    /// The column in cells of the stop at `offset`.
    fn column(&self, offset: usize) -> usize {
        width(&self.text[self.first(self.line(offset))..offset])
    }

    /// Where `motion` takes the caret from `at`; none where it cannot go. `page` lines make a page.
    fn go(&self, at: usize, motion: Motion, column: usize, page: usize) -> Option<usize> {
        let line = self.line(at);
        let by = |n: isize| {
            let to = line.saturating_add_signed(n).min(self.lines() - 1);
            Some(self.at_column(to, column))
        };
        let half = isize::try_from(page.div_ceil(2).max(1)).unwrap_or(1);
        let whole = isize::try_from(page.saturating_sub(1).max(1)).unwrap_or(1);
        let b = &self.buffer;
        match motion {
            Motion::Left if at > self.first(line) => Some(b.character_start_before(at)),
            Motion::Left => line.checked_sub(1).map(|up| self.last(up)),
            Motion::Right => {
                let next = b.character_end_after(at);
                let more = line + 1 < self.lines();
                if next < b.line_end(line) {
                    Some(next)
                } else {
                    more.then(|| self.first(line + 1))
                }
            }
            Motion::Up => by(-1),
            Motion::Down => by(1),
            Motion::PageUp => by(-whole),
            Motion::PageDown => by(whole),
            Motion::HalfUp => by(-half),
            Motion::HalfDown => by(half),
            Motion::First => Some(0),
            Motion::Last => Some(self.last(self.lines() - 1)),
            Motion::LineStart => Some(self.first(line)),
            Motion::LineEnd => Some(self.last(line)),
            Motion::Word => {
                let end = b.word_end_after(at, false);
                let next = b.word_end_after(end, false);
                (next > end).then(|| b.word_start_before(next, false))
            }
            Motion::WordBack => Some(b.word_start_before(at, false)).filter(|s| *s < at),
            Motion::WordEnd => {
                let end = b.word_end_after(b.character_end_after(at), false);
                Some(b.character_start_before(end)).filter(|s| *s > at)
            }
        }
    }

    /// The offsets `[from, to)` a mark between `a` and `b` (either order) covers.
    fn marked(&self, a: usize, b: usize, lines: bool) -> (usize, usize) {
        let (lo, hi) = (a.min(b), a.max(b));
        let at = self.line(hi);
        if lines {
            return (self.first(self.line(lo)), self.buffer.line_end(at));
        }
        let end = if hi == self.buffer.line_end(at) {
            hi
        } else {
            self.buffer.character_end_after(hi)
        };
        (lo, end)
    }
}

fn width(text: &str) -> usize {
    string_width(text, TextMode::Graphemes, 1)
}

impl SelectController {
    /// Starts the mode at the last line of the thread; false when nothing in it can be selected.
    pub fn begin(&self, doc: &Doc) -> bool {
        let walk = Walk::of(doc);
        if walk.rows.is_empty() {
            return false;
        }
        self.mark.set_value(None);
        self.column.set(None);
        self.put(doc, &walk, walk.first(walk.lines() - 1), false);
        true
    }

    /// Ends the mode: no mark, no caret on the screen, nothing selected.
    pub fn end(&self, area: &SelectionAreaController) {
        self.mark.set_value(None);
        self.column.set(None);
        area.clear_decorations();
        area.clear();
    }

    /// The caret lands on `at` (Find accepted a match), the mark, if any, keeps its end.
    pub fn land(&self, doc: &Doc, at: Caret) {
        self.column.set(None);
        let walk = Walk::of(doc);
        if !walk.rows.is_empty() {
            self.put(doc, &walk, walk.offset(at), true);
        }
    }

    /// Runs a command of [`KEYS`].
    pub fn run(&self, doc: &Doc, command: Verb) -> Step {
        match command {
            Verb::Go(motion, extend) => self.go(doc, motion, extend),
            Verb::Copy(latest) => return self.copy(doc, latest),
            Verb::Escape if self.mark.value().is_some() => {
                self.mark.set_value(None);
                self.show(doc);
            }
            Verb::Escape | Verb::Quit => {
                self.end(doc.area);
                return Step::Leave;
            }
            Verb::Find => return Step::Find,
            Verb::Mark(lines) => self.marked(doc, lines),
            Verb::Swap => self.swap(doc),
        }
        Step::Moved
    }

    /// The caret moves by `motion` (a motion that cannot go leaves it), extending the mark when
    /// `extend` (a mark is started at the caret if there is none).
    pub fn go(&self, doc: &Doc, motion: Motion, extend: bool) {
        let walk = Walk::of(doc);
        if walk.rows.is_empty() {
            return;
        }
        let at = walk.offset(self.caret.value());
        let vertical = matches!(
            motion,
            Motion::Up
                | Motion::Down
                | Motion::PageUp
                | Motion::PageDown
                | Motion::HalfUp
                | Motion::HalfDown
        );
        let column = match self.column.get() {
            Some(column) if vertical => column,
            _ => walk.column(at),
        };
        self.column.set(vertical.then_some(column));
        if extend && self.mark.value().is_none() {
            self.mark.set_value(Some(Mark {
                anchor: walk.caret(at),
                lines: false,
            }));
        }
        let to = walk.go(at, motion, column, doc.page).unwrap_or(at);
        self.put(doc, &walk, to, true);
    }

    /// The marked text goes to the clipboard; `latest` (Enter) then follows the tail. With nothing
    /// marked Enter ends the mode and the others do nothing.
    fn copy(&self, doc: &Doc, latest: bool) -> Step {
        let text = doc.area.text();
        match (text.is_empty(), latest) {
            (true, true) => {
                self.end(doc.area);
                Step::Leave
            }
            (true, false) => Step::Moved,
            _ => Step::Copy { text, latest },
        }
    }

    /// `v` / `V`: marks from the caret; the same again clears it; the other kind changes the kind.
    fn marked(&self, doc: &Doc, lines: bool) {
        let caret = self.caret.value();
        match self.mark.value() {
            Some(m) if m.lines == lines => self.mark.set_value(None),
            Some(m) => self.mark.set_value(Some(Mark { lines, ..m })),
            None => self.mark.set_value(Some(Mark {
                anchor: caret,
                lines,
            })),
        }
        self.show(doc);
    }

    /// The caret and the mark as they are, given to the area again.
    fn show(&self, doc: &Doc) {
        let walk = Walk::of(doc);
        if !walk.rows.is_empty() {
            self.put(doc, &walk, walk.offset(self.caret.value()), false);
        }
    }

    /// `o`: the caret and the mark's fixed end change places.
    fn swap(&self, doc: &Doc) {
        let Some(mark) = self.mark.value() else {
            return;
        };
        let walk = Walk::of(doc);
        let caret = self.caret.value();
        self.mark.set_value(Some(Mark {
            anchor: caret,
            ..mark
        }));
        if !walk.rows.is_empty() {
            self.put(doc, &walk, walk.offset(mark.anchor), true);
        }
    }

    /// Moves the caret to `to` and shows it; the marked range goes to the area. The list scrolls to
    /// the caret's row when the caret moved (`reveal`), not where the mode began (the reader is
    /// where it is) or shows what it has again.
    fn put(&self, doc: &Doc, walk: &Walk, to: usize, reveal: bool) {
        let caret = walk.caret(to);
        self.caret.set_value(caret);
        let point = |at: usize| {
            let at = walk.caret(at);
            doc.list.selection_point(at.row, at.byte)
        };
        let Some(at) = point(to) else {
            return;
        };
        let range = self.mark.value().map(|m| {
            let (from, end) = walk.marked(walk.offset(m.anchor), to, m.lines);
            (point(from), point(end))
        });
        match range {
            Some((Some(a), Some(b))) => doc.area.select_between(a, b),
            _ => doc.area.clear(),
        }
        let pen = Pen::new().attrs(Attrs::BOLD | Attrs::UNDERLINE | Attrs::REVERSE);
        doc.area
            .set_decorations(vec![SelectionDecoration::caret(at.object, at.offset, pen)]);
        if reveal {
            doc.list.ensure_index_visible(caret.row);
        }
    }
}
