//! The transcript's modes: one controller each, one mode at a time. Owned by the SessionPage
//! State, given down by `Provider<TranscriptModes>`.

use std::collections::HashSet;
use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::gestures::SelectionAreaController;

use super::activity::ActivityController;
use super::address::Address;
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
    /// The list's item addressing (rtwk lazy-window-index seam).
    pub address: Address,
}

impl PartialEq for TranscriptModes {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.mode, &other.mode)
    }
}

impl TranscriptModes {
    pub fn new() -> TranscriptModes {
        TranscriptModes {
            mode: Rc::new(ValueNotifier::new(Mode::Reading)),
            area: SelectionAreaController::new(),
            find: FindController::default(),
            select: SelectController::default(),
            copy: CopyController::default(),
            activity: ActivityController::default(),
            open: Rc::new(ValueNotifier::new(HashSet::new())),
            address: Address::default(),
        }
    }

    /// Enters `mode`: what the mode before it marked is cleared first. Find and select keep their
    /// own state and begin it themselves (`find.begin`, `select.begin`); this one only says
    /// which mode takes the keys and has no marks left of another.
    pub fn enter(&self, mode: Mode) {
        if self.mode.value() != mode {
            self.clear();
        }
        self.mode.set_value(mode);
    }

    /// Back to reading: the held range, the marks of every mode and the F4 walk are let go, and
    /// the copy mode's walk is dropped.
    pub fn leave(&self) {
        self.clear();
        self.mode.set_value(Mode::Reading);
    }

    /// Nothing marked, nothing held, nothing in focus.
    fn clear(&self) {
        self.area.clear();
        self.area.clear_decorations();
        self.activity.leave();
        self.copy.end();
    }
}

impl Default for TranscriptModes {
    fn default() -> Self {
        Self::new()
    }
}
