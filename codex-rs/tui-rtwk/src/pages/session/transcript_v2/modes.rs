//! The transcript's modes: one controller each, one mode at a time. Owned by the SessionPage
//! State, given down by `Provider<TranscriptModes>`.

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::gestures::SelectionAreaController;

use super::activity::ActivityController;
use super::copy::CopyController;
use super::find::FindController;
use super::rows::Folds;
use super::select::SelectController;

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
    pub folds: Folds,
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
            folds: Folds::default(),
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
