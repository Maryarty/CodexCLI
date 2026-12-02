//! The restricted composer (oracle `chat_composer/reconnect.rs`): the draft stays editable while
//! the thread cannot take a turn (the connection is lost, the thread is not attached, a cloud
//! switch holds the draft), and Enter runs only the local commands that need none
//! (`Restricted::dispatches`, core's). It is one key layer, mounted in `Keys::stack` when the
//! page says so, nearest the field after the owner's: on every key it ends what a restricted
//! draft cannot have (the history search, a selected remote row, the mention popup) and expands
//! the pastes where they stand, so the draft shows what Enter would run; the keys that send
//! (Enter, Tab, the submit and queue keys) are its own and never queue. The walk, the popups and
//! the image rows are not mounted at all (`Layers::RESTRICTED`).

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::StatelessWidget;
use rtwk::editing::{EditingKeys, KeyCx, TextEditingController};
use rtwk::focus::KeyPress;
use rtwk::impl_widget;

use codex_tui_core::commands::CommandItem;
use codex_tui_core::commands::args::allows_recovery_command;
use codex_tui_core::keymap::actions::COMPOSER_QUEUE;
use codex_tui_core::keymap::actions::COMPOSER_SUBMIT;
use codex_tui_core::keymap::fixed::ENTER;
use codex_tui_core::keymap::fixed::INTERRUPT_OR_QUIT;
use codex_tui_core::keymap::fixed::TAB;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::screens::composer::restricted::Restricted;

use crate::keymap::keymap;
use crate::keymap::press::yielding;
use crate::keymap::{pressed, pressed_fixed, unmodified};
use crate::pages::session::intents::PickIntent;

use super::controllers::ComposerControllers;
use super::edit_keys::SubmitDraftIntent;
use super::popups::PopupKey;
use super::popups::PopupKeys;
use super::popups::Slash;
use super::popups::key_of;

/// The restricted draft's keys.
#[derive(Clone)]
pub struct RestrictedKeys {
    pub c: ComposerControllers,
    pub mode: Restricted,
    /// The page sends the draft (what Enter does in the chat) via `SubmitDraftIntent`.
    pub submits: bool,
    pub child: AnyWidget,
}

impl_widget!(stateless RestrictedKeys);

impl StatelessWidget for RestrictedKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let focus = cx.focus_manager();
        let (c, mode, submits) = (self.c.clone(), self.mode, self.submits);
        let layer = EditingKeys::new(
            yielding(move |text: &TextEditingController, key, kcx| {
                // a lost connection leaves Ctrl+C to interrupt or quit
                if mode == Restricted::Disconnected && pressed_fixed(INTERRUPT_OR_QUIT, key) {
                    return false;
                }
                // revalidate any open slash/argument popup against the active restricted mode
                // before acceptance (`set_restricted_input_mode`)
                c.slash.set_restricted(Some(mode));
                if mode != Restricted::UnavailableThread {
                    c.slash.close();
                }
                let expanded = restrict(&c);
                if expanded {
                    c.slash.close();
                }
                let sends = pressed(&km, COMPOSER_SUBMIT, key);
                let queues = pressed(&km, COMPOSER_QUEUE, key);
                let tab = unmodified(key) && pressed_fixed(TAB, key);
                let plain = tab || (unmodified(key) && pressed_fixed(ENTER, key));
                let repeat = focus.key_repeat().is_repeat();

                if mode == Restricted::UnavailableThread
                    && !expanded
                    && c.slash.is_open()
                    && let Some(handled) =
                        unavailable_popup(&c, text, key, kcx, sends, tab, submits, repeat)
                {
                    return handled;
                }

                if !(sends || queues || plain) {
                    return false;
                }
                // the command must be on the screen before Enter runs it
                if sends && !expanded && mode.dispatches(&text.text()) && submits && !repeat {
                    kcx.invoke(SubmitDraftIntent);
                }
                true
            }),
            self.child.clone(),
        )
        .controller(self.c.text.clone());
        if self.mode == Restricted::UnavailableThread {
            PopupKeys {
                text: self.c.text.clone(),
                slash: self.c.slash.clone(),
                mentions: self.c.mentions.clone(),
                running: false,
            }
            .over(layer)
        } else {
            layer.into()
        }
    }
}

/// Unavailable thread: delegate popup navigation/dismissal to the mounted `PopupKeys` layer above
/// while enforcing recovery-command filtering and Vim Insert Esc semantics (`reconnect.rs:150-224`).
#[allow(clippy::too_many_arguments)]
fn unavailable_popup(
    c: &ComposerControllers,
    text: &TextEditingController,
    key: &KeyPress,
    kcx: KeyCx<'_>,
    sends: bool,
    tab: bool,
    submits: bool,
    repeat: bool,
) -> Option<bool> {
    let popup_key = key_of(key);
    let vim_insert = c.vim.enabled() && c.vim.mode() == VimMode::Insert;
    if !sends && popup_key == Some(PopupKey::Dismiss) && vim_insert {
        let was_argument = c.slash.is_argument();
        c.slash.dismiss();
        if was_argument {
            c.slash.dismiss_command_token();
        }
        return Some(false);
    }
    let pass_to_popup = matches!(
        popup_key,
        Some(PopupKey::Previous | PopupKey::Next | PopupKey::Dismiss)
    ) || (c.slash.is_argument() && popup_key == Some(PopupKey::Complete));
    if !sends && pass_to_popup {
        return Some(false);
    }
    if !c.slash.is_command() {
        return None;
    }
    if (sends || tab)
        && let Some(selected) = c.slash.selected()
    {
        let draft = text.text();
        let allowed = matches!(
            selected,
            CommandItem::Builtin(command) if allows_recovery_command(command, &draft)
        );
        if !allowed {
            return Some(true);
        }
        let outcome = if sends {
            if submits && !repeat {
                c.slash.accept(None)
            } else {
                Slash::Taken
            }
        } else {
            c.slash.complete()
        };
        if submits && let Slash::Run(line) = outcome {
            kcx.invoke(PickIntent(line));
        }
        return Some(true);
    }
    if !sends && popup_key == Some(PopupKey::SlashComplete) {
        // In `UnavailableThread`, `/` is never slash-popup completion (`reconnect.rs:142-224`):
        // close the popup so `PopupKeys` above passes `/` on to Vim search or normal text editing.
        c.slash.close();
        return Some(false);
    }
    None
}

/// The state a restricted key finds the draft in: no history search, no selected remote row, no
/// mention popup, the pastes expanded. Whether a paste was expanded.
pub fn restrict(c: &ComposerControllers) -> bool {
    c.history.cancel();
    c.remote.deselect();
    c.mentions.dismiss();
    c.draft.expand_pastes()
}
