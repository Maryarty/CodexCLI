//! Keyboard movement of an existing native mouse selection. Its active end lies between
//! graphemes, unlike the inclusive caret of explicit Select mode.

use rtwk::focus::{KeyCombo, KeyPress};

use codex_tui_core::threads::ItemKey;

use super::{Motion, Rc, RowTexts, Select, TextSelection, mouse_range, moved};

/// A byte in the text of a transcript row, kept by the row's item: a prepend moves the row.
pub(super) struct Endpoint {
    item: ItemKey,
    offset: usize,
}

impl Endpoint {
    fn new(rows: &RowTexts, at: usize) -> Option<Self> {
        let (row, offset) = rows.row_at(at);
        Some(Self {
            item: rows.item_key(row)?.clone(),
            offset,
        })
    }

    fn resolve(&self, rows: &RowTexts) -> Option<usize> {
        Some(rows.flat_offset(rows.row_of_item(&self.item)?, self.offset))
    }
}

pub(super) enum Range {
    /// The area's own selection, read as a text, with the steps asked since.
    Starting {
        text: String,
        offset: Option<usize>,
        motion: Vec<Motion>,
    },
    Extending {
        anchor: Endpoint,
        end: Endpoint,
        column: Option<usize>,
        motion: Vec<Motion>,
    },
}

/// What an arrow does to the active end.
fn motion(key: &KeyPress) -> Option<Motion> {
    [
        (["left", "shift+left"], Motion::Left),
        (["right", "shift+right"], Motion::Right),
        (["up", "shift+up"], Motion::Rows(-1)),
        (["down", "shift+down"], Motion::Rows(1)),
    ]
    .into_iter()
    .find(|(specs, _)| {
        specs
            .iter()
            .any(|spec| KeyCombo::parse(spec).is_ok_and(|combo| combo.accepts_press(key)))
    })
    .map(|(_, step)| step)
}

impl Select {
    /// The reader has a keyboard selection, including a range collapsed back to its anchor.
    pub fn extending(&self) -> bool {
        self.0.data.borrow().keyboard.is_some()
    }

    /// Accept a plain or shifted arrow while a native mouse selection is held.
    pub fn extend(&self, key: &KeyPress, selection: &TextSelection) -> bool {
        let Some(step) = motion(key) else {
            return false;
        };
        let mut data = self.0.data.borrow_mut();
        if data.active {
            return false;
        }
        match &mut data.keyboard {
            Some(Range::Starting { motion, .. } | Range::Extending { motion, .. }) => {
                motion.push(step);
            }
            None => {
                let controller = selection.controller();
                let Some((from, to)) = controller.start().zip(controller.end()) else {
                    return false;
                };
                data.keyboard = Some(Range::Starting {
                    text: controller.text(),
                    offset: (from.object == to.object).then_some(from.offset),
                    motion: vec![step],
                });
                data.list = None;
                data.shown = None;
            }
        }
        drop(data);
        self.notify();
        true
    }

    /// Return control to the native area when another key or a pointer takes its selection.
    pub fn end_extension(&self) {
        if self.0.data.borrow_mut().keyboard.take().is_some() {
            self.notify();
        }
    }

    /// Paint the keyboard range through the same selection area as the native mouse.
    pub fn show_extension(&self, rows: &Rc<RowTexts>, selection: &TextSelection) {
        let Some(held) = self.0.data.borrow_mut().keyboard.take() else {
            return;
        };
        let flat = rows.flat();
        let first = matches!(held, Range::Starting { .. });
        let (anchor, mut end, mut column, motion) = match held {
            Range::Starting {
                text,
                offset,
                motion,
            } => match mouse_range(flat, &text, offset) {
                Some((range, _)) => (range.start, range.end, None, motion),
                None => return self.notify(),
            },
            Range::Extending {
                anchor,
                end,
                column,
                motion,
            } => match anchor.resolve(rows).zip(end.resolve(rows)) {
                Some((anchor, end)) => (anchor, end, column, motion),
                None => {
                    selection.controller().clear();
                    return self.notify();
                }
            },
        };
        let in_rows = |at: usize| flat.line_at(at).is_some() && flat.text.is_char_boundary(at);
        if !in_rows(anchor) || !in_rows(end) {
            return self.notify();
        }
        if !motion.is_empty() {
            for step in motion {
                (end, column) = moved(flat, end, column, step, true);
            }
            let mut data = self.0.data.borrow_mut();
            data.cursor = end;
            data.reveal = true;
        }
        let Some((saved_anchor, saved_end)) =
            Endpoint::new(rows, anchor).zip(Endpoint::new(rows, end))
        else {
            return self.notify();
        };
        self.0.data.borrow_mut().keyboard = Some(Range::Extending {
            anchor: saved_anchor,
            end: saved_end,
            column,
            motion: Vec::new(),
        });
        let wanted = (anchor != end).then_some(anchor.min(end)..anchor.max(end));
        self.show_range(rows, selection, wanted, !first);
    }
}
