//! The keys of the questions editor: what a press asks of it, as one table of key names over the
//! app's keymap (the chat's interrupt, skip, previous/next and the list keymap), in the order the
//! oracle asks them (the first action to name a key has it). A key that types a character and is
//! no key the user bound is the answer's text: it starts Other, or picks a choice by its digit.
//! The editor's node reads the table through `keymap::taken` (rtwk's own key matching); the
//! text input reads the shorter one of [`before_input`] before it takes a key itself.

use codex_tui_core::keymap::actions::{
    CHAT_EDIT_QUEUED_MESSAGE, CHAT_INTERRUPT_TURN, CHAT_PROMPT_STACK_BACK, CHAT_SKIP_QUESTION,
    LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN, LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::keymap::{ActionId, Keymap};
use rtwk::focus::KeyPress;

use crate::keymap::{at_most_shift, bindings, first_of_each, names, shortcut_names};

/// What a key press asks of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Esc on the chat page: closes the editor.
    Leave,
    /// The chat's interrupt key.
    Interrupt,
    /// The chat's skip key.
    Skip,
    /// The next question (the chat's edit-queued key).
    Next,
    /// The previous question, or the chat (the chat's stack-back key).
    Back,
    /// A key of the list keymap.
    List(ActionId),
}

/// The list actions, in the order the oracle asks them.
const LIST: [ActionId; 10] = [
    LIST_MOVE_UP,
    LIST_MOVE_DOWN,
    LIST_PAGE_UP,
    LIST_PAGE_DOWN,
    LIST_JUMP_TOP,
    LIST_JUMP_BOTTOM,
    LIST_ACCEPT,
    LIST_CANCEL,
    LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT,
];

/// The chat's keys the input hands up before its text area reads them, and Esc on the chat page.
fn chat(keymap: &Keymap, hosted: bool) -> Vec<(String, Ask)> {
    let mut keys = Vec::new();
    if hosted {
        keys.push(("escape".to_owned(), Ask::Leave));
    }
    keys.extend(bindings(keymap, CHAT_INTERRUPT_TURN, &Ask::Interrupt));
    keys.extend(bindings(keymap, CHAT_SKIP_QUESTION, &Ask::Skip));
    keys.extend(bindings(keymap, CHAT_EDIT_QUEUED_MESSAGE, &Ask::Next));
    keys.extend(bindings(keymap, CHAT_PROMPT_STACK_BACK, &Ask::Back));
    keys
}

/// Whether the user bound the list action `id` to something else than its default (a key that
/// types a character keeps its meaning of typing, unless the user remapped it).
fn remapped(keymap: &Keymap, id: ActionId) -> bool {
    keymap.specs(id) != Keymap::defaults().specs(id)
}

/// The keys of the editor: the chat's and the list's. `Esc` on the chat page first.
pub fn table(keymap: &Keymap, hosted: bool) -> Vec<(String, Ask)> {
    let mut keys = chat(keymap, hosted);
    for id in LIST {
        let own = if id == LIST_ACCEPT || remapped(keymap, id) {
            names(keymap, id)
        } else {
            shortcut_names(keymap, id)
        };
        keys.extend(own.into_iter().map(|name| (name, Ask::List(id))));
    }
    first_of_each(keys)
}

/// The keys the input hands up before the text area reads them: the moves between questions, the
/// skip and, while Other holds the input (`other`), the keys that move the choices.
pub fn before_input(keymap: &Keymap, hosted: bool, other: bool) -> Vec<(String, Ask)> {
    let mut keys = chat(keymap, hosted);
    keys.retain(|(_, ask)| *ask != Ask::Interrupt);
    if other {
        for id in [LIST_MOVE_UP, LIST_MOVE_DOWN] {
            keys.extend(
                shortcut_names(keymap, id)
                    .into_iter()
                    .map(|name| (name, Ask::List(id))),
            );
        }
    }
    first_of_each(keys)
}

/// The text a key types (Shift is the case; Ctrl, Alt and Super make a shortcut of it).
pub fn typed(key: &KeyPress) -> Option<&str> {
    key.text().filter(|_| at_most_shift(key))
}
