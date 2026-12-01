//! Select mode (`leader [`): `SelectionArea`'s keyboard mode driven by the mode's vim and arrow
//! keys. The area owns the caret, anchor, goal column, caret decoration, scroll reveal and
//! selection range (`CaretMove`, `CaretSelection`, `move_caret`, `swap_ends`, `enter_caret`,
//! `set_caret`); this controller maps [`KEYS`] verbs onto the area controller and mirrors the
//! mark/caret state for the footer and callers through `add_caret_listener`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rtwk::editing::TextBuffer;
use rtwk::foundation::{Listenable, ValueNotifier, VoidCallback};
use rtwk::gestures::{CaretMove, CaretSelection, SelectionAreaController, SelectionPoint};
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
#[derive(Clone, Copy)]
struct FindReturn {
    caret: Caret,
    mark: Option<Mark>,
}

#[derive(Clone)]
pub struct SelectController {
    pub caret: Rc<ValueNotifier<Caret>>,
    pub mark: Rc<ValueNotifier<Option<Mark>>>,
    /// Current mark mode: `None` unmarked, `Some(false)` inclusive (`v`), `Some(true)` lines (`V`).
    marked: Rc<Cell<Option<bool>>>,
    /// Set by `swap_ends` so the caret listener mirrors the exchanged anchor back into `mark`.
    swapped: Rc<Cell<bool>>,
    /// Deferred `TextStart`/`TextEnd` listener waiting for an off-screen edge row to be laid out.
    pending_end: Rc<RefCell<PendingEnd>>,
    /// In-flight vertical motion step/probe state driven by the caret listener.
    vertical: Rc<RefCell<Option<VerticalState>>>,
    /// Saved select state while Find was opened from select mode (`/`).
    find_return: Rc<Cell<Option<FindReturn>>>,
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
            marked: Rc::new(Cell::new(None)),
            swapped: Rc::new(Cell::new(false)),
            pending_end: Rc::new(RefCell::new(PendingEnd::default())),
            vertical: Rc::new(RefCell::new(None)),
            find_return: Rc::new(Cell::new(None)),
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
        let (area_watch, list_ref, caret, mark, marked, swapped, vertical) = (
            area.clone(),
            self.list.clone(),
            self.caret.clone(),
            self.mark.clone(),
            self.marked.clone(),
            self.swapped.clone(),
            self.vertical.clone(),
        );
        area.add_caret_listener(Rc::new(move || {
            let Some(caret_pt) = area_watch.caret() else {
                marked.set(None);
                mark.set_value(None);
                swapped.set(false);
                *vertical.borrow_mut() = None;
                return;
            };
            let list = list_ref.borrow().clone();
            let Some(list) = list else {
                return;
            };
            let pos = list.item_of(caret_pt);
            if let Some((row, byte)) = pos {
                caret.set_value(Caret { row, byte });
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
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        *self.vertical.borrow_mut() = None;
        let Some(last_row) = (0..doc.rows).rev().find(|&r| !(doc.text)(r).is_empty()) else {
            return false;
        };
        if doc.area.has_selection() {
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
            self.marked.set(Some(false));
            self.caret.set_value(caret);
            self.mark.set_value(Some(Mark {
                anchor,
                lines: false,
            }));
            doc.area.set_caret_selection(CaretSelection::Inclusive);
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
        *self.vertical.borrow_mut() = None;
        self.find_return.set(None);
        self.last_query.borrow_mut().clear();
        self.marked.set(None);
        self.mark.set_value(None);
        self.swapped.set(false);
        area.clear();
    }

    /// Saves the current caret and mark before opening Find from select mode.
    pub fn enter_find(&self, doc: &Doc) {
        self.cancel_pending_end();
        *self.vertical.borrow_mut() = None;
        let caret = self.current_caret(doc);
        let mark = self.mark.value();
        self.find_return.set(Some(FindReturn { caret, mark }));
    }

    /// True while Find is open on behalf of select mode.
    pub fn in_find(&self) -> bool {
        self.find_return.get().is_some()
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
        if let Some(saved) = self.find_return.take() {
            self.restore_mark_state(saved.mark);
        }
        self.land(doc, at);
    }

    /// Cancels Find opened from select mode, restoring the saved caret and mark.
    pub fn cancel_find(&self, doc: &Doc) {
        let Some(saved) = self.find_return.take() else {
            return;
        };
        self.restore_mark_state(saved.mark);
        self.land(doc, saved.caret);
    }

    fn restore_mark_state(&self, mark: Option<Mark>) {
        self.marked.set(mark.map(|m| m.lines));
        self.mark.set_value(mark);
    }

    /// Clears the active mark while staying in keyboard mode at the current caret.
    pub fn clear_mark(&self, area: &SelectionAreaController) {
        *self.vertical.borrow_mut() = None;
        self.marked.set(None);
        self.mark.set_value(None);
        area.set_caret_selection(CaretSelection::Exclusive);
        if let Some(at) = area.caret() {
            area.set_caret(at);
        }
    }

    /// The caret lands on `at` (Find accepted a match or `n`/`N` stepped), the mark, if any,
    /// keeps its fixed anchor.
    pub fn land(&self, doc: &Doc, at: Caret) {
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        *self.vertical.borrow_mut() = None;
        let Some(point) = doc.list.selection_point(at.row, at.byte) else {
            return;
        };
        self.caret.set_value(at);
        if let Some(mark) = self.mark.value()
            && let Some(anchor) = doc.list.selection_point(mark.anchor.row, mark.anchor.byte)
        {
            let shape = if mark.lines {
                CaretSelection::Lines
            } else {
                CaretSelection::Inclusive
            };
            doc.area.set_caret_selection(shape);
            if anchor == point {
                doc.area.set_caret(point);
            } else if mark.anchor < at {
                let text = (doc.text)(at.row);
                let end = doc
                    .list
                    .selection_point(at.row, next_cluster_byte(&text, at.byte))
                    .unwrap_or(point);
                doc.area.select_between(anchor, end);
            } else {
                let text = (doc.text)(mark.anchor.row);
                let end = doc
                    .list
                    .selection_point(mark.anchor.row, next_cluster_byte(&text, mark.anchor.byte))
                    .unwrap_or(anchor);
                doc.area.select_between(end, point);
            }
        } else {
            doc.area.set_caret_selection(CaretSelection::Exclusive);
            doc.area.set_caret(point);
        }
        doc.list.ensure_index_visible(at.row);
    }

    /// Runs a command of [`KEYS`].
    pub fn run(&self, doc: &Doc, command: Verb) -> Step {
        self.attach(doc.area, doc.list);
        match command {
            Verb::Go(motion, extend) => self.go(doc, motion, extend),
            Verb::Copy(latest) => return self.copy(doc, latest),
            Verb::Escape if self.marked.get().is_some() => self.clear_mark(doc.area),
            Verb::Escape | Verb::Quit => {
                self.end(doc.area);
                return Step::Leave;
            }
            Verb::Find => return Step::Find,
            Verb::RepeatFind(newer) => return Step::RepeatFind(newer),
            Verb::Mark(lines) => self.marked(doc, lines),
            Verb::Swap => self.swap(doc),
        }
        Step::Moved
    }

    /// The caret moves by `motion`, extending the mark when `extend` (starting a character mark if
    /// there is none) or while a mark is active.
    pub fn go(&self, doc: &Doc, motion: Motion, extend: bool) {
        self.attach(doc.area, doc.list);
        self.cancel_pending_end();
        if extend && self.marked.get().is_none() {
            let anchor = self.current_caret(doc);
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
            Motion::Up | Motion::Down | Motion::HalfUp | Motion::HalfDown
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
            Motion::Up | Motion::HalfUp => VerticalDir::Up,
            Motion::Down | Motion::HalfDown => VerticalDir::Down,
            _ => return,
        };
        let steps = match motion {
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
        match self.marked.get() {
            Some(same) if same == lines => self.clear_mark(doc.area),
            Some(_) => {
                self.marked.set(Some(lines));
                let anchor = self.current_anchor(doc);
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
