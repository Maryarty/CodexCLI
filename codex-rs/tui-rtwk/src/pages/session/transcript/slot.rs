//! The transcript's slot in the debug menu: its name, the pager's entries and the empty form the
//! screen map opens.

use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, State, StatefulWidget, impl_widget};

use codex_tui_core::screens::Kind;

use crate::app::debug::{DebugEntry, DebugOpen};

use super::pager;

/// The slot of the transcript in the debug menu.
pub const NAME: &str = "transcript";
pub const ID: &str = "S10";
pub const KIND: Kind = Kind::Part;

/// What the debug menu lists for this directory: the static pager over documents.
pub fn debug_entries() -> Vec<DebugEntry> {
    pager::debug_entries()
}

/// Opens the empty form of this slot (debug menu), as a page.
pub fn open_empty() -> DebugOpen {
    DebugOpen::Route(|_| Screen.into())
}

/// The empty form of the slot: what the screen map names it.
#[derive(Clone, PartialEq)]
pub struct Screen;

impl_widget!(stateful eq Screen);

pub struct ScreenState;

impl StatefulWidget for Screen {
    type State = ScreenState;

    fn create_state(&self) -> ScreenState {
        ScreenState
    }
}

impl State for ScreenState {
    type Widget = Screen;
    type Msg = ();

    fn build(&self, _: &Screen, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let shared = crate::l10n::strings::of(cx);
        Text::new(shared.empty_slot(NAME, ID).to_string()).into()
    }
}
