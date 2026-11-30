//! The chat's key actions (the catalogue's `open_transcript`, `find_transcript`, `open_warnings`,
//! `toggle_voice`, `toggle_side_conversation` and `toggle_raw_output`, and the hardwired
//! `cycle_collaboration_mode`), each with the keys of the keymap the user's `tui.keymap` resolved
//! over the oracle's defaults (`RuntimeKeymap::defaults`: `app`, `chat`, `composer` groups). Only
//! the actions of the chat's hub role are here: those that open a screen, start history search or
//! switch a mode of the page. The keys of what a feature owns are the feature's (`FeatureView::
//! actions`, `ChatAction::Feature`); the rest (copy, clear terminal, interrupt of a running turn,
//! ...) belong to the slices that own what they act on.

use rtwk::Cx;
use rtwk::focus::KeyPress;
use rtwk::provider::read;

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
use super::session_page::ChatState;
use super::transcript::{activity_focus, find, select as caret};
use super::transcript_pane::{DetailAction, change_details};
use crate::app::view::Hs;
use crate::features::{self, KeyCx};
use crate::widgets::thread_ui::{Input, ThreadUi};

/// What a key of the chat does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatAction {
    CloseTranscript,
    CycleMode,
    Find,
    FocusActivity,
    OpenTranscript,
    PermissionNext,
    PermissionPrevious,
    RawOutput,
    Select,
    Side,
    Voice,
    VoiceMute,
    Warnings,
    /// A key a feature owns (`FeatureView::actions`): its keymap action.
    Feature(ActionId),
}

const PAGE: [ChatAction; 13] = [
    ChatAction::CloseTranscript,
    ChatAction::CycleMode,
    ChatAction::Find,
    ChatAction::FocusActivity,
    ChatAction::OpenTranscript,
    ChatAction::PermissionNext,
    ChatAction::PermissionPrevious,
    ChatAction::RawOutput,
    ChatAction::Select,
    ChatAction::Side,
    ChatAction::Voice,
    ChatAction::VoiceMute,
    ChatAction::Warnings,
];

impl ChatAction {
    /// The keymap action whose keys do it.
    pub fn id(self) -> ActionId {
        match self {
            ChatAction::CloseTranscript => PAGER_CLOSE_TRANSCRIPT,
            ChatAction::CycleMode => fixed::CYCLE_COLLABORATION_MODE,
            ChatAction::Find => GLOBAL_FIND_TRANSCRIPT,
            ChatAction::FocusActivity => GLOBAL_FOCUS_ACTIVITY,
            ChatAction::OpenTranscript => GLOBAL_OPEN_TRANSCRIPT,
            ChatAction::PermissionNext => CHAT_NEXT_PERMISSION_MODE,
            ChatAction::PermissionPrevious => CHAT_PREVIOUS_PERMISSION_MODE,
            ChatAction::RawOutput => GLOBAL_TOGGLE_RAW_OUTPUT,
            ChatAction::Select => GLOBAL_SELECT_TRANSCRIPT,
            ChatAction::Side => GLOBAL_TOGGLE_SIDE_CONVERSATION,
            ChatAction::Voice => CHAT_TOGGLE_VOICE,
            ChatAction::VoiceMute => VOICE_TOGGLE_VOICE_MUTE,
            ChatAction::Warnings => GLOBAL_OPEN_WARNINGS,
            ChatAction::Feature(id) => id,
        }
    }

    /// What the key does, from the page that bound it.
    pub fn run(self, cx: &mut Cx<'_, ChatState>, hs: &Hs, ui: &ThreadUi) {
        let thread = read::<ThreadModel, _>(cx);
        match self {
            ChatAction::CloseTranscript => change_details(cx, ui, DetailAction::Close),
            ChatAction::OpenTranscript => change_details(cx, ui, DetailAction::Toggle),
            ChatAction::CycleMode => {
                if !thread.read_only() && !refuses_parent_owned(cx, hs) {
                    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::CycleMode);
                    cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
                }
            }
            ChatAction::Find => {
                // a search lets go of the stop in focus (`begin_search`)
                let finder = find::finder(ui);
                activity_focus::of(&finder).leave();
                finder.begin(&ui.follow, &ui.selection);
            }
            ChatAction::FocusActivity => {
                // the details of the Ctrl+T transcript are all open: nothing to fold there
                if ui.modes.detailed() {
                    return;
                }
                let activity = activity_focus::of(&ui.find);
                if !activity.focused() {
                    ui.selection.controller().clear();
                }
                activity.begin();
            }
            ChatAction::PermissionNext | ChatAction::PermissionPrevious => {
                let forward = self == ChatAction::PermissionNext;
                let intent = ScreenThreadIntent::ApplyAdjacentPermissions { forward };
                cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
            }
            ChatAction::RawOutput => {
                let on = !read::<ScreenStates, _>(cx).chat.raw_output;
                cx.emit(&hs.screen, ScreenIntent::from(chat::Intent::RawOutput(on)));
            }
            ChatAction::Select => {
                // Find's own keys hold while it is open
                if !ui.find.active() {
                    caret::of(&ui.find).begin(&ui.follow);
                    ui.modes.hold(Input::Select);
                }
            }
            ChatAction::Side => {
                let counterpart = read::<FeatureStates, _>(cx)
                    .side
                    .counterpart(thread.id())
                    .cloned();
                if let Some(target) = counterpart {
                    cx.emit(&hs.open_thread, target);
                }
            }
            ChatAction::Voice | ChatAction::VoiceMute => {
                let control = if self == ChatAction::Voice {
                    VoiceControl::Toggle
                } else {
                    VoiceControl::Mute
                };
                let intent = chat::Intent::ControlVoice {
                    thread: thread.id().clone(),
                    control,
                };
                cx.emit(&hs.screen, ScreenIntent::Chat(intent));
            }
            ChatAction::Warnings => open_warnings(cx),
            ChatAction::Feature(id) => {
                let draft = super::composer::submission(ui);
                let mut say = |intent| {
                    cx.emit(&hs.intent, codex_tui_core::app::Intent::Feature(intent));
                };
                features::run_action(id, &mut KeyCx::new(thread.id(), &draft, &mut say));
            }
        }
    }
}

/// The keys of the actions, in the order of the list (the hardwired C0 form of the side key
/// with it), the keys of the features' last.
pub fn presses(keymap: &Keymap) -> Vec<(ChatAction, KeyPress)> {
    let own = PAGE.into_iter().flat_map(|action| {
        let also: &[ActionId] = if action == ChatAction::Side {
            &[fixed::SIDE_CONVERSATION_BYTES]
        } else {
            &[]
        };
        std::iter::once((action, action.id())).chain(also.iter().map(move |id| (action, *id)))
    });
    let features = features::actions().into_iter().flat_map(|feature| {
        std::iter::once(feature.id)
            .chain(feature.also.iter().copied())
            .map(move |id| (ChatAction::Feature(feature.id), id))
    });
    own.chain(features)
        .flat_map(|(action, id)| {
            crate::keymap::presses(keymap, id)
                .into_iter()
                .map(move |key| (action, key))
        })
        .collect()
}
