//! The transcript's modes: one controller each, one mode at a time. Owned by the SessionPage
//! State, given down by `Provider<TranscriptModes>`.

use std::collections::HashSet;
use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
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

/// The controllers of the transcript's modes; clones share them.
#[derive(Clone)]
pub struct TranscriptModes {
    pub mode: Rc<ValueNotifier<Mode>>,
    pub area: SelectionAreaController,
    pub find: FindController,
    pub select: SelectController,
    pub copy: CopyController,
    pub activity: ActivityController,
    /// The turns whose fold is open (`rows::FoldTile` follows it both ways, F4 walks it).
    pub open: Rc<ValueNotifier<HashSet<ItemKey>>>,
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
        }
    }

    /// Enters `mode`, leaving the one before (its decorations cleared).
    pub fn enter(&self, mode: Mode) {}

    /// Back to reading.
    pub fn leave(&self) {}
}

impl Default for TranscriptModes {
    fn default() -> Self {
        Self::new()
    }
}
