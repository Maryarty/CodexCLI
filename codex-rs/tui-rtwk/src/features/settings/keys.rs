//! The keys of the settings sheets: the user's list keymap (`tui.keymap.list.*`, ADR-006) over
//! the sheets' lists, as the oracle's `ListKeymap` is over its pickers. In Flutter it is the
//! `Shortcuts` map above the sheet: one table of key names a sheet builds from the keymap the
//! app provides, bound with `KeyBindings` above the list, or asked before the search field's own
//! keys through `EditingKeys` (`bound`, `door`).

use std::rc::Rc;

use rtwk::editing::{EditingKeys, KeyCx, TextEditingController};
use rtwk::focus::{KeyBindings, KeyPress};
use rtwk::{AnyWidget, Cx, State};

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN, LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};

use crate::keymap::{first_of_each, names, shortcut_names, taken};
use crate::widgets::session_list::Move;

/// A footer hint of the sheets with the list keymap's own keys: `enter` is the first binding of
/// the accept action and `esc` of the cancel (`picker_hint_line_for_keymap`); an action with no
/// binding keeps the word, as the sheets' hints are written for the default keymap.
pub(super) fn keyed(hint: &str, keys: &Keymap) -> String {
    let mut hint = hint.to_owned();
    for (word, action) in [("enter", LIST_ACCEPT), ("esc", LIST_CANCEL)] {
        if let Some(label) = crate::keymap::label(keys, action) {
            hint = hint.replace(word, &label);
        }
    }
    hint
}

/// What a key means to a list of a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListKey {
    Move(Move),
    /// `list.move_left` / `list.move_right`: reorder (setups), or none.
    Left,
    Right,
    Accept,
    Cancel,
}

const MOVES: [(codex_tui_core::keymap::ActionId, Move); 6] = [
    (LIST_MOVE_UP, Move::Step(false)),
    (LIST_MOVE_DOWN, Move::Step(true)),
    (LIST_PAGE_UP, Move::Page(false)),
    (LIST_PAGE_DOWN, Move::Page(true)),
    (LIST_JUMP_TOP, Move::Edge(false)),
    (LIST_JUMP_BOTTOM, Move::Edge(true)),
];

/// The keys of a sheet's list under the user's keymap (`MultiSelectPicker::handle_key_event`),
/// each with the message `of` makes of what it means (none: the sheet has no use for it): the
/// sheet's `own` keys first (Space, Ctrl+C: what no setting names), then the moves, left and
/// right, accept and cancel. With a search line (`searching`) a key that types a character
/// moves nothing, it is the query's; a key the keymap binds to accept or cancel is still that.
pub(super) fn table<T: Clone>(
    keys: &Keymap,
    searching: bool,
    own: &[(&str, T)],
    of: impl Fn(ListKey) -> Option<T>,
) -> Vec<(String, T)> {
    let moving = |id| {
        if searching {
            shortcut_names(keys, id)
        } else {
            names(keys, id)
        }
    };
    let mut out: Vec<(String, T)> = own
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    let mut add = |names: Vec<String>, key: ListKey| {
        if let Some(value) = of(key) {
            out.extend(names.into_iter().map(|name| (name, value.clone())));
        }
    };
    for (id, mv) in MOVES {
        add(moving(id), ListKey::Move(mv));
    }
    add(moving(LIST_MOVE_LEFT), ListKey::Left);
    add(moving(LIST_MOVE_RIGHT), ListKey::Right);
    add(names(keys, LIST_ACCEPT), ListKey::Accept);
    add(names(keys, LIST_CANCEL), ListKey::Cancel);
    first_of_each(out)
}

/// `table` as the handlers `KeyBindings` takes, each key sending what it means to the sheet.
pub(super) fn bound<S: State>(
    cx: &mut Cx<'_, S>,
    table: Vec<(String, S::Msg)>,
    child: impl Into<AnyWidget>,
) -> AnyWidget
where
    S::Msg: Clone + PartialEq,
{
    let keys: Vec<_> = table
        .into_iter()
        .map(|(name, msg)| (name, cx.send(msg)))
        .collect();
    KeyBindings::new(keys, child).into()
}

/// What the search field asks before its own keys.
pub(super) type Door = Rc<dyn Fn(&TextEditingController, &KeyPress, KeyCx) -> bool>;

/// `table` asked before the search field's own keys (`EditingKeys`): a key of the table is told
/// to `tell` and the field leaves it alone; the rest is typing.
pub(super) fn door<M: Clone + 'static>(table: &[(String, M)], tell: Rc<dyn Fn(M)>) -> Door {
    let table = taken(table);
    Rc::new(move |_, key, kcx| !kcx.read_only && table(key).map(|msg| tell(msg)).is_some())
}

/// `field` with `door` asked first about the keys of the one `query` it edits.
pub(super) fn before(
    door: &Door,
    query: &TextEditingController,
    field: impl Into<AnyWidget>,
) -> EditingKeys {
    let door = door.clone();
    EditingKeys::new(move |text, key, kcx| door(text, key, kcx), field).controller(query.clone())
}
