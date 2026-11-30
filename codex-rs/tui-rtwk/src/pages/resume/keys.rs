//! The picker's keys, one table of key names from the keymap, asked before the search field's
//! own through `EditingKeys` (rtwk's door for an app's keys): the search is always the typing
//! target, so typed characters and paste are the field's (it edits the controller and tells
//! `on_changed`) and every other key is the picker's: it becomes a `Msg` and the field leaves
//! it alone. Flutter: `Shortcuts` and `Actions` above a `TextField`. Oracle: `resume_picker.rs`
//! `handle_key` and `handle_transcript_loading_key`.

use std::rc::Rc;

use rtwk::editing::{KeyCx, TextEditingController};
use rtwk::focus::KeyPress;

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN, LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::screens::resume::Dir;

use super::Msg;
use crate::keymap::{bindings, first_of_each, taken};
use crate::widgets::session_list::Move;

/// What the picker's keys ask for, in the order the oracle reads them: the keymap's `list`
/// actions move the cursor, open and cancel (oracle: `self.keymap.list`), beside the picker's own
/// chords, which the keymap does not configure. Ctrl+C quits whatever the picker is doing; while
/// a transcript loads cancel stops it and nothing else is the picker's.
fn table(keymap: &Keymap, loading: bool) -> Vec<(String, Msg)> {
    let own = |names: &[&str], msg: Msg| -> Vec<(String, Msg)> {
        names
            .iter()
            .map(|n| ((*n).to_owned(), msg.clone()))
            .collect()
    };
    let mut keys = own(&["ctrl+c"], Msg::Quit);
    if loading {
        keys.extend(bindings(keymap, LIST_CANCEL, &Msg::CancelTranscript));
        return first_of_each(keys);
    }
    keys.extend(bindings(keymap, LIST_CANCEL, &Msg::Escape));
    keys.extend(own(&["ctrl+t"], Msg::Transcript));
    keys.extend(own(&["ctrl+e"], Msg::Expand));
    keys.extend(own(&["ctrl+o"], Msg::Density));
    keys.extend(bindings(keymap, LIST_ACCEPT, &Msg::Accept));
    for (id, step) in [
        (LIST_MOVE_UP, Move::Step(false)),
        (LIST_MOVE_DOWN, Move::Step(true)),
        (LIST_PAGE_UP, Move::Page(false)),
        (LIST_JUMP_TOP, Move::Edge(false)),
        (LIST_JUMP_BOTTOM, Move::Edge(true)),
        (LIST_PAGE_DOWN, Move::Page(true)),
    ] {
        keys.extend(bindings(keymap, id, &Msg::Move(step)));
    }
    keys.extend(own(&["shift+tab"], Msg::Focus(false)));
    keys.extend(own(&["tab"], Msg::Focus(true)));
    keys.extend(bindings(keymap, LIST_MOVE_LEFT, &Msg::Change(Dir::Prev)));
    keys.extend(bindings(keymap, LIST_MOVE_RIGHT, &Msg::Change(Dir::Next)));
    keys.extend(own(
        &[
            "backspace",
            "shift+backspace",
            "ctrl+backspace",
            "alt+backspace",
        ],
        Msg::Backspace,
    ));
    keys.extend(own(&["ctrl+a"], Msg::Archive));
    first_of_each(keys)
}

/// The door before the search field: whether the picker takes a key, and tells it `tell`.
pub fn door(
    keymap: &Keymap,
    loading: bool,
    tell: Rc<dyn Fn(Msg)>,
) -> impl Fn(&TextEditingController, &KeyPress, KeyCx) -> bool + 'static + use<> {
    let keys = taken(&table(keymap, loading));
    move |_, key, kcx| {
        if kcx.read_only {
            return false;
        }
        // The session picker is always searchable: typed text, shifted or not, is the field's,
        // so a list binding on a plain character (`k`) is not a move (oracle:
        // `allow_plain_char_navigation`).
        let typed = key.as_text().is_some();
        match keys(key) {
            Some(Msg::Move(_) | Msg::Change(_)) if typed => false,
            Some(msg) => {
                tell(msg);
                true
            }
            // A key the picker does not know is not the search's either; a transcript that
            // loads takes every key.
            None => loading || !typed,
        }
    }
}
