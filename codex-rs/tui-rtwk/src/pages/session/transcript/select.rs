//! Select mode (`leader [`): `SelectionArea`'s keyboard mode driven by the mode's vim and arrow
//! keys. The area owns the caret, anchor, goal column, caret decoration, scroll reveal and
//! selection range (`CaretMove`, `CaretSelection`, `move_caret`, `swap_ends`, `enter_caret`,
//! `set_caret`); this controller maps [`KEYS`] verbs onto the area controller and mirrors the
//! mark/caret state for the footer and callers through `add_caret_listener`.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::TextBuffer;
use rtwk::foundation::{Listenable, ValueNotifier, VoidCallback};
use rtwk::gestures::{
    CaretMove, CaretSelection, SelectionAreaController, SelectionDecoration, SelectionPoint,
};
use rtwk::render::Pen;
use rtwk::scroll::ListController;
use rtwk::style::Attrs;

use super::markdown_copy;
use super::markdown_text;
use crate::widgets::measure::Measure;

/// One parsed cell of a Markdown table row, with its byte range in `doc.text(row)` and its
/// `markdown_text::Node` for in-cell rich Markdown copy serialization.
#[derive(Clone, Debug)]
pub struct TableCellInfo {
    pub range: Range<usize>,
    pub text: String,
    pub node: markdown_text::Node,
}

/// Parsed Markdown table grid for one transcript row.
#[derive(Clone, Debug)]
pub struct TableGrid {
    pub row: usize,
    pub cols: usize,
    /// `cells[0]` is the header row; `cells[1..]` are body rows.
    pub cells: Vec<Vec<TableCellInfo>>,
    /// Visual wrap width in columns for each column at the current viewport width.
    pub col_widths: Vec<usize>,
    /// Text segmenter from the view's `segmenter_of(cx)`.
    pub seg: Measure,
}

impl TableGrid {
    /// Finds the `(table_row, table_col)` cell containing `byte` in `doc.text(row)`.
    pub fn cell_at(&self, byte: usize) -> Option<(usize, usize)> {
        for (r, row) in self.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if !cell.range.is_empty() && cell.range.start <= byte && byte <= cell.range.end {
                    return Some((r, c));
                }
            }
        }
        for (r, row) in self.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if cell.range.start == byte {
                    return Some((r, c));
                }
            }
        }
        None
    }

    pub fn cell(&self, pos: (usize, usize)) -> Option<&TableCellInfo> {
        self.cells.get(pos.0)?.get(pos.1)
    }
}

/// Kind of active keyboard table mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableMarkKind {
    /// Rectangular cell selection (`ctrl+x v` / `leader v`).
    Cells,
    /// In-cell text selection (`v` while marking cells).
    Text,
}

/// Active keyboard table mark state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableMark {
    pub row: usize,
    pub anchor_cell: (usize, usize),
    pub active_cell: (usize, usize),
    pub kind: TableMarkKind,
}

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
    /// Copy `text` (and optional rich `markdown`); `latest` (Enter) then follows the transcript's
    /// tail when the copy is confirmed.
    Copy {
        text: String,
        markdown: Option<String>,
        latest: bool,
    },
    /// The mode ended (already cleaned): back to reading.
    Leave,
    /// `/`: begin Find; the caret and the mark stay held.
    Find,
    /// `n` (older, false) / `N` (newer, true): repeat the last search accepted in select mode.
    RepeatFind(bool),
}

/// The area the page selects in, its list controller, the row count, the page height and the rows'
/// region text.
pub struct Doc<'a> {
    pub area: &'a SelectionAreaController,
    pub list: &'a ListController,
    pub rows: usize,
    pub page: usize,
    pub text: &'a dyn Fn(usize) -> String,
    /// Non-text rows before (leading separator) and after (e.g. closing `Worked for` footer) a
    /// row's selectable text.
    pub chrome: &'a dyn Fn(usize) -> (usize, usize),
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
    /// `leader v` (`pager.mark_markdown`): mark table cells (or toggle off).
    MarkTable,
    Swap,
    /// Copy; the flag: and follow the tail (Enter).
    Copy(bool),
    Escape,
    Quit,
    Find,
    /// `n` (older, false) / `N` (newer, true): handled by the page's select layer, not [`KEYS`].
    RepeatFind(bool),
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

/// Active listener waiting for an off-screen `Motion::First`/`Last` edge row to be laid out.
#[derive(Default)]
struct PendingEnd {
    generation: u64,
    listener: Option<(Rc<dyn Listenable>, VoidCallback)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VerticalDir {
    Up,
    Down,
}

#[derive(Clone, Copy)]
enum VerticalProbe {
    /// Probing `RowEnd` after `Up` landed at `(edge_row, 0)` to tell a genuine move from visual
    /// row 1 col 0 apart from a top-edge bounce out of visual row 0.
    UpRowEnd { prev: SelectionPoint },
    /// Probing `RowStart` after `Down` landed at the last cluster of `edge_row` to tell a genuine
    /// move into the last visual row apart from a bottom-edge bounce within it.
    DownRowStart { prev: SelectionPoint },
}

/// Active vertical step (`Up`/`Down`/`HalfUp`/`HalfDown`) guarded against rtwk's top/bottom
/// column-reset bounce without scanning all rows' text.
struct VerticalState {
    dir: VerticalDir,
    remaining: usize,
    prev: Option<SelectionPoint>,
    anchor: Option<SelectionPoint>,
    anchor_end: Option<SelectionPoint>,
    extend: bool,
    restore_exclusive: bool,
    edge_row: usize,
    edge_min_byte: usize,
    edge_text: String,
    probe: Option<VerticalProbe>,
}

/// Saved select state while Find was opened from select mode (`/`).
#[derive(Clone)]
struct FindReturn {
    caret: Caret,
    mark: Option<Mark>,
    table_mark: Option<TableMark>,
    table_grid: Option<TableGrid>,
    in_cell_anchor: usize,
    in_cell_active: usize,
}

/// Non-reactive internal state of [`SelectController`], encapsulated behind a single `RefCell`.
#[derive(Default)]
struct SelectInner {
    /// Byte right after the mark anchor's grapheme cluster (for backward Shift+click extension).
    anchor_end: usize,
    /// Parsed table grid for the row the caret or table mark currently sits in.
    table_grid: Option<TableGrid>,
    /// Fixed anchor and active byte offsets (in `doc.text(row)`) for `TableMarkKind::Text`.
    in_cell_anchor: usize,
    in_cell_active: usize,
    /// Preserved visual display column for `Up`/`Down` inside a wrapped table cell.
    in_cell_goal: Option<usize>,
    /// Set by `swap_ends` so the caret listener mirrors the exchanged anchor back into `mark`.
    swapped: bool,
    /// Deferred `TextStart`/`TextEnd` listener waiting for an off-screen edge row to be laid out.
    pending_end: PendingEnd,
    /// In-flight vertical motion step/probe state driven by the caret listener.
    vertical: Option<VerticalState>,
    /// Saved select state while Find was opened from select mode (`/`).
    find_return: Option<FindReturn>,
    /// Deferred target for `land()` when the target row was outside the currently built lazy window.
    pending_land: Option<Caret>,
    /// Last query accepted from Find inside select mode (for `n`/`N` and empty `/ enter`).
    last_query: String,
    /// The list controller used by the caret listener to map `SelectionPoint` back to `(row, byte)`.
    list: Option<ListController>,
    /// Whether the caret listener has been attached to the area controller.
    attached: bool,
}

#[derive(Clone)]
pub struct SelectController {
    pub caret: Rc<ValueNotifier<Caret>>,
    pub mark: Rc<ValueNotifier<Option<Mark>>>,
    /// Active keyboard table mark (`Cells` rectangle or in-cell `Text`), watched by `SelectFooter`.
    pub table_mark: Rc<ValueNotifier<Option<TableMark>>>,
    /// True when the unmarked caret sits inside a Markdown table cell, watched by `SelectFooter`.
    pub on_table: Rc<ValueNotifier<bool>>,
    /// Click multiplicity of the most recent left-button mouse selection (1 = char/drag, 2 = word,
    /// 3 = line) so entering Select mode preserves word/line units.
    pub mouse_unit: Rc<ValueNotifier<u8>>,
    /// Preserved display column for vertical arrow extension of a mouse selection across short
    /// lines (since `ListView` rehome resets rtwk's internal caret goal each frame).
    pub arrow_goal: Rc<ValueNotifier<Option<usize>>>,
    inner: Rc<RefCell<SelectInner>>,
}

impl Default for SelectController {
    fn default() -> Self {
        SelectController {
            caret: Rc::new(ValueNotifier::new(Caret::default())),
            mark: Rc::new(ValueNotifier::new(None)),
            table_mark: Rc::new(ValueNotifier::new(None)),
            on_table: Rc::new(ValueNotifier::new(false)),
            mouse_unit: Rc::new(ValueNotifier::new(1)),
            arrow_goal: Rc::new(ValueNotifier::new(None)),
            inner: Rc::new(RefCell::new(SelectInner::default())),
        }
    }
}

impl SelectController {
    /// Removes any active deferred `Motion::First`/`Last` listener on `visible_items_listenable`.
    fn cancel_pending_end(&self) {
        let removed = {
            let mut inner = self.inner.borrow_mut();
            inner.pending_end.generation = inner.pending_end.generation.wrapping_add(1);
            inner.pending_end.listener.take()
        };
        if let Some((listenable, cb)) = removed {
            listenable.remove_listener(&cb);
        }
    }

    /// Attaches a caret listener once to `area` so `caret` and `mark` mirror the area's keyboard
    /// caret and anchor.
    fn attach(&self, area: &SelectionAreaController, list: &ListController) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.list = Some(list.clone());
            if inner.attached {
                return;
            }
            inner.attached = true;
        }
        let (area_watch, inner, caret, mark, table_mark, on_table) = (
            area.clone(),
            self.inner.clone(),
            self.caret.clone(),
            self.mark.clone(),
            self.table_mark.clone(),
            self.on_table.clone(),
        );
        area.add_caret_listener(Rc::new(move || {
            let Some(caret_pt) = area_watch.caret() else {
                mark.set_value(None);
                table_mark.set_value(None);
                let mut st = inner.borrow_mut();
                st.swapped = false;
                st.vertical = None;
                st.in_cell_goal = None;
                return;
            };
            let list = inner.borrow().list.clone();
            let Some(list) = list else {
                return;
            };
            let pos = list.item_of(caret_pt);
            let active_grid = table_mark
                .value()
                .filter(|tm| tm.kind == TableMarkKind::Text)
                .and_then(|tm| Some((tm, inner.borrow().table_grid.clone()?)));
            if let Some((tm, grid)) = active_grid
                && let Some(cell) = grid.cell(tm.active_cell)
            {
                let in_bounds = pos.is_some_and(|(r, b)| {
                    r == tm.row && b >= cell.range.start && b <= cell.range.end
                });
                if in_bounds && let Some((_, b)) = pos {
                    let clamped = if cell.text.is_empty() {
                        cell.range.start
                    } else {
                        let max_start = cell.range.start + last_cluster_start(&cell.text);
                        b.clamp(cell.range.start, max_start)
                    };
                    inner.borrow_mut().in_cell_active = clamped;
                    caret.set_value(Caret {
                        row: tm.row,
                        byte: clamped,
                    });
                } else {
                    let (anchor_byte, active_byte) = {
                        let st = inner.borrow();
                        (st.in_cell_anchor, st.in_cell_active)
                    };
                    apply_in_cell_selection(
                        &area_watch,
                        &list,
                        tm.row,
                        cell,
                        anchor_byte,
                        active_byte,
                    );
                }
                return;
            }
            if let Some((row, byte)) = pos {
                caret.set_value(Caret { row, byte });
                let is_table = inner
                    .borrow()
                    .table_grid
                    .as_ref()
                    .is_some_and(|g| g.row == row && g.cell_at(byte).is_some());
                on_table.set_value(is_table);
            }
            let was_swapped = {
                let mut st = inner.borrow_mut();
                std::mem::take(&mut st.swapped)
            };
            if was_swapped && let Some(current_mark) = mark.value() {
                let anchor_pt = area_watch.anchor().unwrap_or(caret_pt);
                if let Some((row, byte)) = list.item_of(anchor_pt) {
                    mark.set_value(Some(Mark {
                        anchor: Caret { row, byte },
                        lines: current_mark.lines,
                    }));
                }
            }
            on_vertical_caret(&inner, &area_watch, &list, caret_pt, pos);
        }));
    }

    /// Starts the mode: adopts an existing selection via `enter_caret`, or places the caret at the
    /// start of the last selectable visible line (falling back to the last grapheme of the
    /// transcript when no visible line is selectable); false when nothing can be selected.
    pub fn begin(&self, doc: &Doc) -> bool {
        self.begin_with_unit(doc, 1)
    }

    /// Starts the mode, preserving the word (`unit == 2`) or line (`unit == 3`) selection unit of
    /// an adopted mouse selection.
    pub fn begin_with_unit(&self, doc: &Doc, unit: u8) -> bool {
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        self.inner.borrow_mut().vertical = None;
        let Some(last_row) = (0..doc.rows)
            .rev()
            .find(|&r| !(doc.text)(r).trim_matches('\n').is_empty())
        else {
            return false;
        };
        if doc.area.has_selection() {
            let lines = unit == 3;
            let anchor = doc
                .area
                .start()
                .and_then(|p| doc.list.item_of(p))
                .map_or_else(|| self.caret.value(), |(row, byte)| Caret { row, byte });
            let caret = doc
                .area
                .end()
                .and_then(|p| doc.list.item_of(p))
                .map_or(anchor, |(row, byte)| Caret { row, byte });
            self.caret.set_value(caret);
            self.inner.borrow_mut().anchor_end =
                next_cluster_byte(&(doc.text)(anchor.row), anchor.byte);
            self.mark.set_value(Some(Mark { anchor, lines }));
            doc.area.set_caret_selection(if lines {
                CaretSelection::Lines
            } else {
                CaretSelection::Inclusive
            });
            doc.area.enter_caret();
            return true;
        }
        let (target_row, byte, fallback_scroll) = match visible_start_caret(doc) {
            Some((row, byte)) => (row, byte, false),
            None => {
                let last_text = (doc.text)(last_row);
                let trimmed = last_text.trim_end_matches('\n');
                (last_row, last_cluster_start(trimmed), true)
            }
        };
        let (caret_byte, point) = match doc.list.selection_point(target_row, byte) {
            Some(point) => (byte, Some(point)),
            None => (0, doc.list.selection_point(target_row, 0)),
        };
        self.mark.set_value(None);
        self.caret.set_value(Caret {
            row: target_row,
            byte: caret_byte,
        });
        doc.area.set_caret_selection(CaretSelection::Exclusive);
        if let Some(point) = point {
            doc.area.set_caret(point);
        } else {
            doc.area.enter_caret();
        }
        if fallback_scroll {
            doc.list.ensure_index_visible(target_row);
        } else {
            let generation = self.inner.borrow().pending_end.generation;
            let inner_weak = Rc::downgrade(&self.inner);
            let area = doc.area.clone();
            let list = doc.list.clone();
            let mark = self.mark.clone();
            let table_mark = self.table_mark.clone();
            let listenable = list.visible_items_listenable();
            let cb: VoidCallback = Rc::new(move || {
                let removed = {
                    let Some(inner) = inner_weak.upgrade() else {
                        return;
                    };
                    let mut st = inner.borrow_mut();
                    if st.pending_end.generation != generation {
                        return;
                    }
                    st.pending_end.listener.take()
                };
                if let Some((listenable, me)) = removed {
                    listenable.remove_listener(&me);
                }
                if mark.value().is_none()
                    && table_mark.value().is_none()
                    && let Some(point) = list.selection_point(target_row, caret_byte)
                {
                    area.set_caret(point);
                }
            });
            listenable.add_listener(cb.clone());
            self.inner.borrow_mut().pending_end.listener = Some((listenable, cb));
        }
        true
    }

    /// Ends the mode: no mark, no caret on the screen, nothing selected.
    pub fn end(&self, area: &SelectionAreaController) {
        self.cancel_pending_end();
        {
            let mut inner = self.inner.borrow_mut();
            inner.pending_land = None;
            inner.vertical = None;
            inner.find_return = None;
            inner.last_query.clear();
            inner.table_grid = None;
            inner.swapped = false;
            inner.in_cell_goal = None;
        }
        self.mark.set_value(None);
        self.table_mark.set_value(None);
        self.on_table.set_value(false);
        area.clear_decorations();
        area.clear();
    }

    /// Updates the parsed Markdown table grid for the row the caret currently sits in and refreshes
    /// `on_table` so `SelectFooter` reflects whether `mark cell` is available.
    pub fn sync_row_table(&self, doc: &Doc, grid: Option<TableGrid>) {
        let cur = self.current_caret(doc);
        let is_table = grid
            .as_ref()
            .is_some_and(|g| g.row == cur.row && g.cell_at(cur.byte).is_some());
        if self.table_mark.value().is_none() {
            self.inner.borrow_mut().table_grid = grid;
        }
        self.on_table.set_value(is_table);
    }

    /// Saves the current caret and mark before opening Find from select mode, and decorates the
    /// saved caret position so it remains visibly rendered while Find highlights matches.
    pub fn enter_find(&self, doc: &Doc) {
        self.cancel_pending_end();
        let caret = self.current_caret(doc);
        let mark = self.mark.value();
        let table_mark = self.table_mark.value();
        {
            let mut inner = self.inner.borrow_mut();
            inner.pending_land = None;
            inner.vertical = None;
            let table_grid = inner.table_grid.clone();
            let in_cell_anchor = inner.in_cell_anchor;
            let in_cell_active = inner.in_cell_active;
            inner.find_return = Some(FindReturn {
                caret,
                mark,
                table_mark,
                table_grid,
                in_cell_anchor,
                in_cell_active,
            });
        }
        if let Some(start) = doc.list.selection_point(caret.row, caret.byte) {
            doc.area.set_decorations(vec![SelectionDecoration::caret(
                start.object,
                start.offset,
                Pen::new().attrs(Attrs::BOLD | Attrs::UNDERLINE | Attrs::REVERSE),
            )]);
        }
    }

    /// True while a deferred `land()` is waiting for its target row to lay out.
    pub fn needs_land(&self) -> bool {
        self.inner.borrow().pending_land.is_some()
    }

    /// Retries a deferred `land()` after the list viewport finishes laying out.
    pub fn retry_land(&self, doc: &Doc) {
        let pending = self.inner.borrow().pending_land;
        if let Some(at) = pending
            && doc
                .list
                .visible_items()
                .is_some_and(|seen| (seen.first..=seen.last).contains(&at.row))
            && let Some(point) = doc.list.selection_point(at.row, at.byte)
        {
            self.inner.borrow_mut().pending_land = None;
            self.cancel_pending_end();
            let mark = self.mark.value();
            let row_text = (doc.text)(at.row);
            let anchor_text = mark.map(|m| (doc.text)(m.anchor.row));
            apply_land(
                doc.area,
                doc.list,
                at,
                point,
                mark,
                &row_text,
                anchor_text.as_deref(),
            );
        }
    }

    /// Handles a `Shift+click` in select mode:
    /// - Under `TableMarkKind::Cells`: replaces the table cell mark with a plain selection at the
    ///   same endpoints (clearing `table_mark` and decorations).
    /// - Under `TableMarkKind::Text`: exits in-cell mode and extends from the fixed in-cell anchor.
    /// - Under a normal keyboard mark: restores the fixed inclusive anchor when extending backward.
    pub fn fix_shift_click(&self, area: &SelectionAreaController, list: &ListController) {
        if let Some(tm) = self.table_mark.value() {
            let (grid, anchor_byte) = {
                let inner = self.inner.borrow();
                (inner.table_grid.clone(), inner.in_cell_anchor)
            };
            self.table_mark.set_value(None);
            area.clear_decorations();
            if tm.kind == TableMarkKind::Cells {
                if let Some(grid) = grid
                    && let Some(a_cell) = grid.cell(tm.anchor_cell)
                    && let Some(b_cell) = grid.cell(tm.active_cell)
                {
                    let (first, last) = if a_cell.range.start <= b_cell.range.start {
                        (a_cell, b_cell)
                    } else {
                        (b_cell, a_cell)
                    };
                    if let (Some(from), Some(to)) = (
                        list.selection_point(tm.row, first.range.start),
                        list.selection_point(tm.row, last.range.end),
                    ) {
                        area.set_caret_selection(CaretSelection::Exclusive);
                        area.select_between(from, to);
                    }
                }
                return;
            }
            if tm.kind == TableMarkKind::Text
                && let Some(grid) = grid
                && let Some(cell) = grid.cell(tm.active_cell)
                && let Some(caret_pt) = area.caret()
                && let Some((row, byte)) = list.item_of(caret_pt)
            {
                let anchor = Caret {
                    row: tm.row,
                    byte: anchor_byte,
                };
                let clicked = Caret { row, byte };
                let anchor_local = anchor_byte.saturating_sub(cell.range.start);
                let anchor_end_byte =
                    cell.range.start + next_cluster_byte(&cell.text, anchor_local);
                if clicked >= anchor {
                    if let Some(from) = list.selection_point(tm.row, anchor_byte) {
                        area.select_between(from, caret_pt);
                    }
                } else if let Some(end) = list.selection_point(tm.row, anchor_end_byte) {
                    area.select_between(end, caret_pt);
                }
                return;
            }
        }
        let Some(mark) = self.mark.value() else {
            return;
        };
        let Some(caret_pt) = area.caret() else {
            return;
        };
        let Some((row, byte)) = list.item_of(caret_pt) else {
            return;
        };
        let clicked = Caret { row, byte };
        let anchor_end = self.inner.borrow().anchor_end;
        if clicked < mark.anchor
            && let Some(end) = list.selection_point(mark.anchor.row, anchor_end)
        {
            area.select_between(end, caret_pt);
        }
    }

    /// True while Find is open on behalf of select mode.
    pub fn in_find(&self) -> bool {
        self.inner.borrow().find_return.is_some()
    }

    /// Last query accepted inside select mode, if any.
    pub fn last_query(&self) -> Option<String> {
        let inner = self.inner.borrow();
        (!inner.last_query.is_empty()).then(|| inner.last_query.clone())
    }

    /// Remembers `query` for `n`/`N` and empty `/ enter` repeats in select mode.
    pub fn set_last_query(&self, query: String) {
        self.inner.borrow_mut().last_query = query;
    }

    /// Finishes Find opened from select mode by landing on `at` (keeping any saved mark).
    pub fn accept_find(&self, doc: &Doc, at: Caret) {
        doc.area.clear_decorations();
        self.table_mark.set_value(None);
        let saved = self.inner.borrow_mut().find_return.take();
        if let Some(saved) = saved {
            self.mark.set_value(saved.mark);
        }
        self.land(doc, at);
    }

    /// Cancels Find opened from select mode, restoring the saved caret, mark, and any table mark.
    pub fn cancel_find(&self, doc: &Doc) {
        doc.area.clear_decorations();
        let Some(saved) = self.inner.borrow_mut().find_return.take() else {
            return;
        };
        self.mark.set_value(saved.mark);
        {
            let mut inner = self.inner.borrow_mut();
            inner.table_grid = saved.table_grid;
            inner.in_cell_anchor = saved.in_cell_anchor;
            inner.in_cell_active = saved.in_cell_active;
        }
        if let Some(tm) = saved.table_mark {
            self.table_mark.set_value(Some(tm));
            if tm.kind == TableMarkKind::Cells {
                self.sync_table_cells(doc, tm);
            } else {
                self.sync_in_cell(doc, tm);
            }
            return;
        }
        self.table_mark.set_value(None);
        self.land(doc, saved.caret);
    }

    /// Clears the active mark while staying in keyboard mode at the current caret.
    pub fn clear_mark(&self, area: &SelectionAreaController) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.vertical = None;
            inner.in_cell_goal = None;
        }
        self.mark.set_value(None);
        self.table_mark.set_value(None);
        area.clear_decorations();
        area.set_caret_selection(CaretSelection::Exclusive);
        if let Some(at) = area.caret() {
            area.set_caret(at);
        }
    }

    /// The caret lands on `at` (Find accepted a match or `n`/`N` stepped), the mark, if any,
    /// keeps its fixed anchor. If `at.row` is outside the currently built lazy window, scrolls
    /// to it first and lands once the row is visible.
    pub fn land(&self, doc: &Doc, at: Caret) {
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        self.inner.borrow_mut().vertical = None;
        self.caret.set_value(at);
        let mark = self.mark.value();
        let row_text = (doc.text)(at.row);
        let anchor_text = mark.map(|m| (doc.text)(m.anchor.row));
        let visible = doc
            .list
            .visible_items()
            .is_some_and(|seen| (seen.first..=seen.last).contains(&at.row));
        let point = visible
            .then(|| doc.list.selection_point(at.row, at.byte))
            .flatten();
        let Some(point) = point else {
            let generation = {
                let mut inner = self.inner.borrow_mut();
                inner.pending_land = Some(at);
                inner.pending_end.generation
            };
            let inner_weak = Rc::downgrade(&self.inner);
            let area = doc.area.clone();
            let list = doc.list.clone();
            let listenable = list.visible_items_listenable();
            let cb: VoidCallback = Rc::new(move || {
                if !list
                    .visible_items()
                    .is_some_and(|seen| (seen.first..=seen.last).contains(&at.row))
                {
                    return;
                }
                let Some(point) = list.selection_point(at.row, at.byte) else {
                    return;
                };
                let removed = {
                    let Some(inner) = inner_weak.upgrade() else {
                        return;
                    };
                    let mut st = inner.borrow_mut();
                    st.pending_land = None;
                    if st.pending_end.generation != generation {
                        return;
                    }
                    st.pending_end.listener.take()
                };
                if let Some((listenable, me)) = removed {
                    listenable.remove_listener(&me);
                }
                apply_land(&area, &list, at, point, mark, &row_text, anchor_text.as_deref());
            });
            self.inner.borrow_mut().pending_end.listener = Some((listenable.clone(), cb.clone()));
            listenable.add_listener(cb);
            doc.list.ensure_index_visible(at.row);
            return;
        };
        self.inner.borrow_mut().pending_land = None;
        apply_land(
            doc.area,
            doc.list,
            at,
            point,
            mark,
            &row_text,
            anchor_text.as_deref(),
        );
    }

    /// Runs a command of [`KEYS`].
    pub fn run(&self, doc: &Doc, command: Verb) -> Step {
        self.attach(doc.area, doc.list);
        match command {
            Verb::Go(motion, extend) => self.go(doc, motion, extend),
            Verb::Copy(latest) => return self.copy(doc, latest),
            Verb::Escape if self.mark.value().is_some() || self.table_mark.value().is_some() => {
                self.clear_mark(doc.area)
            }
            Verb::Escape | Verb::Quit => {
                self.end(doc.area);
                return Step::Leave;
            }
            Verb::Find => return Step::Find,
            Verb::RepeatFind(newer) => return Step::RepeatFind(newer),
            Verb::Mark(lines) => self.marked(doc, lines),
            Verb::MarkTable => self.mark_table(doc),
            Verb::Swap => self.swap(doc),
        }
        Step::Moved
    }

    /// `leader v` (`pager.mark_markdown`): enters table cell rectangle mark on the cell under the
    /// caret, or clears it when already marking cells.
    fn mark_table(&self, doc: &Doc) {
        if let Some(tm) = self.table_mark.value()
            && tm.kind == TableMarkKind::Cells
        {
            self.clear_mark(doc.area);
            return;
        }
        let cur = self.current_caret(doc);
        let grid = self.inner.borrow().table_grid.clone();
        let Some(grid) = grid.filter(|g| g.row == cur.row) else {
            return;
        };
        let Some(cell_pos) = grid.cell_at(cur.byte) else {
            return;
        };
        {
            let mut inner = self.inner.borrow_mut();
            inner.vertical = None;
            inner.in_cell_anchor = cur.byte;
            inner.in_cell_active = cur.byte;
        }
        let tm = TableMark {
            row: cur.row,
            anchor_cell: cell_pos,
            active_cell: cell_pos,
            kind: TableMarkKind::Cells,
        };
        self.mark.set_value(Some(Mark {
            anchor: cur,
            lines: false,
        }));
        self.table_mark.set_value(Some(tm));
        self.sync_table_cells(doc, tm);
    }

    /// `v` while a table mark is active: switches `Cells` to in-cell `Text` mark, or clears `Text`.
    fn start_cell_text(&self, doc: &Doc, tm: TableMark) {
        if tm.kind == TableMarkKind::Text {
            self.clear_mark(doc.area);
            return;
        }
        let Some(grid) = self.inner.borrow().table_grid.clone() else {
            return;
        };
        let Some(cell) = grid.cell(tm.active_cell) else {
            return;
        };
        let cur = self.current_caret(doc);
        let start_byte = if cur.row == tm.row
            && !cell.range.is_empty()
            && cur.byte >= cell.range.start
            && cur.byte < cell.range.end
        {
            cur.byte
        } else {
            cell.range.start
        };
        doc.area.clear_decorations();
        let next = TableMark {
            row: tm.row,
            anchor_cell: tm.active_cell,
            active_cell: tm.active_cell,
            kind: TableMarkKind::Text,
        };
        {
            let mut inner = self.inner.borrow_mut();
            inner.in_cell_anchor = start_byte;
            inner.in_cell_active = start_byte;
            inner.in_cell_goal = None;
        }
        self.mark.set_value(Some(Mark {
            anchor: Caret {
                row: tm.row,
                byte: start_byte,
            },
            lines: false,
        }));
        self.table_mark.set_value(Some(next));
        self.sync_in_cell(doc, next);
    }

    fn sync_table_cells(&self, doc: &Doc, tm: TableMark) {
        let (grid, in_cell_anchor) = {
            let inner = self.inner.borrow();
            (inner.table_grid.clone(), inner.in_cell_anchor)
        };
        let Some(grid) = grid else {
            return;
        };
        let min_r = tm.anchor_cell.0.min(tm.active_cell.0);
        let max_r = tm.anchor_cell.0.max(tm.active_cell.0);
        let min_c = tm.anchor_cell.1.min(tm.active_cell.1);
        let max_c = tm.anchor_cell.1.max(tm.active_cell.1);
        let mut decos = Vec::new();
        for r in min_r..=max_r {
            for c in min_c..=max_c {
                if let Some(cell) = grid.cell((r, c))
                    && !cell.text.is_empty()
                    && let Some(pt) = doc.list.selection_point(tm.row, cell.range.start)
                {
                    decos.push(SelectionDecoration::new(
                        pt.object,
                        0..cell.text.len(),
                        Pen::new().attrs(Attrs::REVERSE),
                    ));
                }
            }
        }
        doc.area.set_caret_selection(CaretSelection::Exclusive);
        if let Some(active) = grid.cell(tm.active_cell) {
            let caret_byte = if tm.active_cell == tm.anchor_cell
                && !active.range.is_empty()
                && in_cell_anchor >= active.range.start
                && in_cell_anchor < active.range.end
            {
                in_cell_anchor
            } else {
                active.range.start
            };
            if let Some(pt) = doc.list.selection_point(tm.row, caret_byte) {
                doc.area.set_caret(pt);
            }
            self.caret.set_value(Caret {
                row: tm.row,
                byte: caret_byte,
            });
        }
        doc.area.set_decorations(decos);
    }

    fn sync_in_cell(&self, doc: &Doc, tm: TableMark) {
        let (grid, anchor, active) = {
            let inner = self.inner.borrow();
            (
                inner.table_grid.clone(),
                inner.in_cell_anchor,
                inner.in_cell_active,
            )
        };
        let Some(grid) = grid else {
            return;
        };
        let Some(cell) = grid.cell(tm.active_cell) else {
            return;
        };
        apply_in_cell_selection(doc.area, doc.list, tm.row, cell, anchor, active);
        self.caret.set_value(Caret {
            row: tm.row,
            byte: active,
        });
    }

    fn move_table_cells(&self, doc: &Doc, tm: TableMark, motion: Motion) {
        let Some(grid) = self.inner.borrow().table_grid.clone() else {
            return;
        };
        let (r, c) = tm.active_cell;
        let next = match motion {
            Motion::Left => c.checked_sub(1).map(|nc| (r, nc)),
            Motion::Right => (c + 1 < grid.cols).then_some((r, c + 1)),
            Motion::Up => r.checked_sub(1).map(|nr| (nr, c)),
            Motion::Down => (r + 1 < grid.cells.len()).then_some((r + 1, c)),
            _ => None,
        };
        let Some(active_cell) = next else {
            return;
        };
        let updated = TableMark { active_cell, ..tm };
        self.table_mark.set_value(Some(updated));
        self.sync_table_cells(doc, updated);
    }

    fn move_cell_text(&self, doc: &Doc, tm: TableMark, motion: Motion) {
        let (grid, active_byte, saved_goal) = {
            let inner = self.inner.borrow();
            (
                inner.table_grid.clone(),
                inner.in_cell_active,
                inner.in_cell_goal,
            )
        };
        let Some(grid) = grid else {
            return;
        };
        let Some(cell) = grid.cell(tm.active_cell) else {
            return;
        };
        if cell.text.is_empty() {
            return;
        }
        let max_start = last_cluster_start(&cell.text);
        let local = active_byte
            .saturating_sub(cell.range.start)
            .min(max_start);
        if matches!(motion, Motion::Up | Motion::Down) {
            let col_width = grid
                .col_widths
                .get(tm.active_cell.1)
                .copied()
                .unwrap_or(16)
                .max(1);
            let lines = cell_row_ranges(grid.seg, &cell.text, col_width);
            if lines.len() <= 1 {
                return;
            }
            let line_idx = lines
                .iter()
                .rposition(|&(start, _)| start <= local)
                .unwrap_or(0);
            let (l_start, _) = lines[line_idx];
            let cur_col = grid.seg.width(&cell.text[l_start..local]);
            let goal = saved_goal.unwrap_or(cur_col);
            self.inner.borrow_mut().in_cell_goal = Some(goal);
            let target_idx = if motion == Motion::Up {
                let Some(prev) = line_idx.checked_sub(1) else {
                    return;
                };
                prev
            } else if line_idx + 1 < lines.len() {
                line_idx + 1
            } else {
                return;
            };
            let (t_start, t_end) = lines[target_idx];
            let next_local =
                t_start + byte_at_display_col(&cell.text[t_start..t_end], goal, grid.seg);
            self.inner.borrow_mut().in_cell_active = cell.range.start + next_local.min(max_start);
            self.sync_in_cell(doc, tm);
            return;
        }
        self.inner.borrow_mut().in_cell_goal = None;
        if let Some(next_active) = step_cell_text(cell, active_byte, motion) {
            self.inner.borrow_mut().in_cell_active = next_active;
            self.sync_in_cell(doc, tm);
        }
    }

    /// The caret moves by `motion`, extending the mark when `extend` (starting a character mark if
    /// there is none) or while a mark is active.
    pub fn go(&self, doc: &Doc, motion: Motion, extend: bool) {
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        if let Some(tm) = self.table_mark.value() {
            match tm.kind {
                TableMarkKind::Cells => self.move_table_cells(doc, tm, motion),
                TableMarkKind::Text => self.move_cell_text(doc, tm, motion),
            }
            return;
        }
        if extend && self.mark.value().is_none() {
            let anchor = self.current_caret(doc);
            self.inner.borrow_mut().anchor_end =
                next_cluster_byte(&(doc.text)(anchor.row), anchor.byte);
            self.mark.set_value(Some(Mark {
                anchor,
                lines: false,
            }));
            doc.area.set_caret_selection(CaretSelection::Inclusive);
        }
        let active_mark = self.mark.value().is_some();
        let move_extend = extend || active_mark;
        // On a lazy-window list, jumping to the first or last row when it is outside the built
        // window first scrolls the list so that row is built, then applies `TextStart`/`TextEnd`
        // once visible (avoiding landing on an unbuilt gap whose height reports as a single row).
        if matches!(motion, Motion::First | Motion::Last)
            && let Some(target_row) = if motion == Motion::First {
                (0..doc.rows).find(|&r| !(doc.text)(r).is_empty())
            } else {
                (0..doc.rows).rev().find(|&r| !(doc.text)(r).is_empty())
            }
            && doc
                .list
                .visible_items()
                .is_some_and(|v| !v.contains(target_row))
        {
            let generation = {
                let mut inner = self.inner.borrow_mut();
                inner.vertical = None;
                inner.pending_end.generation
            };
            let cm = caret_move(motion);
            let inner_weak = Rc::downgrade(&self.inner);
            let area = doc.area.clone();
            let list = doc.list.clone();
            let anchor_caret = self.mark.value().map(|m| m.anchor);
            let listenable = list.visible_items_listenable();
            let cb: VoidCallback = Rc::new(move || {
                if !list.visible_items().is_some_and(|v| v.contains(target_row)) {
                    return;
                }
                let removed = {
                    let Some(inner) = inner_weak.upgrade() else {
                        return;
                    };
                    let mut st = inner.borrow_mut();
                    if st.pending_end.generation != generation {
                        return;
                    }
                    st.pending_end.listener.take()
                };
                if let Some((listenable, me)) = removed {
                    listenable.remove_listener(&me);
                }
                if let Some(point) = list.selection_point(target_row, 0) {
                    if move_extend
                        && let Some(anchor) = anchor_caret
                            .and_then(|a| list.selection_point(a.row, a.byte))
                            .or_else(|| area.anchor())
                    {
                        area.select_between(anchor, point);
                        if cm == CaretMove::TextEnd {
                            area.move_caret(CaretMove::TextEnd, true);
                        }
                    } else {
                        area.set_caret(point);
                        if !active_mark {
                            area.set_caret_selection(CaretSelection::Inclusive);
                        }
                        if cm == CaretMove::TextEnd {
                            area.move_caret(CaretMove::TextEnd, false);
                        }
                        if !active_mark {
                            area.set_caret_selection(CaretSelection::Exclusive);
                        }
                    }
                }
            });
            self.inner.borrow_mut().pending_end.listener = Some((listenable.clone(), cb.clone()));
            listenable.add_listener(cb);
            doc.list.ensure_index_visible(target_row);
            return;
        }
        // `CaretMove::Up` at the first visual row jumps to byte 0 and `Down` at the last visual
        // row jumps to the end of the text; drive vertical motions through `move_caret` with an
        // O(1) edge check and visual-row bounce guard instead of scanning all rows' text.
        if matches!(
            motion,
            Motion::Up
                | Motion::Down
                | Motion::HalfUp
                | Motion::HalfDown
                | Motion::PageUp
                | Motion::PageDown
        ) {
            self.go_vertical(doc, motion, move_extend, active_mark);
            return;
        }
        self.inner.borrow_mut().vertical = None;
        // While unmarked the settled shape is `Exclusive` (nothing selected), but vim motions
        // settle on clusters (never past a line's last cluster, and `$` on the last cluster rather
        // than the hard break). Toggle the shape around the move in the same queue.
        if !active_mark {
            let step_shape = if motion == Motion::LineEnd {
                CaretSelection::Lines
            } else {
                CaretSelection::Inclusive
            };
            doc.area.set_caret_selection(step_shape);
        }
        doc.area.move_caret(caret_move(motion), move_extend);
        if !active_mark {
            doc.area.set_caret_selection(CaretSelection::Exclusive);
        }
    }

    fn go_vertical(&self, doc: &Doc, motion: Motion, move_extend: bool, active_mark: bool) {
        let dir = match motion {
            Motion::Up | Motion::HalfUp | Motion::PageUp => VerticalDir::Up,
            Motion::Down | Motion::HalfDown | Motion::PageDown => VerticalDir::Down,
            _ => return,
        };
        let steps = match motion {
            Motion::PageUp | Motion::PageDown => doc.page.saturating_sub(1).max(1),
            Motion::HalfUp | Motion::HalfDown => doc.page.div_ceil(2).max(1),
            _ => 1,
        };
        if let Some(state) = self.inner.borrow_mut().vertical.as_mut()
            && state.dir == dir
            && state.extend == move_extend
            && state.restore_exclusive == !active_mark
            && state.probe.is_none()
        {
            state.remaining = state.remaining.saturating_add(steps);
            return;
        }
        let edge = match dir {
            VerticalDir::Up => (0..doc.rows).find_map(|r| {
                let text = (doc.text)(r);
                (!text.is_empty()).then_some((r, 0, text))
            }),
            VerticalDir::Down => (0..doc.rows).rev().find_map(|r| {
                let text = (doc.text)(r);
                (!text.is_empty()).then(|| (r, last_cluster_start(&text), text))
            }),
        };
        let Some((edge_row, edge_min_byte, edge_text)) = edge else {
            return;
        };
        let cur = self.current_caret(doc);
        let already_at_edge = match dir {
            VerticalDir::Up => cur.row == edge_row && cur.byte == 0,
            VerticalDir::Down => cur.row == edge_row && cur.byte >= edge_min_byte,
        };
        if already_at_edge {
            self.inner.borrow_mut().vertical = None;
            return;
        }
        let anchor = doc.area.anchor();
        let anchor_end = if active_mark {
            let a = self.current_anchor(doc);
            let next = if a.row == edge_row {
                next_cluster_byte(&edge_text, a.byte)
            } else {
                let a_text = (doc.text)(a.row);
                next_cluster_byte(&a_text, a.byte)
            };
            doc.list.selection_point(a.row, next)
        } else {
            None
        };
        self.inner.borrow_mut().vertical = Some(VerticalState {
            dir,
            remaining: steps,
            prev: doc.area.caret(),
            anchor,
            anchor_end,
            extend: move_extend,
            restore_exclusive: !active_mark,
            edge_row,
            edge_min_byte,
            edge_text,
            probe: None,
        });
        let cm = match dir {
            VerticalDir::Up => CaretMove::Up,
            VerticalDir::Down => CaretMove::Down,
        };
        queue_step(doc.area, cm, move_extend, !active_mark);
    }

    /// The marked text goes to the clipboard; `latest` (Enter) then follows the tail. With nothing
    /// marked Enter ends the mode and the others do nothing.
    fn copy(&self, doc: &Doc, latest: bool) -> Step {
        if let Some(tm) = self.table_mark.value()
            && let Some(grid) = self.inner.borrow().table_grid.clone()
        {
            match tm.kind {
                TableMarkKind::Cells => {
                    let text = format_table_rectangle(&grid, tm.anchor_cell, tm.active_cell);
                    if text.is_empty() {
                        return if latest {
                            self.end(doc.area);
                            Step::Leave
                        } else {
                            Step::Moved
                        };
                    }
                    return Step::Copy {
                        text,
                        markdown: None,
                        latest,
                    };
                }
                TableMarkKind::Text => {
                    if let Some(cell) = grid.cell(tm.active_cell) {
                        let (in_anchor, in_active) = {
                            let inner = self.inner.borrow();
                            (inner.in_cell_anchor, inner.in_cell_active)
                        };
                        let a = in_anchor.saturating_sub(cell.range.start);
                        let b = in_active.saturating_sub(cell.range.start);
                        let start = a.min(b).min(cell.text.len());
                        let end = next_cluster_byte(&cell.text, a.max(b)).min(cell.text.len());
                        let text = cell.text[start..end].to_owned();
                        if !text.is_empty() {
                            let mut cloned = cell.node.clone();
                            cloned.copy.table = false;
                            let markdown = markdown_copy::selection(&[markdown_copy::Selected {
                                node: &cloned,
                                range: (start, end),
                            }])
                            .filter(|s| *s != text);
                            return Step::Copy {
                                text,
                                markdown,
                                latest,
                            };
                        }
                    }
                }
            }
        }
        let text = doc.area.text();
        match (text.is_empty(), latest) {
            (true, true) => {
                self.end(doc.area);
                Step::Leave
            }
            (true, false) => Step::Moved,
            _ => Step::Copy {
                text,
                markdown: None,
                latest,
            },
        }
    }

    /// `v` / `V`: marks from the caret; the same again clears it; the other kind changes the kind.
    fn marked(&self, doc: &Doc, lines: bool) {
        self.inner.borrow_mut().vertical = None;
        if !lines && let Some(tm) = self.table_mark.value() {
            self.start_cell_text(doc, tm);
            return;
        }
        if self.table_mark.value().is_some() {
            self.table_mark.set_value(None);
            doc.area.clear_decorations();
        }
        match self.mark.value().map(|m| m.lines) {
            Some(same) if same == lines => self.clear_mark(doc.area),
            Some(_) => {
                let anchor = self.current_anchor(doc);
                self.inner.borrow_mut().anchor_end =
                    next_cluster_byte(&(doc.text)(anchor.row), anchor.byte);
                self.mark.set_value(Some(Mark { anchor, lines }));
                doc.area.set_caret_selection(if lines {
                    CaretSelection::Lines
                } else {
                    CaretSelection::Inclusive
                });
            }
            None => {
                let anchor = self.current_caret(doc);
                self.inner.borrow_mut().anchor_end =
                    next_cluster_byte(&(doc.text)(anchor.row), anchor.byte);
                self.mark.set_value(Some(Mark { anchor, lines }));
                if lines {
                    // Anchor the line selection at line start so lazy-region `rehomed` sees
                    // `anchor == selected.first()` when extending downward.
                    doc.area.move_caret(CaretMove::LineStart, false);
                    doc.area.set_caret_selection(CaretSelection::Lines);
                } else {
                    doc.area.set_caret_selection(CaretSelection::Inclusive);
                }
            }
        }
    }

    /// `o`: the caret and the mark's fixed end change places.
    fn swap(&self, doc: &Doc) {
        self.inner.borrow_mut().vertical = None;
        if let Some(tm) = self.table_mark.value() {
            match tm.kind {
                TableMarkKind::Cells => {
                    let swapped = TableMark {
                        anchor_cell: tm.active_cell,
                        active_cell: tm.anchor_cell,
                        ..tm
                    };
                    self.table_mark.set_value(Some(swapped));
                    self.sync_table_cells(doc, swapped);
                }
                TableMarkKind::Text => {
                    {
                        let inner = &mut *self.inner.borrow_mut();
                        std::mem::swap(&mut inner.in_cell_anchor, &mut inner.in_cell_active);
                        inner.in_cell_goal = None;
                    }
                    self.sync_in_cell(doc, tm);
                }
            }
            return;
        }
        if self.mark.value().is_none() {
            return;
        }
        self.inner.borrow_mut().swapped = true;
        doc.area.swap_ends();
    }

    pub fn current_caret(&self, doc: &Doc) -> Caret {
        doc.area
            .caret()
            .and_then(|p| doc.list.item_of(p))
            .map_or_else(|| self.caret.value(), |(row, byte)| Caret { row, byte })
    }

    fn current_anchor(&self, doc: &Doc) -> Caret {
        doc.area
            .anchor()
            .and_then(|p| doc.list.item_of(p))
            .map_or_else(
                || self.mark.value().map_or_else(|| self.caret.value(), |m| m.anchor),
                |(row, byte)| Caret { row, byte },
            )
    }
}

fn cell_row_ranges(seg: Measure, text: &str, width: usize) -> Vec<(usize, usize)> {
    let lines = crate::widgets::measure::rows(seg, text, width);
    let mut out = Vec::with_capacity(lines.len());
    let mut cursor = 0usize;
    for line in lines {
        if let Some(rel) = text[cursor..].find(&line) {
            let start = cursor + rel;
            let end = start + line.len();
            out.push((start, end));
            cursor = end;
        }
    }
    out
}

fn byte_at_display_col(line: &str, goal: usize, seg: Measure) -> usize {
    if line.is_empty() {
        return 0;
    }
    let buf = TextBuffer::new(line);
    let mut offset = 0usize;
    let mut col = 0usize;
    let max_start = last_cluster_start(line);
    while offset < line.len() {
        if col >= goal {
            return offset.min(max_start);
        }
        let next = buf.character_end_after(offset);
        if next <= offset {
            break;
        }
        let cw = seg.width(&line[offset..next]);
        if col + cw > goal {
            return offset.min(max_start);
        }
        col += cw;
        offset = next;
    }
    max_start
}

fn step_cell_text(cell: &TableCellInfo, active_byte: usize, motion: Motion) -> Option<usize> {
    if cell.text.is_empty() {
        return None;
    }
    let max_start = last_cluster_start(&cell.text);
    let local = active_byte
        .saturating_sub(cell.range.start)
        .min(max_start);
    let buf = TextBuffer::new(&cell.text);
    let next_local = match motion {
        Motion::Left => Some(buf.character_start_before(local)),
        Motion::Right => {
            let end = buf.character_end_after(local);
            Some(if end >= cell.text.len() { max_start } else { end })
        }
        Motion::LineStart => Some(0),
        Motion::LineEnd => Some(max_start),
        Motion::Word | Motion::WordBack | Motion::WordEnd => {
            let words = selectable_words(&cell.text);
            match motion {
                Motion::Word => words
                    .iter()
                    .map(|&(start, _)| start)
                    .find(|&start| start > local),
                Motion::WordBack => words
                    .iter()
                    .map(|&(start, _)| start)
                    .rev()
                    .find(|&start| start < local),
                Motion::WordEnd => words
                    .iter()
                    .filter_map(|&(start, word)| {
                        let end = start + last_cluster_start(word);
                        (end > local).then_some(end)
                    })
                    .next(),
                _ => None,
            }
        }
        _ => None,
    }?;
    Some(cell.range.start + next_local.min(max_start))
}

fn apply_in_cell_selection(
    area: &SelectionAreaController,
    list: &ListController,
    row: usize,
    cell: &TableCellInfo,
    anchor_byte: usize,
    active_byte: usize,
) {
    let Some(anchor_pt) = list.selection_point(row, anchor_byte) else {
        return;
    };
    let Some(active_pt) = list.selection_point(row, active_byte) else {
        return;
    };
    area.set_caret_selection(CaretSelection::Inclusive);
    if anchor_byte == active_byte {
        area.set_caret(active_pt);
    } else if anchor_byte < active_byte {
        let local = active_byte.saturating_sub(cell.range.start);
        let end_byte = cell.range.start + next_cluster_byte(&cell.text, local);
        let end_pt = list.selection_point(row, end_byte).unwrap_or(active_pt);
        area.select_between(anchor_pt, end_pt);
    } else {
        let local = anchor_byte.saturating_sub(cell.range.start);
        let end_byte = cell.range.start + next_cluster_byte(&cell.text, local);
        let end_pt = list.selection_point(row, end_byte).unwrap_or(anchor_pt);
        area.select_between(end_pt, active_pt);
    }
}

/// Formats a table cell rectangle for `y` copy: single cell copies plain text; multi-cell copies
/// a Markdown pipe table (with blank header row when the header is not selected).
fn format_table_rectangle(
    grid: &TableGrid,
    anchor: (usize, usize),
    active: (usize, usize),
) -> String {
    if anchor == active {
        return grid
            .cell(anchor)
            .map(|c| c.text.clone())
            .unwrap_or_default();
    }
    let min_r = anchor.0.min(active.0);
    let max_r = anchor.0.max(active.0);
    let min_c = anchor.1.min(active.1);
    let max_c = anchor.1.max(active.1);
    let col_count = max_c - min_c + 1;
    let cell_str = |r: usize, c: usize| -> String {
        grid.cell((r, c))
            .map(|cell| cell.text.replace('|', "\\|"))
            .unwrap_or_default()
    };
    let join_row = |cells: Vec<String>| -> String { format!("| {} |", cells.join(" | ")) };
    let mut lines = Vec::new();
    if min_r == 0 {
        lines.push(join_row((min_c..=max_c).map(|c| cell_str(0, c)).collect()));
    } else {
        lines.push(join_row(vec![String::new(); col_count]));
    }
    lines.push(format!("|{}|", vec!["---"; col_count].join("|")));
    let body_start = min_r.max(1);
    if max_r >= body_start {
        for r in body_start..=max_r {
            lines.push(join_row((min_c..=max_c).map(|c| cell_str(r, c)).collect()));
        }
    }
    lines.join("\n")
}

/// Alphanumeric word spans in `text` (matching oracle `selectable_words` on unescaped cell text).
fn selectable_words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let is_word = ch.is_alphanumeric() || ch == '_';
        match (start, is_word) {
            (None, true) => start = Some(idx),
            (Some(s), false) => {
                out.push((s, &text[s..idx]));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

fn apply_land(
    area: &SelectionAreaController,
    list: &ListController,
    at: Caret,
    point: SelectionPoint,
    mark: Option<Mark>,
    row_text: &str,
    anchor_text: Option<&str>,
) {
    if let Some(mark) = mark
        && let Some(anchor) = list.selection_point(mark.anchor.row, mark.anchor.byte)
    {
        let shape = if mark.lines {
            CaretSelection::Lines
        } else {
            CaretSelection::Inclusive
        };
        area.set_caret_selection(shape);
        if anchor == point {
            area.set_caret(point);
        } else if mark.anchor < at {
            let end = list
                .selection_point(at.row, next_cluster_byte(row_text, at.byte))
                .unwrap_or(point);
            area.select_between(anchor, end);
        } else {
            let end = anchor_text
                .and_then(|text| {
                    list.selection_point(mark.anchor.row, next_cluster_byte(text, mark.anchor.byte))
                })
                .unwrap_or(anchor);
            area.select_between(end, point);
        }
    } else {
        area.set_caret_selection(CaretSelection::Exclusive);
        area.set_caret(point);
    }
}

fn queue_step(
    area: &SelectionAreaController,
    motion: CaretMove,
    extend: bool,
    restore_exclusive: bool,
) {
    if restore_exclusive {
        area.set_caret_selection(CaretSelection::Inclusive);
    }
    area.move_caret(motion, extend);
    if restore_exclusive {
        area.set_caret_selection(CaretSelection::Exclusive);
    }
}

fn visible_start_caret(doc: &Doc) -> Option<(usize, usize)> {
    let seen = doc.list.visible_items()?;
    let last = seen.last.min(doc.rows.saturating_sub(1));
    let first = seen.first.min(last);
    for row in (first..=last).rev() {
        let text = (doc.text)(row);
        if text.is_empty() {
            continue;
        }
        let mut lines = Vec::new();
        let mut offset = 0usize;
        for part in text.split('\n') {
            lines.push((offset, part));
            offset += part.len() + 1;
        }
        let (lead, tail) = (doc.chrome)(row);
        let skip_above = if row == seen.first {
            usize::try_from(seen.first_rows_above)
                .unwrap_or(0)
                .saturating_sub(lead)
        } else {
            0
        };
        let end = if row == seen.last {
            if seen.first == seen.last {
                let above = usize::try_from(seen.first_rows_above).unwrap_or(0);
                above
                    .saturating_add(doc.page)
                    .saturating_sub(lead)
                    .min(lines.len())
            } else {
                let below = usize::try_from(seen.last_rows_below)
                    .unwrap_or(0)
                    .saturating_sub(tail);
                lines.len().saturating_sub(below)
            }
        } else {
            lines.len()
        };
        if skip_above >= end {
            continue;
        }
        if let Some(&(byte, _)) = lines[skip_above..end]
            .iter()
            .rev()
            .find(|(_, line)| !line.is_empty())
        {
            return Some((row, byte));
        }
    }
    None
}

fn on_vertical_caret(
    inner: &RefCell<SelectInner>,
    area: &SelectionAreaController,
    list: &ListController,
    now: SelectionPoint,
    now_pos: Option<(usize, usize)>,
) {
    enum Action {
        None,
        Step {
            motion: CaretMove,
            extend: bool,
            restore_exclusive: bool,
        },
        Restore {
            prev: SelectionPoint,
            anchor: Option<SelectionPoint>,
            anchor_end: Option<SelectionPoint>,
            active_mark: bool,
            edge_text: String,
        },
    }
    let action = {
        let mut st = inner.borrow_mut();
        let slot = &mut st.vertical;
        let Some(state) = slot.as_mut() else {
            return;
        };
        match state.probe.take() {
            Some(VerticalProbe::UpRowEnd { prev }) => {
                let action = if prev.offset <= now.offset {
                    if now == prev {
                        Action::None
                    } else {
                        Action::Restore {
                            prev,
                            anchor: state.anchor,
                            anchor_end: state.anchor_end,
                            active_mark: !state.restore_exclusive,
                            edge_text: std::mem::take(&mut state.edge_text),
                        }
                    }
                } else {
                    Action::Step {
                        motion: CaretMove::RowStart,
                        extend: state.extend,
                        restore_exclusive: state.restore_exclusive,
                    }
                };
                *slot = None;
                action
            }
            Some(VerticalProbe::DownRowStart { prev }) => {
                let action = if now.offset <= prev.offset {
                    if now == prev {
                        Action::None
                    } else {
                        Action::Restore {
                            prev,
                            anchor: state.anchor,
                            anchor_end: state.anchor_end,
                            active_mark: !state.restore_exclusive,
                            edge_text: std::mem::take(&mut state.edge_text),
                        }
                    }
                } else {
                    Action::Step {
                        motion: CaretMove::RowEnd,
                        extend: state.extend,
                        restore_exclusive: state.restore_exclusive,
                    }
                };
                *slot = None;
                action
            }
            None => {
                let prev = state.prev;
                let up_bounce_candidate = state.dir == VerticalDir::Up
                    && now_pos == Some((state.edge_row, 0))
                    && prev.is_some_and(|p| p.object == now.object && p.offset > 0);
                if up_bounce_candidate && let Some(prev) = prev {
                    state.probe = Some(VerticalProbe::UpRowEnd { prev });
                    Action::Step {
                        motion: CaretMove::RowEnd,
                        extend: state.extend,
                        restore_exclusive: state.restore_exclusive,
                    }
                } else {
                    let down_bounce_candidate = state.dir == VerticalDir::Down
                        && now_pos
                            .is_some_and(|(r, b)| r == state.edge_row && b >= state.edge_min_byte)
                        && prev.is_some_and(|p| p.object == now.object && now.offset > p.offset);
                    if down_bounce_candidate && let Some(prev) = prev {
                        state.probe = Some(VerticalProbe::DownRowStart { prev });
                        Action::Step {
                            motion: CaretMove::RowStart,
                            extend: state.extend,
                            restore_exclusive: state.restore_exclusive,
                        }
                    } else {
                        state.remaining = state.remaining.saturating_sub(1);
                        state.prev = Some(now);
                        let at_limit = match state.dir {
                            VerticalDir::Up => now_pos == Some((state.edge_row, 0)),
                            VerticalDir::Down => now_pos.is_some_and(|(r, b)| {
                                r == state.edge_row && b >= state.edge_min_byte
                            }),
                        };
                        if state.remaining > 0 && !at_limit {
                            let motion = match state.dir {
                                VerticalDir::Up => CaretMove::Up,
                                VerticalDir::Down => CaretMove::Down,
                            };
                            Action::Step {
                                motion,
                                extend: state.extend,
                                restore_exclusive: state.restore_exclusive,
                            }
                        } else {
                            *slot = None;
                            Action::None
                        }
                    }
                }
            }
        }
    };
    match action {
        Action::None => {}
        Action::Step {
            motion,
            extend,
            restore_exclusive,
        } => queue_step(area, motion, extend, restore_exclusive),
        Action::Restore {
            prev,
            anchor,
            anchor_end,
            active_mark,
            edge_text,
        } => restore_caret(
            area,
            list,
            prev,
            anchor,
            anchor_end,
            active_mark,
            &edge_text,
        ),
    }
}

fn restore_caret(
    area: &SelectionAreaController,
    list: &ListController,
    prev: SelectionPoint,
    anchor: Option<SelectionPoint>,
    anchor_end: Option<SelectionPoint>,
    active_mark: bool,
    edge_text: &str,
) {
    if !active_mark {
        area.set_caret(prev);
        return;
    }
    let Some(anchor) = anchor else {
        area.set_caret(prev);
        return;
    };
    if anchor == prev {
        area.set_caret(prev);
        return;
    }
    let (Some(a_pos), Some(p_pos)) = (list.item_of(anchor), list.item_of(prev)) else {
        area.set_caret(prev);
        return;
    };
    if a_pos < p_pos {
        let prev_end = list
            .selection_point(p_pos.0, next_cluster_byte(edge_text, p_pos.1))
            .unwrap_or(prev);
        area.select_between(anchor, prev_end);
    } else {
        area.select_between(anchor_end.unwrap_or(anchor), prev);
    }
}

/// Start byte of the last grapheme cluster of `text` (or `text.len()` after a trailing line break,
/// matching `SelectionArea`'s settled `TextEnd` offset).
fn last_cluster_start(text: &str) -> usize {
    if text.is_empty() || text.ends_with('\n') || text.ends_with('\r') {
        text.len()
    } else {
        TextBuffer::new(text).character_start_before(text.len())
    }
}

/// End byte of the grapheme cluster at `byte` in `text`.
fn next_cluster_byte(text: &str, byte: usize) -> usize {
    if byte >= text.len() {
        text.len()
    } else {
        TextBuffer::new(text).character_end_after(byte)
    }
}

fn caret_move(motion: Motion) -> CaretMove {
    match motion {
        Motion::Left => CaretMove::Left,
        Motion::Right => CaretMove::Right,
        Motion::Up => CaretMove::Up,
        Motion::Down => CaretMove::Down,
        Motion::PageUp => CaretMove::PageUp,
        Motion::PageDown => CaretMove::PageDown,
        Motion::First => CaretMove::TextStart,
        Motion::Last => CaretMove::TextEnd,
        Motion::LineStart => CaretMove::LineStart,
        Motion::LineEnd => CaretMove::LineEnd,
        Motion::Word => CaretMove::WordStartAfter,
        Motion::WordBack => CaretMove::WordStartBefore,
        Motion::WordEnd => CaretMove::WordEnd,
        Motion::HalfUp => CaretMove::Up,
        Motion::HalfDown => CaretMove::Down,
    }
}
