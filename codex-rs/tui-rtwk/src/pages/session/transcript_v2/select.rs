//! Select mode (`leader [`): a keyboard caret and a mark over the rows' text. rtwk has no keyboard
//! caret in a `SelectionArea`, so this is a controller that keeps the caret and the mark as
//! (row, byte) and gives them to the area the way an app does ("a search selects its match"):
//! the marked range is `select_between`, the caret a `SelectionDecoration::caret`, the row is
//! kept in view by `ensure_index_visible`. The text is the rows' item text, the same the list
//! gives its selection ([`Doc`]); an item of rtwk's list is one line, so a row is a line.

use std::cell::Cell;
use std::rc::Rc;

use rtwk::editing::TextBuffer;
use rtwk::focus::KeyPress;
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::{SelectionAreaController, SelectionDecoration, SelectionPoint};
use rtwk::render::{Pen, TextMode, grapheme_boundaries, string_width};
use rtwk::scroll::ListController;
use rtwk::style::Attrs;

use crate::keymap::meaning;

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

/// What a key of the mode asks of the one who owns the modes.
#[derive(Debug, PartialEq, Eq)]
pub enum Keyed {
    /// Not a key of the mode (`n`/`N` are Find's).
    Pass,
    /// Taken: the caret or the mark moved.
    Taken,
    /// Copy `text`; `latest` (Enter) then follows the transcript's tail when the copy is confirmed.
    Copy { text: String, latest: bool },
    /// The mode ended (already cleaned): back to reading.
    Leave,
    /// `/`: begin Find; the caret and the mark stay held.
    Find,
}

/// The text the caret walks and the places it names: the list the `SelectionArea` selects in, the
/// rows' text as the list's `item_text` gives it, how many lines a page is.
pub struct Doc<'a> {
    pub list: &'a ListController,
    pub area: &'a SelectionAreaController,
    pub rows: usize,
    pub page: usize,
    pub text: &'a dyn Fn(usize) -> String,
}

#[derive(Clone, Copy)]
enum Go {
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

#[derive(Clone, Copy)]
enum Do {
    /// A motion; the flag: it extends a mark (starts one) as Shift+arrow does.
    Go(Go, bool),
    Mark(bool),
    Swap,
    /// Copy; the flag: and follow the tail (Enter).
    Copy(bool),
    Escape,
    Quit,
    Find,
}

/// The keys of the mode, spelled as in a keymap file.
const KEYS: &[(&[&str], Do)] = &[
    (&["left", "h"], Do::Go(Go::Left, false)),
    (&["right", "l"], Do::Go(Go::Right, false)),
    (&["up", "k"], Do::Go(Go::Up, false)),
    (&["down", "j"], Do::Go(Go::Down, false)),
    (&["shift+left"], Do::Go(Go::Left, true)),
    (&["shift+right"], Do::Go(Go::Right, true)),
    (&["shift+up"], Do::Go(Go::Up, true)),
    (&["shift+down"], Do::Go(Go::Down, true)),
    (&["pageup", "ctrl+b"], Do::Go(Go::PageUp, false)),
    (&["pagedown", "ctrl+f"], Do::Go(Go::PageDown, false)),
    (&["ctrl+u"], Do::Go(Go::HalfUp, false)),
    (&["ctrl+d"], Do::Go(Go::HalfDown, false)),
    (&["ctrl+home", "g"], Do::Go(Go::First, false)),
    (&["ctrl+end", "shift+g"], Do::Go(Go::Last, false)),
    (&["home", "0"], Do::Go(Go::LineStart, false)),
    (&["end", "$"], Do::Go(Go::LineEnd, false)),
    (&["w"], Do::Go(Go::Word, false)),
    (&["b"], Do::Go(Go::WordBack, false)),
    (&["e"], Do::Go(Go::WordEnd, false)),
    (&["v", "space"], Do::Mark(false)),
    (&["shift+v"], Do::Mark(true)),
    (&["o"], Do::Swap),
    (&["y", "ctrl+c", "super+c", "ctrl+insert"], Do::Copy(false)),
    (&["enter"], Do::Copy(true)),
    (&["escape"], Do::Escape),
    (&["q"], Do::Quit),
    (&["/"], Do::Find),
];

#[derive(Clone)]
pub struct SelectController {
    pub caret: Rc<ValueNotifier<Caret>>,
    pub mark: Rc<ValueNotifier<Option<Mark>>>,
    /// The column up and down keep over rows shorter than it.
    column: Rc<Cell<Option<usize>>>,
}

/// Where the caret can stand in `text`: the starts of its graphemes, the one place of an empty row.
fn stops(text: &str) -> Vec<usize> {
    if text.is_empty() {
        return vec![0];
    }
    grapheme_boundaries(text).map(|(start, _)| start).collect()
}

fn width(text: &str) -> usize {
    string_width(text, TextMode::Graphemes, 1)
}

impl Doc<'_> {
    fn point(&self, at: Caret) -> Option<SelectionPoint> {
        self.list
            .selection_point(self.rows.checked_sub(at.row + 1)?, at.byte)
    }

    /// The nearest row after (`forward`) or before `row` that has text.
    fn near(&self, row: usize, forward: bool) -> Option<usize> {
        let mut rows: Box<dyn Iterator<Item = usize>> = if forward {
            Box::new(row + 1..self.rows)
        } else {
            Box::new((0..row).rev())
        };
        rows.find(|r| !(self.text)(*r).is_empty())
    }

    /// The first (`end` false) or last stop of row `row`.
    fn stop_of(&self, row: usize, end: bool) -> Caret {
        let at = stops(&(self.text)(row));
        let byte = if end { at.last() } else { at.first() };
        Caret {
            row,
            byte: byte.copied().unwrap_or(0),
        }
    }

    /// The first (`end` false) or last stop of the text.
    fn edge(&self, end: bool) -> Option<Caret> {
        let mut rows: Box<dyn Iterator<Item = usize>> = if end {
            Box::new((0..self.rows).rev())
        } else {
            Box::new(0..self.rows)
        };
        let row = rows.find(|r| !(self.text)(*r).is_empty());
        row.map(|row| self.stop_of(row, end))
    }

    /// One stop right (left): in the row, else the first (last) of the next (previous) row.
    fn step(&self, at: Caret, forward: bool) -> Option<Caret> {
        let here = stops(&(self.text)(at.row));
        let within = if forward {
            here.iter().find(|s| **s > at.byte)
        } else {
            here.iter().rev().find(|s| **s < at.byte)
        };
        match within {
            Some(&byte) => Some(Caret { byte, ..at }),
            None => self.other(at.row, forward),
        }
    }

    /// The first (`forward`) or last stop of the next (previous) row with text.
    fn other(&self, row: usize, forward: bool) -> Option<Caret> {
        Some(self.stop_of(self.near(row, forward)?, !forward))
    }

    /// `n` rows with text down (up when negative) from `at`, to the stop at `column` or the last
    /// one the row has; stops at the edge of the text.
    fn down(&self, at: Caret, n: isize, column: usize) -> Caret {
        let row = (0..n.unsigned_abs()).fold(at.row, |r, _| self.near(r, n > 0).unwrap_or(r));
        let text = (self.text)(row);
        let stop = stops(&text)
            .into_iter()
            .take_while(|s| width(&text[..*s]) <= column);
        Caret {
            row,
            byte: stop.last().unwrap_or(0),
        }
    }

    /// The next word start (`how` 0), the previous (-1) or the end of the word (1) in the row,
    /// else the next (previous) row's first (last) stop.
    fn word(&self, at: Caret, how: i8) -> Option<Caret> {
        let buffer = TextBuffer::new(&(self.text)(at.row));
        let rel = at.byte;
        let found = match how {
            0 => {
                let end = buffer.word_end_after(rel, false);
                let next = buffer.word_end_after(end, false);
                (next > end).then(|| buffer.word_start_before(next, false))
            }
            -1 => Some(buffer.word_start_before(rel, false)).filter(|s| *s < rel),
            _ => {
                let end = buffer.word_end_after(buffer.character_end_after(rel), false);
                Some(buffer.character_start_before(end)).filter(|s| *s > rel)
            }
        };
        match found {
            Some(byte) => Some(Caret { byte, ..at }),
            None => self.other(at.row, how >= 0),
        }
    }
}

impl SelectController {
    /// Starts the mode at the last line of the thread; false when nothing in it can be selected.
    pub fn begin(&self, doc: &Doc) -> bool {
        let Some(last) = doc.edge(true) else {
            return false;
        };
        self.mark.set_value(None);
        self.column.set(None);
        self.put(doc, doc.stop_of(last.row, false));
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
        self.put(doc, at);
    }

    /// A key of the mode.
    pub fn key(&self, doc: &Doc, key: &KeyPress) -> Keyed {
        let caret = self.caret.value();
        let rows = |n: isize| (self.rows(doc, caret, n), true);
        let half = isize::try_from(doc.page.div_ceil(2).max(1)).unwrap_or(1);
        let page = isize::try_from(doc.page.saturating_sub(1).max(1)).unwrap_or(1);
        let (go, extend) = match meaning(KEYS, key) {
            Some(Do::Go(go, extend)) => (go, extend),
            Some(Do::Copy(latest)) => return self.copy(doc, latest),
            Some(Do::Escape) if self.mark.value().is_some() => {
                self.mark.set_value(None);
                self.put(doc, caret);
                return Keyed::Taken;
            }
            Some(Do::Escape | Do::Quit) => {
                self.end(doc.area);
                return Keyed::Leave;
            }
            Some(Do::Find) => return Keyed::Find,
            Some(Do::Mark(lines)) => return self.marked(doc, caret, lines),
            Some(Do::Swap) => {
                if let Some(mark) = self.mark.value() {
                    self.mark.set_value(Some(Mark {
                        anchor: caret,
                        ..mark
                    }));
                    self.put(doc, mark.anchor);
                }
                return Keyed::Taken;
            }
            None => return Keyed::Pass,
        };
        let other = |to: Option<Caret>| (to, false);
        let (to, vertical) = match go {
            Go::Left => other(doc.step(caret, false)),
            Go::Right => other(doc.step(caret, true)),
            Go::Up => rows(-1),
            Go::Down => rows(1),
            Go::PageUp => rows(-page),
            Go::PageDown => rows(page),
            Go::HalfUp => rows(-half),
            Go::HalfDown => rows(half),
            Go::First => other(doc.edge(false)),
            Go::Last => other(doc.edge(true)),
            Go::LineStart => other(Some(doc.stop_of(caret.row, false))),
            Go::LineEnd => other(Some(doc.stop_of(caret.row, true))),
            Go::Word => other(doc.word(caret, 0)),
            Go::WordBack => other(doc.word(caret, -1)),
            Go::WordEnd => other(doc.word(caret, 1)),
        };
        if extend && self.mark.value().is_none() {
            self.mark_at(caret, false);
        }
        if !vertical {
            self.column.set(None);
        }
        self.put(doc, to.unwrap_or(caret));
        Keyed::Taken
    }

    /// The marked text goes to the clipboard; `latest` (Enter) then follows the tail. With nothing
    /// marked Enter ends the mode and the others do nothing.
    fn copy(&self, doc: &Doc, latest: bool) -> Keyed {
        let text = doc.area.text();
        match (text.is_empty(), latest) {
            (true, true) => {
                self.end(doc.area);
                Keyed::Leave
            }
            (true, false) => Keyed::Taken,
            _ => Keyed::Copy { text, latest },
        }
    }

    fn mark_at(&self, anchor: Caret, lines: bool) {
        self.mark.set_value(Some(Mark { anchor, lines }));
    }

    /// `v` / `V`: marks from the caret; the same again clears it; the other kind changes the kind.
    fn marked(&self, doc: &Doc, caret: Caret, lines: bool) -> Keyed {
        match self.mark.value() {
            Some(m) if m.lines == lines => self.mark.set_value(None),
            Some(m) => self.mark.set_value(Some(Mark { lines, ..m })),
            None => self.mark_at(caret, lines),
        }
        self.put(doc, caret);
        Keyed::Taken
    }

    /// `n` rows down (up when negative), the column kept.
    fn rows(&self, doc: &Doc, at: Caret, n: isize) -> Option<Caret> {
        let text = (doc.text)(at.row);
        let column = self
            .column
            .get()
            .unwrap_or_else(|| width(&text[..at.byte.min(text.len())]));
        self.column.set(Some(column));
        Some(doc.down(at, n, column))
    }

    /// Moves the caret to `to` and shows it; the marked range goes to the area.
    fn put(&self, doc: &Doc, to: Caret) {
        self.caret.set_value(to);
        let Some(at) = doc.point(to) else {
            return;
        };
        let range = self.mark.value().map(|m| {
            let (lo, hi) = (m.anchor.min(to), m.anchor.max(to));
            let hi_text = (doc.text)(hi.row);
            if m.lines {
                (
                    Caret { byte: 0, ..lo },
                    Caret {
                        byte: hi_text.len(),
                        ..hi
                    },
                )
            } else {
                let rest = &hi_text[hi.byte.min(hi_text.len())..];
                let next = grapheme_boundaries(rest).next().map_or(0, |(_, end)| end);
                (
                    lo,
                    Caret {
                        byte: hi.byte + next,
                        ..hi
                    },
                )
            }
        });
        match range.and_then(|(a, b)| Some((doc.point(a)?, doc.point(b)?))) {
            Some((a, b)) => doc.area.select_between(a, b),
            None => doc.area.clear(),
        }
        let pen = Pen::new().attrs(Attrs::BOLD | Attrs::UNDERLINE | Attrs::REVERSE);
        doc.area
            .set_decorations(vec![SelectionDecoration::caret(at.object, at.offset, pen)]);
        doc.list
            .ensure_index_visible(doc.rows.saturating_sub(to.row + 1));
    }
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
