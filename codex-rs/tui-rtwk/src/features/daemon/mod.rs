//! The view half of `/daemon` (ADR-013): `/daemon` is a verb of the slice (`Feature::RUNS`: the
//! probe, then the menu as a wish). The menu, its two confirmations
//! and the rows' words are the sheet's (UI LEFT: P3 of the full-port map); it reads
//! `daemon::State::page`, says `Verb`s; `Update and exit` asks the host to keep the update and the app ends (the host runs it
//! once the terminal is restored).

pub mod sheet;
pub mod strings;

use std::rc::Rc;

use rtwk::AnyWidget;

use codex_tui_core::features::Scope;
use codex_tui_core::features::daemon::{Daemon, Note, Wish};

use self::sheet::DaemonSheet;
use super::{FeatureView, Shown};
use crate::pages::session::strings::Strings as SessionStrings;

impl FeatureView for Daemon {
    /// A page opens once for the wish, over the chat (no sheet is kept open for it: each page
    /// closes before the next is wished for).
    fn shown(wish: &Wish, _scope: &Scope) -> Option<Shown> {
        let Wish::Menu(menu) = *wish;
        Some(Shown {
            held_by: None,
            open: Rc::new(move || -> AnyWidget { DaemonSheet { menu }.into() }),
            options: sheet::options(menu),
        })
    }

    fn note_words(note: &Note, _words: &SessionStrings) -> String {
        strings::note(note)
    }
}
