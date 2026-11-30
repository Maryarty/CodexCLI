//! The view half of `/mcp` (ADR-013): the words of its note. The feature is
//! `codex_tui_core::features::mcp_inventory` (the ask, the pages, the loading row in
//! `State::loading`); `/mcp` is a verb of the slice (`Feature::RUNS`): no sheet.

pub mod cell;
pub mod strings;

use rtwk::AnyWidget;

use codex_tui_core::features::mcp_inventory::{McpInventory, Note};

use super::FeatureView;
use crate::pages::session::strings::Strings as SessionStrings;

impl FeatureView for McpInventory {
    fn note_words(note: &Note, _words: &SessionStrings) -> String {
        strings::note(note)
    }

    /// The inventory as the oracle draws it: coloured states, a link in the empty list. A failure
    /// is a row of text.
    fn cell(note: &Note) -> Option<AnyWidget> {
        match note {
            Note::Failed(_) => None,
            Note::Inventory(_) | Note::Empty => {
                Some(cell::InventoryCell { note: note.clone() }.into())
            }
        }
    }
}
