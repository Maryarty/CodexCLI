//! The keys of the two question dialogs (`user_input`, `form`): what a key press asks of a dialog
//! that shows one question or field at a time. The oracle reads the list keymap (`tui.keymap.list`:
//! the moves and the accept), the chat's interrupt key and a few keys of its own (`Ctrl+C`,
//! `Ctrl+P`/`Ctrl+N`, PageUp/PageDown, Space, Tab, Backspace, digits). They are one table of key
//! names, the keymap's for the configurable ones, in the order the oracle asks them (the first
//! action to name a key has it): `KeyBindings` binds it above the dialog, and `keymap::taken`
//! reads it before a text field takes a key. Flutter: the `Shortcuts` map from `SingleActivator`s
//! to `Intent`s; the dialog's state turns the intent into its change.

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    CHAT_INTERRUPT_TURN, LIST_ACCEPT, LIST_MOVE_DOWN, LIST_MOVE_LEFT, LIST_MOVE_RIGHT, LIST_MOVE_UP,
};

use crate::keymap::{bindings, first_of_each, with_c0_ctrl_h};

/// What a key press asks of a question dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Esc: closes the notes, goes back, or dismisses.
    Escape,
    /// The interrupt key when it is not Esc: stops the turn.
    Stop,
    /// Ctrl+C: clears typed text, else dismisses.
    CtrlC,
    /// The previous (`false`) or the next question or field (ctrl+p/n, PageUp/PageDown).
    Question(bool),
    /// The previous or the next one from a list (the list keymap's left and right, h/l).
    Side(bool),
    /// The option cursor a row on (-1 up, 1 down).
    Cursor(i64),
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Space.
    Pick,
    /// Tab.
    Tab,
    /// The list keymap's accept.
    Accept,
    /// A digit 1 to 9.
    Digit(usize),
}

/// The keys of a question dialog over the app's `keymap`.
pub fn table(keymap: &Keymap) -> Vec<(String, Press)> {
    let own = |names: &[&str], press| {
        names
            .iter()
            .map(|name| ((*name).to_owned(), press))
            .collect::<Vec<_>>()
    };
    let mut keys = own(&["ctrl+c"], Press::CtrlC);
    keys.extend(own(&["escape"], Press::Escape));
    keys.extend(bindings(keymap, CHAT_INTERRUPT_TURN, &Press::Stop));
    keys.extend(own(&["ctrl+p", "pageup"], Press::Question(false)));
    keys.extend(own(&["ctrl+n", "pagedown"], Press::Question(true)));
    for (id, press, letter) in [
        (LIST_MOVE_LEFT, Press::Side(false), "h"),
        (LIST_MOVE_RIGHT, Press::Side(true), "l"),
        (LIST_MOVE_UP, Press::Cursor(-1), "k"),
        (LIST_MOVE_DOWN, Press::Cursor(1), "j"),
    ] {
        keys.extend(bindings(keymap, id, &press));
        keys.extend(own(&[letter], press));
    }
    keys.extend(own(&["backspace"], Press::Backspace));
    keys.extend(own(&["delete"], Press::Delete));
    keys.extend(own(&["space"], Press::Pick));
    keys.extend(own(&["tab"], Press::Tab));
    keys.extend(bindings(keymap, LIST_ACCEPT, &Press::Accept));
    keys.extend((1..=9).map(|digit| (digit.to_string(), Press::Digit(digit))));
    first_of_each(with_c0_ctrl_h(keys))
}
