//! The view half of `/ps` (ADR-013): the words of its note. The feature is
//! `codex_tui_core::features::processes`; its cell is a snapshot of the thread's background
//! terminals. `/ps` is a verb of the slice (`Feature::RUNS`): no sheet.

pub mod cell;
pub mod strings;

use rtwk::AnyWidget;

use codex_tui_core::features::processes::{Note, Processes};

use super::FeatureView;
use crate::pages::session::strings::Strings as SessionStrings;

impl FeatureView for Processes {
    fn note_words(note: &Note, _words: &SessionStrings) -> String {
        strings::note(note)
    }

    /// The list of the terminals as the oracle draws it, a row cut to the width.
    fn cell(note: &Note) -> Option<AnyWidget> {
        Some(cell::ProcessesCell { note: note.clone() }.into())
    }
}
