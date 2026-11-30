//! The page's keys and what the chat's key actions do. The keys come from the keymap the user's
//! `tui.keymap` resolved over the oracle's defaults (`RuntimeKeymap::defaults`: `app`, `chat`,
//! `composer` groups); each source below yields the keys of the actions it binds, each bound to
//! the intent of its action (`intents.rs`). The page's `Shortcuts` lists them (a key the page
//! binds twice goes to the first), its `Actions` run the bodies, one fn per action.
//!
//! Only the actions of the chat's hub role are here: those that open a screen, start history
//! search or switch a mode of the page. The keys of what a feature owns are the feature's
//! (`features::actions`); the rest (copy, clear terminal, interrupt of a running turn, ...) belong
//! to the widgets that own what they act on.

use rtwk::focus::{AnyIntent, Intent, KeyCombo, KeyPress, Shortcuts};
use rtwk::{AnyWidget, Cx};
use rtwk::provider::{read, select};

use codex_tui_core::commands::VoiceControl;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::keymap::actions::{
    CHAT_INTERRUPT_TURN, CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE,
    CHAT_TOGGLE_VOICE, GLOBAL_FIND_TRANSCRIPT, GLOBAL_FOCUS_ACTIVITY, GLOBAL_OPEN_TRANSCRIPT,
    GLOBAL_OPEN_WARNINGS, GLOBAL_SELECT_TRANSCRIPT, GLOBAL_TOGGLE_RAW_OUTPUT,
    GLOBAL_TOGGLE_SIDE_CONVERSATION, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::{ActionId, Keymap, fixed};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::ThreadModel;

use super::actions::refuses_parent_owned;
use super::intents::*;
use super::open::open_warnings;
use super::page_actions::hs;
use super::transcript::find;
use crate::app::view::Hs;
use crate::features::{self, KeyCx};
use crate::widgets::thread_ui::{Input, ThreadUi};

/// The keys of an action's ids, each bound to `intent`.
fn bound<T: Intent + PartialEq + Clone>(
    keymap: &Keymap,
    ids: &[ActionId],
    intent: T,
) -> Vec<(KeyPress, AnyIntent)> {
    let intent = AnyIntent::new(intent);
    ids.iter()
        .flat_map(|id| crate::keymap::presses(keymap, *id))
        .map(|key| (key, intent.clone()))
        .collect()
}

/// The hardwired keys (Ctrl+C and Ctrl+D, Esc, Tab, the debug key, the transcript's page and edge
/// keys). The debug key waits while it begins a leader chord.
pub fn fixed_keys(keymap: &Keymap, workspace: bool) -> Vec<(KeyPress, AnyIntent)> {
    let mut keys = bound(keymap, &[fixed::INTERRUPT_OR_QUIT], InterruptIntent);
    keys.extend(bound(keymap, &[fixed::QUIT_ON_EMPTY], QuitIntent));
    keys.extend(bound(keymap, &[fixed::ESCAPE], EscapeIntent));
    let mut debug = bound(keymap, &[fixed::DEBUG_KEY], DebugMenuIntent);
    debug.retain(|(key, _)| !super::composer::chords::is_any_chord_prefix(keymap, workspace, key));
    keys.extend(debug);
    keys.extend(bound(
        keymap,
        &[fixed::TRANSCRIPT_PAGE_UP],
        ScrollIntent(Scroll::Page(-1)),
    ));
    keys.extend(bound(
        keymap,
        &[fixed::TRANSCRIPT_PAGE_DOWN],
        ScrollIntent(Scroll::Page(1)),
    ));
    let top = [fixed::TRANSCRIPT_TOP, fixed::TRANSCRIPT_TOP_ALT];
    keys.extend(bound(keymap, &top, ScrollIntent(Scroll::Top)));
    let latest = [fixed::TRANSCRIPT_LATEST, fixed::TRANSCRIPT_LATEST_ALT];
    keys.extend(bound(keymap, &latest, ScrollIntent(Scroll::Latest)));
    keys.extend(bound(keymap, &[fixed::TAB], QueueDraftIntent));
    keys
}

/// The keys of the chat's key actions, the permission modes before the voice call (a key both
/// name cycles permissions) and the features' last. The pager's close key is not here: the leader
/// chords and the transcript's mode layers raise it.
pub fn chat_keys(keymap: &Keymap) -> Vec<(KeyPress, AnyIntent)> {
    let mut keys = bound(keymap, &[GLOBAL_FIND_TRANSCRIPT], FindIntent);
    keys.extend(bound(keymap, &[GLOBAL_FOCUS_ACTIVITY], FocusActivityIntent));
    keys.extend(bound(
        keymap,
        &[GLOBAL_OPEN_TRANSCRIPT],
        OpenTranscriptIntent,
    ));
    keys.extend(bound(
        keymap,
        &[GLOBAL_SELECT_TRANSCRIPT],
        SelectTranscriptIntent,
    ));
    keys.extend(bound(
        keymap,
        &[fixed::CYCLE_COLLABORATION_MODE],
        CycleModeIntent,
    ));
    keys.extend(bound(
        keymap,
        &[CHAT_NEXT_PERMISSION_MODE],
        PermissionsIntent(true),
    ));
    keys.extend(bound(
        keymap,
        &[CHAT_PREVIOUS_PERMISSION_MODE],
        PermissionsIntent(false),
    ));
    keys.extend(bound(keymap, &[GLOBAL_TOGGLE_RAW_OUTPUT], RawOutputIntent));
    // Ctrl+/ comes as a C0 byte without the kitty protocol
    let side = [
        GLOBAL_TOGGLE_SIDE_CONVERSATION,
        fixed::SIDE_CONVERSATION_BYTES,
    ];
    keys.extend(bound(keymap, &side, SideIntent));
    keys.extend(bound(keymap, &[CHAT_TOGGLE_VOICE], VoiceIntent));
    keys.extend(bound(keymap, &[GLOBAL_OPEN_WARNINGS], WarningsIntent));
    for action in features::actions() {
        let ids: Vec<ActionId> = std::iter::once(action.id)
            .chain(action.also.iter().copied())
            .collect();
        keys.extend(bound(keymap, &ids, FeatureKeyIntent(action.id)));
    }
    keys
}

/// The keys that win over the page's while their action is enabled and pass on while it is not:
/// the configured turn binding (but the physical Escape, which runs the ladder) and the live
/// call's microphone mute.
pub fn overriding_keys(keymap: &Keymap) -> Vec<(KeyPress, AnyIntent)> {
    let escape = crate::keymap::presses(keymap, fixed::ESCAPE);
    let mut keys = bound(keymap, &[CHAT_INTERRUPT_TURN], InterruptTurnIntent);
    keys.retain(|(key, _)| !escape.contains(key));
    keys.extend(bound(keymap, &[VOICE_TOGGLE_VOICE_MUTE], VoiceMuteIntent));
    keys
}

/// Whether the live call has a microphone to mute (the mute key is the call's, else it passes on).
pub fn voice_mutable<S: 'static>(cx: &mut Cx<'_, S>) -> bool {
    select::<ScreenStates, bool, _>(cx, |screens| screens.voice.has_control_owner())
}

/// `find_transcript`: a search lets go of the stop in focus (`begin_search`).
pub fn find(ui: &ThreadUi) {
    let finder = find::finder(ui);
    ui.activity.leave();
    finder.begin(&ui.follow, &ui.selection);
}

/// `focus_activity`: the details of the Ctrl+T transcript are all open, nothing to fold there.
pub fn focus_activity(ui: &ThreadUi) {
    if ui.modes.detailed() {
        return;
    }
    // a selection ends where the focus begins
    if !ui.activity.focused() {
        ui.selection.controller().clear();
    }
    ui.activity.begin();
}

/// `open_transcript`: the transcript shows its details, or goes back.
pub fn open_transcript(ui: &ThreadUi) {
    ui.modes.switch_details(&ui.follow, ui.find.active(), false);
}

/// The pager's close key: the detailed transcript back to compact mode.
pub fn close_transcript(ui: &ThreadUi) {
    ui.modes.switch_details(&ui.follow, ui.find.active(), true);
}

/// `select_transcript`: select mode on the transcript (Find's own keys hold while it is open).
pub fn select_transcript(ui: &ThreadUi) {
    if ui.find.active() {
        return;
    }
    ui.select.begin(&ui.follow);
    ui.modes.hold(Input::Select);
}

/// `cycle_collaboration_mode`: Plan and Default in turn.
pub fn cycle_mode<S: 'static>(cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    let thread = read::<ThreadModel, _>(cx);
    if !thread.read_only() && !refuses_parent_owned(cx, &hs) {
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::CycleMode);
        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
    }
}

/// The next (or previous) allowed permission mode of the thread that received the key.
pub fn permissions<S: 'static>(cx: &mut Cx<'_, S>, forward: bool) {
    let hs = hs(cx);
    let thread = read::<ThreadModel, _>(cx).id().clone();
    let intent = ScreenThreadIntent::ApplyAdjacentPermissions { forward };
    cx.emit(&hs.thread_screen, (thread, intent));
}

/// `toggle_raw_output`: the mode alone, where `/raw` says which one it is now.
pub fn raw_output<S: 'static>(cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    let on = !read::<ScreenStates, _>(cx).chat.raw_output;
    cx.emit(&hs.screen, ScreenIntent::from(chat::Intent::RawOutput(on)));
}

/// `toggle_side_conversation`: the counterpart of the thread in use; nothing when there is none.
pub fn side<S: 'static>(cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    let thread = read::<ThreadModel, _>(cx).id().clone();
    let counterpart = read::<FeatureStates, _>(cx)
        .side
        .counterpart(&thread)
        .cloned();
    if let Some(target) = counterpart {
        cx.emit(&hs.open_thread, target);
    }
}

/// Asks the app to control its live voice call, using this thread for a new call.
pub fn voice<S: 'static>(cx: &mut Cx<'_, S>, control: VoiceControl) {
    let hs = hs(cx);
    let thread = read::<ThreadModel, _>(cx).id().clone();
    let intent = chat::Intent::ControlVoice { thread, control };
    cx.emit(&hs.screen, ScreenIntent::Chat(intent));
}

/// `open_warnings`: the warnings viewer over the chat.
pub fn warnings<S: 'static>(cx: &mut Cx<'_, S>) {
    open_warnings(cx);
}

/// A key a feature owns: its action runs with the draft as it stands.
pub fn feature<S: 'static>(cx: &mut Cx<'_, S>, ui: &ThreadUi, id: ActionId) {
    let hs: std::rc::Rc<Hs> = hs(cx);
    let thread = read::<ThreadModel, _>(cx).id().clone();
    let draft = super::composer::submission(ui);
    let mut say = |intent| {
        cx.emit(&hs.intent, codex_tui_core::app::Intent::Feature(intent));
    };
    features::run_action(id, &mut KeyCx::new(&thread, &draft, &mut say));
}

/// The selection's keys while Find holds a match: the query's field has the focus, not the
/// composer, so the composer's layers do not see them (the action says when they are the page's).
pub(super) fn found_layer(child: AnyWidget) -> AnyWidget {
    use super::transcript::selection::Key;
    let table: [(&[&str], Key); 3] = [
        (crate::keymap::COPY_KEYS, Key::Copy),
        (&["enter"], Key::CopyAndFollow),
        (&["esc"], Key::Clear),
    ];
    let bound = table.iter().flat_map(|(names, key)| {
        names
            .iter()
            .filter_map(|name| KeyCombo::parse(name).ok())
            .map(|combo| (combo, AnyIntent::new(FoundIntent(*key))))
    });
    Shortcuts::combos(bound, child).into()
}
