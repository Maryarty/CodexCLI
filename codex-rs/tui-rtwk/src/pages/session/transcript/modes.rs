//! The transcript's modes: one controller each, one mode at a time. Owned by the SessionPage
//! State, given down by `Provider<TranscriptModes>`.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use rtwk::focus::FocusNode;
use rtwk::foundation::{ChangeNotifier, Listenable, ValueNotifier, VoidCallback};
use rtwk::gestures::SelectionAreaController;

use super::activity::ActivityController;
use super::copy::CopyController;
use super::find::FindController;
use super::select::SelectController;
use codex_tui_core::threads::ItemKey;

/// Which mode takes the transcript's keys now (the composer's mode layer mounts only its keys).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Reading,
    Find,
    Select,
    Copy,
    Activity,
}

/// What is open in the list: a fold of the rows (turn details, a run of tool calls) or the
/// disclosure of one cell. Two kinds, so a fold headed by a call and the call's own cell stay
/// apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Opened {
    Fold(ItemKey),
    Cell(ItemKey),
}

/// The open set: the truth of every disclosure of the list. A tile follows it (a rebuild reads
/// it), a tap on a tile writes it, F4 and Find write it too.
pub type OpenSet = Rc<ValueNotifier<HashSet<Opened>>>;

/// Opens what is closed and closes what is open.
pub fn toggle(open: &OpenSet, what: Opened) {
    let mut set = open.value();
    if !set.remove(&what) {
        set.insert(what);
    }
    open.set_value(set);
}

/// The area's controller as a `Listenable` of what it holds (a range comes to be selected, or
/// none is any more): what a footer or a gap listens to (rtwk's gallery spells it the same way).
#[derive(Clone)]
pub struct Held(pub SelectionAreaController);

impl Listenable for Held {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.add_listener(listener);
    }

    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.remove_listener(listener);
    }
}

/// The controllers of the transcript's modes; clones share them.
#[derive(Clone)]
pub struct TranscriptModes {
    pub mode: Rc<ValueNotifier<Mode>>,
    pub area: SelectionAreaController,
    pub find: FindController,
    pub select: SelectController,
    pub copy: CopyController,
    pub activity: ActivityController,
    /// What is open in the list.
    pub open: OpenSet,
    /// The click on text that selected nothing, as the press (`MouseTracker::presses`) that
    /// made it: Enter keeps it (neither copied nor sent) until another press, a scroll or a
    /// key lets it go (rtwk's `SelectionArea::on_press`).
    pub point: Rc<ValueNotifier<Option<u64>>>,
    /// Which reading surface the reader is on: a copy asked on an earlier one does nothing to
    /// the page once it is confirmed ([`retire`](Self::retire)).
    epoch: Rc<Cell<u64>>,
    retired: Rc<ChangeNotifier>,
    /// Whether the latest completed mouse drag ended before its press origin, so the first
    /// keyboard arrow extension swaps caret and anchor to keep moving the release endpoint.
    backwards_drag: Rc<Cell<bool>>,
}

impl PartialEq for TranscriptModes {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.mode, &other.mode)
    }
}

impl TranscriptModes {
    /// The modes of a reader whose keys go back to `home` (the composer) when a walk ends.
    pub fn new(home: FocusNode) -> TranscriptModes {
        TranscriptModes {
            mode: Rc::new(ValueNotifier::new(Mode::Reading)),
            area: SelectionAreaController::new(),
            find: FindController::default(),
            select: SelectController::default(),
            copy: CopyController::default(),
            activity: ActivityController::new(home),
            open: Rc::new(ValueNotifier::new(HashSet::new())),
            point: Rc::new(ValueNotifier::new(None)),
            epoch: Rc::new(Cell::new(0)),
            retired: Rc::new(ChangeNotifier::new()),
            backwards_drag: Rc::new(Cell::new(false)),
        }
    }

    /// Records whether the latest mouse selection drag ended before its press origin.
    pub fn set_backwards_drag(&self, backwards: bool) {
        self.backwards_drag.set(backwards);
    }

    /// Consumes the backwards-drag flag for the first keyboard extension after a mouse drag.
    pub fn take_backwards_drag(&self) -> bool {
        self.backwards_drag.replace(false)
    }

    /// The reading surface now: what a copy asked on it carries (`CopyJob::at`).
    pub fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    /// Notifies when [`retire`](Self::retire) advances the reading surface epoch.
    pub fn retired(&self) -> Rc<dyn Listenable> {
        self.retired.clone()
    }

    /// The reader moved on (pressed elsewhere, scrolled, the page was covered): the copies
    /// asked so far have no say over the selection or the list when they are confirmed.
    pub fn retire(&self) {
        self.epoch.set(self.epoch.get() + 1);
        self.retired.notify_listeners();
    }

    /// Enters `mode`: what the mode before it marked is cleared first. Find and select keep their
    /// own state and begin it themselves (`find.begin`, `select.begin`); select keeps an existing
    /// selection for `enter_caret` and avoids queueing an `area.clear()` that would wipe its
    /// initial caret keys in the same frame.
    pub fn enter(&self, mode: Mode) {
        if self.mode.value() != mode {
            if mode == Mode::Select {
                self.point.set_value(None);
                self.backwards_drag.set(false);
                self.area.clear_decorations();
                self.activity.leave();
                self.copy.end();
            } else {
                self.clear();
            }
        }
        self.mode.set_value(mode);
    }

    /// Back to reading: the held range, the marks of every mode and the F4 walk are let go, and
    /// the copy mode's walk is dropped.
    pub fn leave(&self) {
        self.clear();
        self.mode.set_value(Mode::Reading);
    }

    /// Nothing held: no range, no clicked point.
    pub fn let_go(&self) {
        self.area.clear();
        self.point.set_value(None);
        self.backwards_drag.set(false);
    }

    /// Nothing marked, nothing held, nothing in focus.
    fn clear(&self) {
        self.select.end(&self.area);
        self.point.set_value(None);
        self.backwards_drag.set(false);
        self.area.clear_decorations();
        self.activity.leave();
        self.copy.end();
    }
}
