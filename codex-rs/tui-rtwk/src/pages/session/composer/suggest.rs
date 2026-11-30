//! The composer's slash-command suggestions (`Suggest` keys over `ComposerDraft::slash()`).
//!
//! In Flutter terms `ComposerDraft::slash()` is the `RawAutocomplete` controller shared by this
//! key hook and `slash_options::SlashOptions` above the field (`optionsViewBuilder` shape, G68).
//!
//! Oracle: `bottom_pane/chat_composer.rs` (`handle_key_event_with_slash_popup`): Up and Down
//! (`Ctrl+P`, `Ctrl+N`) move the highlight, Enter picks (runs command), Tab completes as text
//! (`/compact `; Tab on `/skills` runs it; Tab on an already-typed command queues while a turn
//! runs), `/` completes while typing the command name, Esc closes until the text changes.

use rtwk::editing::TextEditingController;
use rtwk::focus::KeyPress;

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::fixed::{
    DISMISS, POPUP_ACCEPT, POPUP_COMPLETE, POPUP_NEXT, POPUP_PREVIOUS, SLASH_COMPLETE,
};

use super::ComposerMsg;
use crate::keymap::{only_ctrl, pressed, pressed_fixed, unmodified};
use crate::widgets::composer_draft::Slash;

/// A typed `/` while a command's name is being typed completes the highlighted command as text
/// (`/model `). Asked before the paste-burst detector, which would hold the character.
pub fn take_slash(
    slash: &Slash,
    c: &TextEditingController,
    key: &KeyPress,
    tell: &dyn Fn(ComposerMsg),
) -> bool {
    if !pressed_fixed(SLASH_COMPLETE, key) {
        return false;
    }
    let shown = slash.shown();
    let Some(at) = shown.highlighted else {
        return false;
    };
    let naming = shown.items.get(at).is_some_and(|i| i.enabled)
        && shown.query.starts_with('/')
        && !shown.query.contains(char::is_whitespace);
    if !naming {
        return false;
    }
    if let Some(text) = slash.complete(c, at) {
        tell(ComposerMsg::Completed(text));
    }
    true
}

/// Whether the slash popup takes `key`: Up/Down (`Ctrl+P`/`Ctrl+N`) move the highlight, Enter
/// picks the highlighted row, Tab completes it as text, Esc closes it until the text changes.
pub fn take_key(
    slash: &Slash,
    keymap: &Keymap,
    c: &TextEditingController,
    key: &KeyPress,
    tell: &dyn Fn(ComposerMsg),
) -> bool {
    if !slash.is_open() {
        return false;
    }
    let shown = slash.shown();
    let n = shown.items.len();
    let plain = unmodified(key);
    let ctrl = only_ctrl(key);
    let is = |id| pressed(keymap, id, key) && (plain || (ctrl && key.ch.is_some()));
    if pressed(keymap, DISMISS, key) && plain {
        slash.hide(c.text());
        tell(ComposerMsg::Redraw);
        return true;
    }
    if is(POPUP_PREVIOUS) {
        slash.step(n - 1);
        tell(ComposerMsg::Redraw);
        return true;
    }
    if is(POPUP_NEXT) {
        slash.step(1);
        tell(ComposerMsg::Redraw);
        return true;
    }
    let Some(at) = shown.highlighted else {
        return false;
    };
    let usable = shown.items.get(at).is_some_and(|i| i.enabled);
    if !usable {
        return false;
    }
    if is(POPUP_ACCEPT) && plain {
        if let Some(text) = slash.pick(c, at) {
            tell(ComposerMsg::Picked(text));
        }
        return true;
    }
    if is(POPUP_COMPLETE) && plain {
        let item = shown.items.get(at);
        // `/skills` is the one command Tab runs, as Enter does.
        if item.is_some_and(|i| &*i.text == "/skills") {
            if let Some(text) = slash.pick(c, at) {
                tell(ComposerMsg::Picked(text));
            }
            return true;
        }
        // The command's name stands in the text already: nothing to complete
        // (`selected_command_completion`).
        let typed = item.is_some_and(|i| {
            i.text.starts_with('/') && shown.query.trim_start().starts_with(&*i.text)
        });
        if typed {
            // A turn running: the page's Tab queues the line; none: Tab does nothing.
            return !slash.queueing();
        }
        if let Some(text) = slash.complete(c, at) {
            tell(ComposerMsg::Completed(text));
        }
        return true;
    }
    false
}
