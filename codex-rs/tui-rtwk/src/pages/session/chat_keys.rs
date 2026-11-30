//! The chat's key actions: `ChatKey`, each with the keys of the keymap the user's `tui.keymap`
//! resolved over the oracle's defaults (`RuntimeKeymap::defaults`: `app`, `chat`, `composer`
//! groups). Only the actions of the chat's hub role are here: those that open a screen, start
//! history search or switch a mode of the page. The keys of what a feature owns are the feature's
//! (`features::actions`, `ChatKey::Feature`); the rest (copy, clear terminal, interrupt of a
//! running turn, ...) belong to the widgets that own what they act on.
//!
//! A key is bound to `ChatKeyIntent(key)` (`Shortcuts`), the page's `Actions` ask `enabled` and
//! `run` while the key is down.

use rtwk::Cx;
use rtwk::focus::KeyPress;
use rtwk::provider::{read, select};

use codex_tui_core::commands::VoiceControl;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::keymap::actions::{
    CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE, CHAT_TOGGLE_VOICE,
    GLOBAL_FIND_TRANSCRIPT, GLOBAL_FOCUS_ACTIVITY, GLOBAL_OPEN_TRANSCRIPT, GLOBAL_OPEN_WARNINGS,
    GLOBAL_SELECT_TRANSCRIPT, GLOBAL_TOGGLE_RAW_OUTPUT, GLOBAL_TOGGLE_SIDE_CONVERSATION,
    PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::{ActionId, Keymap, fixed};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::ThreadModel;

use super::actions::refuses_parent_owned;
use super::open::open_warnings;
use super::transcript::find;
use crate::app::view::Hs;
use crate::features::{self, KeyCx};
use crate::widgets::thread_ui::{Input, ThreadUi};

/// What a key of the chat does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKey {
    /// The pager's close key returns the detailed transcript to compact mode.
    CloseTranscript,
    /// `cycle_collaboration_mode` (Shift+Tab, hardwired): Plan and Default in turn.
    CycleMode,
    /// `find_transcript` (F3): Find opens on the transcript the reader sees.
    Find,
    /// `focus_activity` (F4): the keys of a list walk the folds of the turn details.
    FocusActivity,
    /// `open_transcript` (Ctrl+T): the transcript shows its details, or goes back.
    OpenTranscript,
    /// The next allowed permission mode.
    PermissionNext,
    /// The previous allowed permission mode.
    PermissionPrevious,
    /// `toggle_raw_output` (Alt+R, the same as `/raw`).
    RawOutput,
    /// `select_transcript` (`leader [` by default): select mode on the transcript.
    Select,
    /// `toggle_side_conversation` (Ctrl+/ and its C0 byte).
    Side,
    /// The live voice call of this thread.
    Voice,
    /// The live call's microphone mute.
    VoiceMute,
    /// `open_warnings` (F2): the warnings viewer over the chat.
    Warnings,
    /// A key a feature owns (`features::actions`): its keymap action.
    Feature(ActionId),
}

impl ChatKey {
    /// The keymap action whose keys do it.
    pub fn id(self) -> ActionId {
        match self {
            ChatKey::CloseTranscript => PAGER_CLOSE_TRANSCRIPT,
            ChatKey::CycleMode => fixed::CYCLE_COLLABORATION_MODE,
            ChatKey::Find => GLOBAL_FIND_TRANSCRIPT,
            ChatKey::FocusActivity => GLOBAL_FOCUS_ACTIVITY,
            ChatKey::OpenTranscript => GLOBAL_OPEN_TRANSCRIPT,
            ChatKey::PermissionNext => CHAT_NEXT_PERMISSION_MODE,
            ChatKey::PermissionPrevious => CHAT_PREVIOUS_PERMISSION_MODE,
            ChatKey::RawOutput => GLOBAL_TOGGLE_RAW_OUTPUT,
            ChatKey::Select => GLOBAL_SELECT_TRANSCRIPT,
            ChatKey::Side => GLOBAL_TOGGLE_SIDE_CONVERSATION,
            ChatKey::Voice => CHAT_TOGGLE_VOICE,
            ChatKey::VoiceMute => VOICE_TOGGLE_VOICE_MUTE,
            ChatKey::Warnings => GLOBAL_OPEN_WARNINGS,
            ChatKey::Feature(id) => id,
        }
    }

    /// The other keymap actions whose keys do it too (the hardwired forms of a key: Ctrl+/ comes
    /// as a C0 byte without the kitty protocol).
    fn also(self) -> &'static [ActionId] {
        match self {
            ChatKey::Side => &[fixed::SIDE_CONVERSATION_BYTES],
            _ => &[],
        }
    }

    /// Whether the key is currently enabled (a disabled key passes on).
    pub fn enabled<S: 'static>(self, cx: &mut Cx<'_, S>) -> bool {
        match self {
            ChatKey::VoiceMute => {
                select::<ScreenStates, bool, _>(cx, |screens| screens.voice.has_control_owner())
            }
            _ => true,
        }
    }

    /// What the key does, from the page that bound it: `hs` is the door to the app, `ui` the
    /// controllers of the thread shown.
    pub fn run<S: 'static>(self, cx: &mut Cx<'_, S>, hs: &Hs, ui: &ThreadUi) {
        match self {
            ChatKey::CloseTranscript => ui.modes.switch_details(&ui.follow, ui.find.active(), true),
            ChatKey::CycleMode => {
                let thread = read::<ThreadModel, _>(cx);
                if !thread.read_only() && !refuses_parent_owned(cx, hs) {
                    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::CycleMode);
                    cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
                }
            }
            ChatKey::Find => {
                // a search lets go of the stop in focus (`begin_search`)
                let finder = find::finder(ui);
                ui.activity.leave();
                finder.begin(&ui.follow, &ui.selection);
            }
            ChatKey::FocusActivity => {
                // the details of the Ctrl+T transcript are all open: nothing to fold there
                if ui.modes.detailed() {
                    return;
                }
                // a selection ends where the focus begins
                if !ui.activity.focused() {
                    ui.selection.controller().clear();
                }
                ui.activity.begin();
            }
            ChatKey::OpenTranscript => {
                ui.modes.switch_details(&ui.follow, ui.find.active(), false);
            }
            ChatKey::PermissionNext => cycle_permissions(cx, hs, true),
            ChatKey::PermissionPrevious => cycle_permissions(cx, hs, false),
            ChatKey::RawOutput => {
                // the mode alone, where `/raw` says which one it is now
                let on = !read::<ScreenStates, _>(cx).chat.raw_output;
                cx.emit(&hs.screen, ScreenIntent::from(chat::Intent::RawOutput(on)));
            }
            ChatKey::Select => {
                // Find's own keys hold while it is open
                if ui.find.active() {
                    return;
                }
                ui.select.begin(&ui.follow);
                ui.modes.hold(Input::Select);
            }
            ChatKey::Side => {
                // the counterpart of the thread in use; nothing when there is none
                let thread = read::<ThreadModel, _>(cx).id().clone();
                let counterpart = read::<FeatureStates, _>(cx)
                    .side
                    .counterpart(&thread)
                    .cloned();
                if let Some(target) = counterpart {
                    cx.emit(&hs.open_thread, target);
                }
            }
            ChatKey::Voice => control_voice(cx, hs, VoiceControl::Toggle),
            ChatKey::VoiceMute => control_voice(cx, hs, VoiceControl::Mute),
            ChatKey::Warnings => open_warnings(cx),
            ChatKey::Feature(id) => {
                let thread = read::<ThreadModel, _>(cx).id().clone();
                let draft = super::composer::submission(ui);
                let mut say = |intent| {
                    cx.emit(&hs.intent, codex_tui_core::app::Intent::Feature(intent));
                };
                features::run_action(id, &mut KeyCx::new(&thread, &draft, &mut say));
            }
        }
    }
}

/// The next (or previous) allowed permission mode of the thread that received the key.
fn cycle_permissions<S: 'static>(cx: &mut Cx<'_, S>, hs: &Hs, forward: bool) {
    let thread = read::<ThreadModel, _>(cx).id().clone();
    cx.emit(
        &hs.thread_screen,
        (
            thread,
            ScreenThreadIntent::ApplyAdjacentPermissions { forward },
        ),
    );
}

/// Asks the app to control its live voice call, using this thread for a new call.
fn control_voice<S: 'static>(cx: &mut Cx<'_, S>, hs: &Hs, control: VoiceControl) {
    let thread = read::<ThreadModel, _>(cx);
    cx.emit(
        &hs.screen,
        ScreenIntent::Chat(chat::Intent::ControlVoice {
            thread: thread.id().clone(),
            control,
        }),
    );
}

/// Every key action of the chat, the catalogue's order first, the features' last.
const ALL: [ChatKey; 13] = [
    ChatKey::CloseTranscript,
    ChatKey::CycleMode,
    ChatKey::Find,
    ChatKey::FocusActivity,
    ChatKey::OpenTranscript,
    ChatKey::PermissionNext,
    ChatKey::PermissionPrevious,
    ChatKey::RawOutput,
    ChatKey::Select,
    ChatKey::Side,
    ChatKey::Voice,
    ChatKey::VoiceMute,
    ChatKey::Warnings,
];

/// The keys of the actions (the id's, then the `also` ids'), the keys of the features' last.
pub fn presses(keymap: &Keymap) -> Vec<(ChatKey, KeyPress)> {
    let mut keys = Vec::new();
    for key in ALL {
        for id in std::iter::once(key.id()).chain(key.also().iter().copied()) {
            keys.extend(
                crate::keymap::presses(keymap, id)
                    .into_iter()
                    .map(|p| (key, p)),
            );
        }
    }
    for action in features::actions() {
        for id in std::iter::once(action.id).chain(action.also.iter().copied()) {
            keys.extend(
                crate::keymap::presses(keymap, id)
                    .into_iter()
                    .map(|p| (ChatKey::Feature(action.id), p)),
            );
        }
    }
    keys
}
