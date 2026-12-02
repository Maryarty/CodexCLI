//! Declarative list-keymap helpers for the settings sheets (`tui.keymap.list.*`, ADR-006):
//! `Shortcuts::combos` tables above the sheet and `EditingKeys` matching for searchable sheets.

use std::sync::OnceLock;

use rtwk::AnyWidget;
use rtwk::focus::{AnyIntent, KeyCombo, KeyPress, Shortcuts};
use rtwk::prelude::Mods;

use codex_tui_core::keymap::actions::{
    LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN, LIST_MOVE_LEFT,
    LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::keymap::{ActionId, Keymap};

use crate::keymap::{c0_ctrl_h, combo_of, is_text, pressed, types_plain_text, types_text};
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

pub(super) const MOVES: [(ActionId, Move); 6] = [
    (LIST_MOVE_UP, Move::Step(false)),
    (LIST_MOVE_DOWN, Move::Step(true)),
    (LIST_PAGE_UP, Move::Page(false)),
    (LIST_PAGE_DOWN, Move::Page(true)),
    (LIST_JUMP_TOP, Move::Edge(false)),
    (LIST_JUMP_BOTTOM, Move::Edge(true)),
];

pub(super) fn ctrl_c_combo() -> KeyCombo {
    KeyCombo::char('c').modifiers(Mods::CTRL)
}

pub(super) fn space_combo() -> KeyCombo {
    KeyCombo::char(' ')
}

fn ctrl_h_combo() -> KeyCombo {
    KeyCombo::char('h').modifiers(Mods::CTRL)
}

fn ctrl_backspace_combo() -> Option<KeyCombo> {
    KeyCombo::parse("ctrl+backspace").ok()
}

/// Declarative `Shortcuts::combos` builder for a settings sheet: keeps precedence across
/// one-shot actions (`include_repeats(false)`) and repeatable navigation keys (arrows, paging,
/// group/reorder moves) without overlapping bindings.
#[derive(Default)]
pub(super) struct SheetShortcuts {
    seen: Vec<KeyCombo>,
    oneshot: Vec<(KeyCombo, AnyIntent)>,
    nav: Vec<(KeyCombo, AnyIntent)>,
}

impl SheetShortcuts {
    pub(super) fn new() -> Self {
        Self::default()
    }

    fn insert(
        seen: &mut Vec<KeyCombo>,
        bucket: &mut Vec<(KeyCombo, AnyIntent)>,
        combo: KeyCombo,
        intent: impl Into<AnyIntent>,
    ) {
        let intent = intent.into();
        if !seen.contains(&combo) {
            seen.push(combo);
            bucket.push((combo, intent.clone()));
        }
        if combo == ctrl_h_combo()
            && let Some(c0) = ctrl_backspace_combo()
            && !seen.contains(&c0)
        {
            seen.push(c0);
            bucket.push((c0, intent));
        }
    }

    /// Binds a non-repeating key (toggle, trust, search, accept, close).
    pub(super) fn push_oneshot(&mut self, combo: KeyCombo, intent: impl Into<AnyIntent>) {
        Self::insert(&mut self.seen, &mut self.oneshot, combo, intent);
    }

    /// Binds every single-stroke binding of `id` as a non-repeating action.
    pub(super) fn push_action<I: Into<AnyIntent> + Clone>(
        &mut self,
        keys: &Keymap,
        id: ActionId,
        intent: I,
    ) {
        for stroke in keys.singles(id) {
            if let Some(combo) = combo_of(&stroke) {
                self.push_oneshot(combo, intent.clone());
            }
        }
    }

    /// Binds all list movement actions (repeatable), skipping plain text characters while
    /// `searching`.
    pub(super) fn push_moves<I: Into<AnyIntent>>(
        &mut self,
        keys: &Keymap,
        searching: bool,
        mut make: impl FnMut(Move) -> I,
    ) {
        for (id, mv) in MOVES {
            for stroke in keys.singles(id) {
                if (!searching || !is_text(&stroke))
                    && let Some(combo) = combo_of(&stroke)
                {
                    Self::insert(&mut self.seen, &mut self.nav, combo, make(mv));
                }
            }
        }
    }

    /// Binds `list.move_left` and `list.move_right` (repeatable), skipping plain text characters
    /// while `searching`.
    pub(super) fn push_sides<I: Into<AnyIntent> + Clone>(
        &mut self,
        keys: &Keymap,
        searching: bool,
        left: I,
        right: I,
    ) {
        for (id, intent) in [(LIST_MOVE_LEFT, left), (LIST_MOVE_RIGHT, right)] {
            for stroke in keys.singles(id) {
                if (!searching || !is_text(&stroke))
                    && let Some(combo) = combo_of(&stroke)
                {
                    Self::insert(&mut self.seen, &mut self.nav, combo, intent.clone());
                }
            }
        }
    }

    /// Wraps `child` in the disjoint `Shortcuts` layers (one-shot with `include_repeats(false)`
    /// inside, repeatable navigation outside).
    pub(super) fn wrap(self, child: impl Into<AnyWidget>) -> AnyWidget {
        let mut node: AnyWidget = child.into();
        if !self.oneshot.is_empty() {
            node = Shortcuts::combos(self.oneshot, node)
                .include_repeats(false)
                .into();
        }
        if !self.nav.is_empty() {
            node = Shortcuts::combos(self.nav, node).into();
        }
        node
    }
}

/// Normalizes a C0 `ctrl+backspace` press to `ctrl+h` before matching against the list keymap.
pub(super) fn normalized_press(key: &KeyPress) -> KeyPress {
    c0_ctrl_h(key).unwrap_or_else(|| key.clone())
}

fn field_combos() -> &'static [KeyCombo] {
    static COMBOS: OnceLock<Vec<KeyCombo>> = OnceLock::new();
    COMBOS.get_or_init(|| {
        const NAV: &[&str] = &["left", "right", "home", "end", "backspace", "delete"];
        const NAV_MODS: &[&str] = &["", "shift+", "ctrl+", "ctrl+shift+", "alt+", "alt+shift+"];
        const CHORDS: &[&str] = &[
            "ctrl+a",
            "ctrl+shift+a",
            "ctrl+e",
            "ctrl+shift+e",
            "alt+b",
            "alt+f",
            "alt+d",
            "ctrl+c",
            "ctrl+d",
            "ctrl+k",
            "ctrl+u",
            "ctrl+w",
            "ctrl+x",
            "ctrl+y",
            "ctrl+z",
            "ctrl+shift+z",
        ];
        NAV.iter()
            .flat_map(|key| NAV_MODS.iter().map(move |mods| format!("{mods}{key}")))
            .chain(CHORDS.iter().map(|spec| (*spec).to_owned()))
            .filter_map(|spec| KeyCombo::parse(&spec).ok())
            .collect()
    })
}

/// Whether `TextField` (without `on_submitted`) may consume `key` instead of letting it bubble to
/// `Shortcuts` above the field (`rtwk::editing::editing_key`).
pub(super) fn field_consumes(key: &KeyPress) -> bool {
    types_plain_text(key) || field_combos().iter().any(|combo| combo.accepts_press(key))
}

/// Whether `key` is an unmodified Space press.
pub(super) fn is_plain_space(key: &KeyPress) -> bool {
    space_combo().accepts_press(key)
}

/// Matches list movement actions for an `EditingKeys` layer (ignoring plain text characters).
pub(super) fn editing_move(keys: &Keymap, key: &KeyPress) -> Option<Move> {
    if types_text(key) {
        return None;
    }
    MOVES
        .iter()
        .find(|(id, _)| pressed(keys, *id, key))
        .map(|(_, mv)| *mv)
}

/// Matches `list.move_left` (`false`) / `list.move_right` (`true`) for an `EditingKeys` layer
/// (ignoring plain text characters).
pub(super) fn editing_side(keys: &Keymap, key: &KeyPress) -> Option<bool> {
    if types_text(key) {
        return None;
    }
    if pressed(keys, LIST_MOVE_LEFT, key) {
        Some(false)
    } else if pressed(keys, LIST_MOVE_RIGHT, key) {
        Some(true)
    } else {
        None
    }
}
