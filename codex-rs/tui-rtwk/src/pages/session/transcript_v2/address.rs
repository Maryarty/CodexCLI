//! The transcript list's addressing by item: the one seam over rtwk's `lazy-window-index` (rtwk
//! tm, person 2026-11-30), which a `lazy_window` list inside a `SingleChildScrollView` gets from
//! rtwk. It is NOT in rtwk main yet: the bodies here do nothing and answer `None`, and the tests
//! that need it are `kit::pending`. When the person sends the method names this file becomes thin
//! delegation to rtwk's handle (or goes, its callers calling rtwk directly). Nothing else in the
//! transcript speaks of scroll offsets, rows of the screen or render objects.
//!
//! What it gives (from the task's description):
//! - [`show`](Address::show) / [`ensure_visible`](Address::ensure_visible): item N to the top /
//!   the least scroll that shows it, built or not (by estimate, then corrected);
//! - [`visible`](Address::visible): the range of items on screen, read and listened to
//!   (Flutter's `ItemPositionsListener`);
//! - [`point`](Address::point) / [`item_of`](Address::item_of): (item, byte of its
//!   `region_text`) ⇄ `SelectionPoint`, unbuilt items too, for
//!   `SelectionAreaController::{select_between, start, end, set_decorations}`.
//!
//! Following the tail and `reverse` are the enclosing `ScrollController`'s, not this.

use std::ops::RangeInclusive;
use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::gestures::SelectionPoint;

/// The items on screen: first and last index (the plan's row order, oldest first), each possibly
/// cut by the window's edge.
pub type Visible = Option<RangeInclusive<usize>>;

/// The list's item addressing; clones share it. Owned by `TranscriptModes` (the page State), given
/// to the list when it is built.
#[derive(Clone)]
pub struct Address {
    visible: Rc<ValueNotifier<Visible>>,
}

impl Default for Address {
    fn default() -> Self {
        Address {
            visible: Rc::new(ValueNotifier::new(None)),
        }
    }
}

impl Address {
    /// Item `index` at the top of the window.
    pub fn show(&self, index: usize) {
        let _ = index; // rtwk lazy-window-index
    }

    /// The least scroll that shows item `index` (its top when it is taller than the window).
    pub fn ensure_visible(&self, index: usize) {
        let _ = index; // rtwk lazy-window-index
    }

    /// The items on screen, to read (`.value()`) or listen to (`ValueListenableBuilder`).
    pub fn visible(&self) -> Rc<ValueNotifier<Visible>> {
        self.visible.clone()
    }

    /// The selection point at byte `byte` of item `index`'s text (its `region_text`).
    pub fn point(&self, index: usize, byte: usize) -> Option<SelectionPoint> {
        let _ = (index, byte); // rtwk lazy-window-index
        None
    }

    /// The item and the byte of its text that `point` is at: the inverse of [`point`](Self::point).
    pub fn item_of(&self, point: SelectionPoint) -> Option<(usize, usize)> {
        let _ = point; // rtwk lazy-window-index
        None
    }
}
