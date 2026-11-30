//! `open_transcript` (Ctrl+T): the transcript shows its details, or goes back to the plain one.

use rtwk::Cx;

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::actions::GLOBAL_OPEN_TRANSCRIPT;

use super::{KeyAction, Keyed};
use crate::pages::session::session_page::ChatState;

pub struct OpenTranscript;

impl KeyAction for OpenTranscript {
    const ID: ActionId = GLOBAL_OPEN_TRANSCRIPT;

    fn run(_cx: &mut Cx<'_, ChatState>, keyed: &Keyed<'_>) {
        keyed
            .ui
            .modes
            .switch_details(&keyed.ui.follow, keyed.ui.find.active(), false);
    }
}
