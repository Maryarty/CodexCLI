//! Select mode (`leader [`): `SelectionArea`'s keyboard mode driven by the mode's vim and arrow
//! keys. The area owns the caret, anchor, goal column, caret decoration, scroll reveal and
//! selection range (`CaretMove`, `CaretSelection`, `move_caret`, `swap_ends`, `enter_caret`,
//! `set_caret`); this controller maps [`KEYS`] verbs onto the area controller and mirrors the
//! mark/caret state for the footer and callers through `add_caret_listener`.

use std::cell::{Cell, RefCell};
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
    /// Copy `text`; `latest` (Enter) then follows the transcript's tail when the copy is confirmed.
    Copy { text: String, latest: bool },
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

#[derive(Clone)]
pub struct SelectController {
    pub caret: Rc<ValueNotifier<Caret>>,
    pub mark: Rc<ValueNotifier<Option<Mark>>>,
    /// Active keyboard table mark (`Cells` rectangle or in-cell `Text`), watched by `SelectFooter`.
    pub table_mark: Rc<ValueNotifier<Option<TableMark>>>,
    /// True when the unmarked caret sits inside a Markdown table cell, watched by `SelectFooter`.
    pub on_table: Rc<ValueNotifier<bool>>,
    /// True after a leader prefix (`ctrl+x`) was pressed in select mode awaiting `v` (`MarkTable`).
    pub leader_pending: Rc<Cell<bool>>,
    /// Current mark mode: `None` unmarked, `Some(false)` inclusive (`v`), `Some(true)` lines (`V`).
    marked: Rc<Cell<Option<bool>>>,
    /// Byte right after the mark anchor's grapheme cluster (for backward Shift+click extension).
    anchor_end: Rc<Cell<usize>>,
    /// Parsed table grid for the row the caret or table mark currently sits in.
    table_grid: Rc<RefCell<Option<TableGrid>>>,
    /// Fixed anchor and active byte offsets (in `doc.text(row)`) for `TableMarkKind::Text`.
    in_cell_anchor: Rc<Cell<usize>>,
    in_cell_active: Rc<Cell<usize>>,
    /// Preserved visual display column for `Up`/`Down` inside a wrapped table cell.
    in_cell_goal: Rc<Cell<Option<usize>>>,
    /// Rich Markdown payload for the most recent in-cell `Copy` step, consumed by `reading.rs`.
    copy_markdown: Rc<RefCell<Option<String>>>,
    /// Set by `swap_ends` so the caret listener mirrors the exchanged anchor back into `mark`.
    swapped: Rc<Cell<bool>>,
    /// Deferred `TextStart`/`TextEnd` listener waiting for an off-screen edge row to be laid out.
    pending_end: Rc<RefCell<PendingEnd>>,
    /// In-flight vertical motion step/probe state driven by the caret listener.
    vertical: Rc<RefCell<Option<VerticalState>>>,
    /// Saved select state while Find was opened from select mode (`/`).
    find_return: Rc<RefCell<Option<FindReturn>>>,
    /// Deferred target for `land()` when the target row was outside the currently built lazy window.
    pending_land: Rc<Cell<Option<Caret>>>,
    /// Last query accepted from Find inside select mode (for `n`/`N` and empty `/ enter`).
    last_query: Rc<RefCell<String>>,
    /// The list controller used by the caret listener to map `SelectionPoint` back to `(row, byte)`.
    list: Rc<RefCell<Option<ListController>>>,
    /// Whether the caret listener has been attached to the area controller.
    attached: Rc<Cell<bool>>,
}

impl Default for SelectController {
    fn default() -> Self {
        SelectController {
            caret: Rc::new(ValueNotifier::new(Caret::default())),
            mark: Rc::new(ValueNotifier::new(None)),
            table_mark: Rc::new(ValueNotifier::new(None)),
            on_table: Rc::new(ValueNotifier::new(false)),
            leader_pending: Rc::new(Cell::new(false)),
            marked: Rc::new(Cell::new(None)),
            anchor_end: Rc::new(Cell::new(0)),
            table_grid: Rc::new(RefCell::new(None)),
            in_cell_anchor: Rc::new(Cell::new(0)),
            in_cell_active: Rc::new(Cell::new(0)),
            in_cell_goal: Rc::new(Cell::new(None)),
            copy_markdown: Rc::new(RefCell::new(None)),
            swapped: Rc::new(Cell::new(false)),
            pending_end: Rc::new(RefCell::new(PendingEnd::default())),
            vertical: Rc::new(RefCell::new(None)),
            find_return: Rc::new(RefCell::new(None)),
            pending_land: Rc::new(Cell::new(None)),
            last_query: Rc::new(RefCell::new(String::new())),
            list: Rc::new(RefCell::new(None)),
            attached: Rc::new(Cell::new(false)),
        }
    }
}

impl SelectController {
    /// Removes any active deferred `Motion::First`/`Last` listener on `visible_items_listenable`.
    fn cancel_pending_end(&self) {
        let removed = {
            let mut pending = self.pending_end.borrow_mut();
            pending.generation = pending.generation.wrapping_add(1);
            pending.listener.take()
        };
        if let Some((listenable, cb)) = removed {
            listenable.remove_listener(&cb);
        }
    }

    /// Attaches a caret listener once to `area` so `caret` and `mark` mirror the area's keyboard
    /// caret and anchor.
    fn attach(&self, area: &SelectionAreaController, list: &ListController) {
        *self.list.borrow_mut() = Some(list.clone());
        if self.attached.replace(true) {
            return;
        }
        let (
            area_watch,
            list_ref,
            caret,
            mark,
            marked,
            swapped,
            vertical,
            table_mark,
            table_grid,
            in_cell_anchor,
            in_cell_active,
            on_table,
        ) = (
            area.clone(),
            self.list.clone(),
            self.caret.clone(),
            self.mark.clone(),
            self.marked.clone(),
            self.swapped.clone(),
            self.vertical.clone(),
            self.table_mark.clone(),
            self.table_grid.clone(),
            self.in_cell_anchor.clone(),
            self.in_cell_active.clone(),
            self.on_table.clone(),
        );
        area.add_caret_listener(Rc::new(move || {
            let Some(caret_pt) = area_watch.caret() else {
                marked.set(None);
                mark.set_value(None);
                table_mark.set_value(None);
                swapped.set(false);
                *vertical.borrow_mut() = None;
                return;
            };
            let list = list_ref.borrow().clone();
            let Some(list) = list else {
                return;
            };
            let pos = list.item_of(caret_pt);
            if let Some(tm) = table_mark.value()
                && tm.kind == TableMarkKind::Text
                && let Some(grid) = table_grid.borrow().clone()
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
                    in_cell_active.set(clamped);
                    caret.set_value(Caret {
                        row: tm.row,
                        byte: clamped,
                    });
                } else {
                    apply_in_cell_selection(
                        &area_watch,
                        &list,
                        tm.row,
                        cell,
                        in_cell_anchor.get(),
                        in_cell_active.get(),
                    );
                }
                return;
            }
            if let Some((row, byte)) = pos {
                caret.set_value(Caret { row, byte });
                let is_table = table_grid
                    .borrow()
                    .as_ref()
                    .is_some_and(|g| g.row == row && g.cell_at(byte).is_some());
                on_table.set_value(is_table);
            }
            if swapped.replace(false)
                && let Some(lines) = marked.get()
            {
                let anchor_pt = area_watch.anchor().unwrap_or(caret_pt);
                if let Some((row, byte)) = list.item_of(anchor_pt) {
                    mark.set_value(Some(Mark {
                        anchor: Caret { row, byte },
                        lines,
                    }));
                }
            }
            on_vertical_caret(&vertical, &area_watch, &list, caret_pt, pos);
        }));
    }

    /// Starts the mode: adopts an existing selection via `enter_caret`, or places the caret at the
    /// start of the last line of the thread; false when nothing in it can be selected.
    pub fn begin(&self, doc: &Doc) -> bool {
        self.begin_with_unit(doc, 1)
    }

    /// Starts the mode, preserving the word (`unit == 2`) or line (`unit == 3`) selection unit of
    /// an adopted mouse selection.
    pub fn begin_with_unit(&self, doc: &Doc, unit: u8) -> bool {
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        *self.vertical.borrow_mut() = None;
        let Some(last_row) = (0..doc.rows).rev().find(|&r| !(doc.text)(r).is_empty()) else {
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
            self.marked.set(Some(lines));
            self.caret.set_value(caret);
            self.anchor_end
                .set(next_cluster_byte(&(doc.text)(anchor.row), anchor.byte));
            self.mark.set_value(Some(Mark { anchor, lines }));
            doc.area.set_caret_selection(if lines {
                CaretSelection::Lines
            } else {
                CaretSelection::Inclusive
            });
            doc.area.enter_caret();
            return true;
        }
        let last_text = (doc.text)(last_row);
        let byte = last_text
            .trim_end_matches('\n')
            .rfind('\n')
            .map_or(0, |i| i + 1);
        let (caret_byte, point) = match doc.list.selection_point(last_row, byte) {
            Some(point) => (byte, Some(point)),
            None => (0, doc.list.selection_point(last_row, 0)),
        };
        self.marked.set(None);
        self.mark.set_value(None);
        self.caret.set_value(Caret {
            row: last_row,
            byte: caret_byte,
        });
        doc.area.set_caret_selection(CaretSelection::Exclusive);
        if let Some(point) = point {
            doc.area.set_caret(point);
        } else {
            doc.area.enter_caret();
        }
        true
    }

    /// Ends the mode: no mark, no caret on the screen, nothing selected.
    pub fn end(&self, area: &SelectionAreaController) {
        self.cancel_pending_end();
        self.pending_land.set(None);
        *self.vertical.borrow_mut() = None;
        *self.find_return.borrow_mut() = None;
        self.last_query.borrow_mut().clear();
        self.leader_pending.set(false);
        self.marked.set(None);
        self.mark.set_value(None);
        self.table_mark.set_value(None);
        self.on_table.set_value(false);
        *self.table_grid.borrow_mut() = None;
        *self.copy_markdown.borrow_mut() = None;
        self.swapped.set(false);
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
            *self.table_grid.borrow_mut() = grid;
        }
        self.on_table.set_value(is_table);
    }

    /// Takes any rich Markdown payload prepared by the last in-cell `Copy` step.
    pub fn take_copy_markdown(&self) -> Option<String> {
        self.copy_markdown.borrow_mut().take()
    }

    /// Saves the current caret and mark before opening Find from select mode, and decorates the
    /// saved caret position so it remains visibly rendered while Find highlights matches.
    pub fn enter_find(&self, doc: &Doc) {
        self.cancel_pending_end();
        self.pending_land.set(None);
        self.leader_pending.set(false);
        *self.vertical.borrow_mut() = None;
        let caret = self.current_caret(doc);
        let mark = self.mark.value();
        let table_mark = self.table_mark.value();
        let table_grid = self.table_grid.borrow().clone();
        *self.find_return.borrow_mut() = Some(FindReturn {
            caret,
            mark,
            table_mark,
            table_grid,
            in_cell_anchor: self.in_cell_anchor.get(),
            in_cell_active: self.in_cell_active.get(),
        });
        if let Some(start) = doc.list.selection_point(caret.row, caret.byte) {
            let text = (doc.text)(caret.row);
            let end_byte = next_cluster_byte(&text, caret.byte);
            let end = doc
                .list
                .selection_point(caret.row, end_byte)
                .filter(|p| p.object == start.object)
                .map_or(start.offset.saturating_add(1), |p| p.offset.max(start.offset + 1));
            doc.area.set_decorations(vec![SelectionDecoration::new(
                start.object,
                start.offset..end,
                Pen::new().attrs(Attrs::BOLD | Attrs::UNDERLINE | Attrs::REVERSE),
            )]);
        }
    }

    /// True while a deferred `land()` is waiting for its target row to lay out.
    pub fn needs_land(&self) -> bool {
        self.pending_land.get().is_some()
    }

    /// Retries a deferred `land()` after the list viewport finishes laying out.
    pub fn retry_land(&self, doc: &Doc) {
        if let Some(at) = self.pending_land.get()
            && doc
                .list
                .visible_items()
                .is_some_and(|seen| (seen.first..=seen.last).contains(&at.row))
            && let Some(point) = doc.list.selection_point(at.row, at.byte)
        {
            self.pending_land.set(None);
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
            let grid = self.table_grid.borrow().clone();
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
                let anchor_byte = self.in_cell_anchor.get();
                let anchor = Caret {
                    row: tm.row,
                    byte: anchor_byte,
                };
                let clicked = Caret { row, byte };
                let anchor_local = anchor_byte.saturating_sub(cell.range.start);
                let anchor_end_byte =
                    cell.range.start + next_cluster_byte(&cell.text, anchor_local);
                let raw_end = area.end();
                let raw_start = area.start();
                area.set_caret_selection(CaretSelection::Exclusive);
                if clicked >= anchor {
                    let to = raw_end.unwrap_or(caret_pt);
                    if let Some(from) = list.selection_point(tm.row, anchor_byte) {
                        area.select_between(from, to);
                    }
                } else {
                    let to = raw_start.unwrap_or(caret_pt);
                    if let Some(end) = list.selection_point(tm.row, anchor_end_byte) {
                        area.select_between(end, to);
                    }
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
        if clicked < mark.anchor
            && let Some(end) = list.selection_point(mark.anchor.row, self.anchor_end.get())
        {
            area.select_between(end, caret_pt);
        }
    }

    /// True while Find is open on behalf of select mode.
    pub fn in_find(&self) -> bool {
        self.find_return.borrow().is_some()
    }

    /// Last query accepted inside select mode, if any.
    pub fn last_query(&self) -> Option<String> {
        let q = self.last_query.borrow();
        (!q.is_empty()).then(|| q.clone())
    }

    /// Remembers `query` for `n`/`N` and empty `/ enter` repeats in select mode.
    pub fn set_last_query(&self, query: String) {
        *self.last_query.borrow_mut() = query;
    }

    /// Finishes Find opened from select mode by landing on `at` (keeping any saved mark).
    pub fn accept_find(&self, doc: &Doc, at: Caret) {
        doc.area.clear_decorations();
        self.table_mark.set_value(None);
        if let Some(saved) = self.find_return.borrow_mut().take() {
            self.restore_mark_state(saved.mark);
        }
        self.land(doc, at);
    }

    /// Cancels Find opened from select mode, restoring the saved caret, mark, and any table mark.
    pub fn cancel_find(&self, doc: &Doc) {
        doc.area.clear_decorations();
        let Some(saved) = self.find_return.borrow_mut().take() else {
            return;
        };
        self.restore_mark_state(saved.mark);
        *self.table_grid.borrow_mut() = saved.table_grid;
        self.in_cell_anchor.set(saved.in_cell_anchor);
        self.in_cell_active.set(saved.in_cell_active);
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

    fn restore_mark_state(&self, mark: Option<Mark>) {
        self.marked.set(mark.map(|m| m.lines));
        self.mark.set_value(mark);
    }

    /// Clears the active mark while staying in keyboard mode at the current caret.
    pub fn clear_mark(&self, area: &SelectionAreaController) {
        *self.vertical.borrow_mut() = None;
        self.leader_pending.set(false);
        self.in_cell_goal.set(None);
        self.marked.set(None);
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
        *self.vertical.borrow_mut() = None;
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
            self.pending_land.set(Some(at));
            let pending_land = self.pending_land.clone();
            let generation = self.pending_end.borrow().generation;
            let pending_weak = Rc::downgrade(&self.pending_end);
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
                pending_land.set(None);
                let removed = {
                    let Some(pending) = pending_weak.upgrade() else {
                        return;
                    };
                    let mut pending = pending.borrow_mut();
                    if pending.generation != generation {
                        return;
                    }
                    pending.listener.take()
                };
                if let Some((listenable, me)) = removed {
                    listenable.remove_listener(&me);
                }
                apply_land(&area, &list, at, point, mark, &row_text, anchor_text.as_deref());
            });
            self.pending_end.borrow_mut().listener = Some((listenable.clone(), cb.clone()));
            listenable.add_listener(cb);
            doc.list.ensure_index_visible(at.row);
            return;
        };
        self.pending_land.set(None);
        apply_land(
            doc.area,
            doc.list,
            at,
            point,
            mark,
            &row_text,
            anchor_text.as_deref(),
        );
        doc.list.ensure_index_visible(at.row);
    }

    /// Runs a command of [`KEYS`].
    pub fn run(&self, doc: &Doc, command: Verb) -> Step {
        self.attach(doc.area, doc.list);
        match command {
            Verb::Go(motion, extend) => self.go(doc, motion, extend),
            Verb::Copy(latest) => return self.copy(doc, latest),
            Verb::Escape if self.marked.get().is_some() || self.table_mark.value().is_some() => {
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
        let grid = self.table_grid.borrow().clone();
        let Some(grid) = grid.filter(|g| g.row == cur.row) else {
            return;
        };
        let Some(cell_pos) = grid.cell_at(cur.byte) else {
            return;
        };
        *self.vertical.borrow_mut() = None;
        let tm = TableMark {
            row: cur.row,
            anchor_cell: cell_pos,
            active_cell: cell_pos,
            kind: TableMarkKind::Cells,
        };
        self.in_cell_anchor.set(cur.byte);
        self.in_cell_active.set(cur.byte);
        self.marked.set(Some(false));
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
        let Some(grid) = self.table_grid.borrow().clone() else {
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
        self.in_cell_anchor.set(start_byte);
        self.in_cell_active.set(start_byte);
        self.in_cell_goal.set(None);
        self.marked.set(Some(false));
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
        let Some(grid) = self.table_grid.borrow().clone() else {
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
                && self.in_cell_anchor.get() >= active.range.start
                && self.in_cell_anchor.get() < active.range.end
            {
                self.in_cell_anchor.get()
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
        let Some(grid) = self.table_grid.borrow().clone() else {
            return;
        };
        let Some(cell) = grid.cell(tm.active_cell) else {
            return;
        };
        apply_in_cell_selection(
            doc.area,
            doc.list,
            tm.row,
            cell,
            self.in_cell_anchor.get(),
            self.in_cell_active.get(),
        );
        self.caret.set_value(Caret {
            row: tm.row,
            byte: self.in_cell_active.get(),
        });
    }

    fn move_table_cells(&self, doc: &Doc, tm: TableMark, motion: Motion) {
        let Some(grid) = self.table_grid.borrow().clone() else {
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
        let Some(grid) = self.table_grid.borrow().clone() else {
            return;
        };
        let Some(cell) = grid.cell(tm.active_cell) else {
            return;
        };
        if cell.text.is_empty() {
            return;
        }
        let local = self
            .in_cell_active
            .get()
            .saturating_sub(cell.range.start)
            .min(last_cluster_start(&cell.text));
        let max_start = last_cluster_start(&cell.text);
        if matches!(motion, Motion::Up | Motion::Down) {
            let col_width = grid
                .col_widths
                .get(tm.active_cell.1)
                .copied()
                .unwrap_or(16)
                .max(1);
            let lines = wrap_cell_lines(&cell.text, col_width);
            if lines.len() <= 1 {
                return;
            }
            let line_idx = lines
                .iter()
                .rposition(|&(start, _)| start <= local)
                .unwrap_or(0);
            let (l_start, _) = lines[line_idx];
            let cur_col = display_width(&cell.text[l_start..local]);
            let goal = self.in_cell_goal.get().unwrap_or(cur_col);
            self.in_cell_goal.set(Some(goal));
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
            let next_local = t_start + byte_at_display_col(&cell.text[t_start..t_end], goal);
            self.in_cell_active
                .set(cell.range.start + next_local.min(max_start));
            self.sync_in_cell(doc, tm);
            return;
        }
        self.in_cell_goal.set(None);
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
        };
        if let Some(next_local) = next_local {
            self.in_cell_active
                .set(cell.range.start + next_local.min(max_start));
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
        if extend && self.marked.get().is_none() {
            let anchor = self.current_caret(doc);
            self.anchor_end
                .set(next_cluster_byte(&(doc.text)(anchor.row), anchor.byte));
            self.marked.set(Some(false));
            self.mark.set_value(Some(Mark {
                anchor,
                lines: false,
            }));
            doc.area.set_caret_selection(CaretSelection::Inclusive);
        }
        let active_mark = self.marked.get().is_some();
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
            *self.vertical.borrow_mut() = None;
            let cm = caret_move(motion);
            let generation = self.pending_end.borrow().generation;
            let pending_weak = Rc::downgrade(&self.pending_end);
            let area = doc.area.clone();
            let list = doc.list.clone();
            let anchor_caret = self.mark.value().map(|m| m.anchor);
            let listenable = list.visible_items_listenable();
            let cb: VoidCallback = Rc::new(move || {
                if !list.visible_items().is_some_and(|v| v.contains(target_row)) {
                    return;
                }
                let removed = {
                    let Some(pending) = pending_weak.upgrade() else {
                        return;
                    };
                    let mut pending = pending.borrow_mut();
                    if pending.generation != generation {
                        return;
                    }
                    pending.listener.take()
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
            self.pending_end.borrow_mut().listener = Some((listenable.clone(), cb.clone()));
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
        *self.vertical.borrow_mut() = None;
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
        if let Some(state) = self.vertical.borrow_mut().as_mut()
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
            *self.vertical.borrow_mut() = None;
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
        *self.vertical.borrow_mut() = Some(VerticalState {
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
        *self.copy_markdown.borrow_mut() = None;
        if let Some(tm) = self.table_mark.value()
            && let Some(grid) = self.table_grid.borrow().clone()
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
                    return Step::Copy { text, latest };
                }
                TableMarkKind::Text => {
                    if let Some(cell) = grid.cell(tm.active_cell) {
                        let a = self.in_cell_anchor.get().saturating_sub(cell.range.start);
                        let b = self.in_cell_active.get().saturating_sub(cell.range.start);
                        let start = a.min(b).min(cell.text.len());
                        let end = next_cluster_byte(&cell.text, a.max(b)).min(cell.text.len());
                        let text = cell.text[start..end].to_owned();
                        if !text.is_empty() {
                            let mut cloned = cell.node.clone();
                            cloned.copy.table = false;
                            let md = markdown_copy::selection(&[markdown_copy::Selected {
                                node: &cloned,
                                range: (start, end),
                            }])
                            .filter(|s| *s != text);
                            *self.copy_markdown.borrow_mut() = md;
                            return Step::Copy { text, latest };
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
            _ => Step::Copy { text, latest },
        }
    }

    /// `v` / `V`: marks from the caret; the same again clears it; the other kind changes the kind.
    fn marked(&self, doc: &Doc, lines: bool) {
        *self.vertical.borrow_mut() = None;
        if !lines && let Some(tm) = self.table_mark.value() {
            self.start_cell_text(doc, tm);
            return;
        }
        if self.table_mark.value().is_some() {
            self.table_mark.set_value(None);
            doc.area.clear_decorations();
        }
        match self.marked.get() {
            Some(same) if same == lines => self.clear_mark(doc.area),
            Some(_) => {
                self.marked.set(Some(lines));
                let anchor = self.current_anchor(doc);
                self.anchor_end
                    .set(next_cluster_byte(&(doc.text)(anchor.row), anchor.byte));
                self.mark.set_value(Some(Mark { anchor, lines }));
                doc.area.set_caret_selection(if lines {
                    CaretSelection::Lines
                } else {
                    CaretSelection::Inclusive
                });
            }
            None => {
                self.marked.set(Some(lines));
                let anchor = self.current_caret(doc);
                self.anchor_end
                    .set(next_cluster_byte(&(doc.text)(anchor.row), anchor.byte));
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
        *self.vertical.borrow_mut() = None;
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
                    let a = self.in_cell_anchor.get();
                    let b = self.in_cell_active.get();
                    self.in_cell_goal.set(None);
                    self.in_cell_anchor.set(b);
                    self.in_cell_active.set(a);
                    self.sync_in_cell(doc, tm);
                }
            }
            return;
        }
        if self.marked.get().is_none() {
            return;
        }
        self.swapped.set(true);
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

fn on_vertical_caret(
    vertical: &RefCell<Option<VerticalState>>,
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
        let mut slot = vertical.borrow_mut();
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

/// Terminal display width of `text` in cells.
fn display_width(text: &str) -> usize {
    rtwk::render::TextSegmenter::default().width(text)
}

/// Word-wraps `text` into visual lines `(start_byte, end_byte)` within `width` display columns.
fn wrap_cell_lines(text: &str, width: usize) -> Vec<(usize, usize)> {
    let width = width.max(1);
    let buf = TextBuffer::new(text);
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    let mut cur_w = 0usize;
    let mut last_space: Option<(usize, usize)> = None;
    let mut i = 0usize;
    while i < text.len() {
        let next = buf.character_end_after(i);
        if next <= i {
            break;
        }
        let cluster = &text[i..next];
        if cluster == "\n" {
            lines.push((line_start, i));
            i = next;
            line_start = i;
            cur_w = 0;
            last_space = None;
            continue;
        }
        let cw = display_width(cluster);
        if cur_w > 0 && cur_w + cw > width {
            if let Some((sp_start, sp_end)) = last_space.take() {
                lines.push((line_start, sp_start));
                line_start = sp_end;
                cur_w = display_width(&text[line_start..i]) + cw;
            } else {
                lines.push((line_start, i));
                line_start = i;
                cur_w = cw;
            }
        } else {
            cur_w += cw;
        }
        if cluster.chars().all(char::is_whitespace) {
            last_space = Some((i, next));
        }
        i = next;
    }
    if line_start <= text.len() {
        lines.push((line_start, text.len()));
    }
    lines
}

/// Byte offset of the grapheme in `line` at display column `goal` (clamped to the last cluster).
fn byte_at_display_col(line: &str, goal: usize) -> usize {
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
        let cw = display_width(&line[offset..next]);
        if col + cw > goal {
            return offset.min(max_start);
        }
        col += cw;
        offset = next;
    }
    max_start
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
