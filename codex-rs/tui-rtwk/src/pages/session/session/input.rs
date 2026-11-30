//! Input routing of the page: transcript/mode handlers on the composer node (presets, activity,
//! Find, copy, select, browse, mouse selection, detailed close, single-key workspace shortcuts)
//! and the page-level `Focus` / `KeyBindings` bindings. Draft-level keys (`?`, `←`, `Ctrl+D`,
//! pager/jump, banner digits/Esc, edit-queued, Enter repeats) live in `composer::draft_keys`;
//! editor and leader chords live in `composer::chords`.

use std::rc::Rc;

use rtwk::focus::{Focus, KeyBindings, KeyEventResult, KeyPress};
use rtwk::gestures::MouseTracker;
use rtwk::provider::Provider;
use rtwk::{AnyWidget, Cx, Key};

use codex_tui_core::keymap::actions::{
    CHAT_INTERRUPT_TURN, CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE,
    CHAT_TOGGLE_VOICE, GLOBAL_OPEN_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::fixed;

use crate::keymap::press::PaneActivationGuard;
use crate::keymap::{chords_of, pressed_fixed};
use crate::pages::session::composer::chords;
use crate::pages::session::key_actions::KeyAction;
use crate::pages::session::key_actions::voice_mute::VoiceMute;
use crate::pages::session::keys;
use crate::pages::session::live::browse::{self, Browse};
use crate::pages::session::live::provider_error;
use crate::pages::session::transcript::activity_focus::Step as ActivityStep;
use crate::pages::session::transcript::copy::Step as CopyStep;
use crate::pages::session::transcript::select::Step;
use crate::pages::session::transcript::selection::Key as SelectionKey;
use crate::pages::session::transcript::{self, find};
use crate::sheets::select::hud::Step as PresetStep;
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::{Input, ThreadUi};

use super::frame::Frame;
use super::{ChatMsg, ChatState, Presentation};

pub(super) fn may_close_transcript(ui: &ThreadUi) -> bool {
    ui.modes.detailed()
        && !ui.modes.browsing()
        && ui.input() == Input::Plain
        && !ui.selection.held()
        && !ui.select.extending()
        && !ui.activity.focused()
}

/// Installs the page's mode key handlers (presets, activity, Find, copy, select, browse,
/// selection, detailed close, workspace single keys) on the composer's `FocusNode`.
pub(super) fn install(state: &mut ChatState, workspace: bool, cx: &mut Cx<'_, ChatState>) {
    let send = cx.local_sender();
    let thread_ui = state.ui.clone();
    let mouse = MouseTracker::of(cx);
    let banner = state.banner.clone();
    let keymap = state.keymap.clone();
    let activation = Provider::<PaneActivationGuard>::maybe_of(cx, false);
    state.node.set_on_key_event(Some(Rc::new(move |_, key| {
        if let Some(activation) = &activation {
            activation.fresh(&key);
        }
        // the menu of `/presets` is open: its keys come first, any other key closes it and goes on
        // to the field (`handle_quick_dial_menu`)
        if banner.quick_menu.get() {
            let pressed = PresetStep::of(&key);
            if pressed != PresetStep::Hold {
                send(ChatMsg::Presets(pressed));
            }
            return if pressed.is_taken() {
                KeyEventResult::Handled
            } else {
                KeyEventResult::Ignored
            };
        }
        // a match being read (Find accepted): `Ctrl+P`, `Ctrl+N`, Enter (swallowed), Esc and
        // `Ctrl+C` are Find's (`handle_search_key`), whatever the composer holds
        let ui = thread_ui.borrow().clone();
        let (finder, activity, copier, caret) = (&ui.find, &ui.activity, &ui.copy, &ui.select);
        let (modes, selection) = (&ui.modes, &ui.selection);
        // a fold or a cell of the transcript in focus (F4): the keys of a list, any other key lets
        // go of it and goes on to the field (`handle_disclosure_key`). They come before Find's
        // while a match is read, and not while its query is edited.
        if finder.mode() != FindMode::Editing
            && !modes.detailed()
            && let Some(step) = activity.key(&keymap.borrow(), &key)
        {
            return match step {
                ActivityStep::Taken => KeyEventResult::Handled,
                ActivityStep::Left => KeyEventResult::Ignored,
            };
        }
        if let Some(step) = find_selection_key(&ui, &key) {
            send(ChatMsg::Selection(step));
            return KeyEventResult::Handled;
        }
        if finder.reading()
            && let Some(taken) = find::key(finder.mode(), &key)
            && finder.take(taken)
        {
            return KeyEventResult::Handled;
        }
        // copy mode (`/copy`): its keys are the only ones there are, whatever the composer holds
        // (`handle_copy_mode_key`: a key that is none of its own does nothing)
        if copier.active()
            && !finder.active()
            && let Some(step) = copier.key(&key)
        {
            match step {
                CopyStep::Moved => {}
                CopyStep::Copy => {
                    // the target is what the area selects: the copy sends it, and the target's
                    // own source where it has one (`copying` keeps it for that copy)
                    copier.copying();
                    send(ChatMsg::Selection(SelectionKey::CopyAndFollow));
                    modes.hold(Input::Plain);
                }
                CopyStep::Exit => {
                    copier.end(selection);
                    if let Some(follow) = copier.reader() {
                        follow.jump_to_latest();
                    }
                    modes.hold(Input::Plain);
                }
                CopyStep::Page(pages) => send(ChatMsg::Page(pages)),
            }
            return KeyEventResult::Handled;
        }
        // select mode: the caret's keys come before the field's, while Find is not asking
        // (`handle_select_mode_key`); a key of the mode ends here, one that is not goes on
        if caret.take(
            &keymap.borrow(),
            &key,
            selection,
            finder,
            &|step| match step {
                Step::Copy => send(ChatMsg::Selection(SelectionKey::Copy)),
                Step::CopyAndFollow => {
                    send(ChatMsg::Selection(SelectionKey::CopyAndFollow));
                    modes.hold(Input::Plain);
                }
                Step::Exit => modes.hold(Input::Plain),
                Step::Moved | Step::Find => {}
            },
        ) {
            return KeyEventResult::Handled;
        }
        // browsing the prompts: its keys come first, any other key ends it and goes on to the
        // field (a prefix of `open_transcript` passes through to the leader `Shortcuts` layer)
        if modes.browsing() {
            let opens = chords_of(&keymap.borrow(), GLOBAL_OPEN_TRANSCRIPT);
            let chord = opens.iter().any(|(prefix, _)| prefix.accepts_press(&key));
            if !chord {
                match browse::key(&keymap.borrow(), &key) {
                    Some(step) => {
                        send(ChatMsg::Browse(step));
                        return KeyEventResult::Handled;
                    }
                    None => send(ChatMsg::Browse(Browse::Leave)),
                }
            }
        }
        // The mouse range owns arrows as well as its copy and clear keys while it is held.
        if !finder.active() && caret.extend(&key, selection) {
            return KeyEventResult::Handled;
        }
        if !caret.active()
            && (selection.held() || caret.extending())
            && let Some(step) = transcript::selection::key(&key)
        {
            send(ChatMsg::Selection(step));
            return KeyEventResult::Handled;
        }
        if let Some(mouse) = &mouse
            && selection.owns_pointer_point(mouse.presses())
        {
            let step = transcript::selection::key(&key);
            if step != Some(SelectionKey::CopyAndFollow) {
                selection.clear_pointer_point();
            }
            if matches!(
                step,
                Some(SelectionKey::CopyAndFollow | SelectionKey::Clear)
            ) {
                return KeyEventResult::Handled;
            }
        }
        // A detailed reader's close belongs to it before ordinary chat shortcuts. Plain Esc
        // still goes through the editor and the page's Escape ladder.
        let may_close = modes.detailed()
            && !modes.browsing()
            && !finder.active()
            && !copier.active()
            && !caret.active()
            && !caret.extending()
            && !selection.held()
            && !activity.focused();
        if may_close
            && !pressed_fixed(fixed::ESCAPE, &key)
            && crate::keymap::pressed(&keymap.borrow(), PAGER_CLOSE_TRANSCRIPT, &key)
        {
            send(ChatMsg::Action(keys::Action::CloseTranscript));
            return KeyEventResult::Handled;
        }
        if workspace && let Some(action) = super::super::side_pane::single(&keymap.borrow(), &key) {
            send(ChatMsg::Workspace(action));
            return KeyEventResult::Handled;
        }
        KeyEventResult::Ignored
    })));
}

fn find_selection_key(ui: &ThreadUi, key: &KeyPress) -> Option<SelectionKey> {
    if ui.find.paused() && !ui.select.active() {
        transcript::selection::key(key)
    } else {
        None
    }
}

/// The page's focus over `page`: the keys the page binds (interrupt, quit, Esc, the debug key,
/// the transcript's pages, Tab's queue, the read-only thread's and the provider lock's keys, the
/// chat's actions), keyed by the two states that change which of them are bound.
pub(super) fn focus(
    state: &ChatState,
    cx: &mut Cx<'_, ChatState>,
    frame: &Frame,
    presentation: Presentation,
    page: AnyWidget,
) -> AnyWidget {
    let (thread, keymap) = (&frame.thread, &frame.keymap);
    let thread_ui = state.ui.clone();
    let find_keymap = keymap.clone();
    let send = cx.local_sender();
    let workspace = presentation != Presentation::Solo;
    // The Find field is a sibling of the composer. Its selection keys reach this common ancestor.
    let mut focus = Focus::new(page).on_key_event(move |_, key| {
        let ui = thread_ui.borrow();
        if let Some(step) = find_selection_key(&ui, &key) {
            send(ChatMsg::Selection(step));
            KeyEventResult::Handled
        } else if ui.find.mode() == FindMode::Editing
            && crate::keymap::pressed(&find_keymap, PAGER_CLOSE_TRANSCRIPT, &key)
        {
            // The query has first use of the key, including an editor binding or typed text.
            // A key it did not use must not close the reader or reach a colliding chat action.
            KeyEventResult::Handled
        } else {
            KeyEventResult::Ignored
        }
    });
    for (id, msg) in [
        (fixed::INTERRUPT_OR_QUIT, ChatMsg::CtrlC),
        (fixed::QUIT_ON_EMPTY, ChatMsg::CtrlD),
        (fixed::ESCAPE, ChatMsg::Escape),
        (fixed::DEBUG_KEY, ChatMsg::DebugMenu),
        (fixed::TRANSCRIPT_PAGE_UP, ChatMsg::Page(-1)),
        (fixed::TRANSCRIPT_PAGE_DOWN, ChatMsg::Page(1)),
        (fixed::TRANSCRIPT_TOP, ChatMsg::Beginning),
        (fixed::TRANSCRIPT_TOP_ALT, ChatMsg::Beginning),
        (fixed::TRANSCRIPT_LATEST, ChatMsg::Latest),
        (fixed::TRANSCRIPT_LATEST_ALT, ChatMsg::Latest),
    ] {
        for key in crate::keymap::presses(keymap, id) {
            if workspace && super::super::side_pane::claims_key(keymap, &key) {
                continue;
            }
            // A key configured as a chord prefix belongs to the Shortcuts layer, not the dev menu.
            if id == fixed::DEBUG_KEY && chords::is_any_chord_prefix(keymap, workspace, &key) {
                continue;
            }
            // A configured turn binding wins over page-level shortcuts such as the debug key.
            // Physical Escape still runs the overlay and editor precedence in ChatState::escape.
            if id != fixed::ESCAPE
                && thread.can_interrupt()
                && crate::keymap::pressed(keymap, CHAT_INTERRUPT_TURN, &key)
            {
                continue;
            }
            focus = focus.bind(key, cx.send(msg.clone()));
        }
    }
    // Tab queues while a task runs and submits otherwise, but not a
    // shell command (`queue_keys` in `handle_key_event_without_popup`).
    if (thread.task_running() || !state.draft_shell)
        && !state.draft_empty
        && frame.searching.is_none()
    {
        for key in crate::keymap::presses(keymap, fixed::TAB) {
            focus = focus.bind(key, cx.send(ChatMsg::QueueDraft));
        }
    }
    if thread.read_only() {
        focus = focus.can_request_focus(true).autofocus();
        for (id, msg) in [
            (fixed::RETRY_WRITER, ChatMsg::RetryWriter),
            (fixed::FORK_WRITER, ChatMsg::ForkWriter),
            (fixed::QUIT_READ_ONLY, ChatMsg::QuitReadOnly),
        ] {
            for key in crate::keymap::presses(keymap, id) {
                focus = focus.bind(key, cx.send(msg.clone()));
            }
        }
    }
    if frame.provider.is_some() {
        focus = focus.can_request_focus(true).autofocus();
        for (key, msg) in provider_error::keys(keymap, frame.can_continue) {
            focus = focus.bind(key, cx.send(msg));
        }
    }
    let voice_controls = VoiceMute::enabled(cx);
    for (action, key) in keys::presses(keymap) {
        if workspace && super::super::side_pane::claims_key(keymap, &key) {
            continue;
        }
        if action == keys::Action::CloseTranscript {
            continue;
        }
        if action.id() == CHAT_TOGGLE_VOICE
            && [CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE]
                .into_iter()
                .any(|id| crate::keymap::pressed(keymap, id, &key))
        {
            continue;
        }
        if action.id() == VOICE_TOGGLE_VOICE_MUTE {
            if !voice_controls {
                continue;
            }
        } else if voice_controls && crate::keymap::pressed(keymap, VOICE_TOGGLE_VOICE_MUTE, &key) {
            continue;
        }
        focus = focus.bind(key, cx.send(ChatMsg::Action(action)));
    }
    AnyWidget::from(focus).with_key(Key::value((thread.read_only(), frame.provider.is_some())))
}

/// The footer's entries are these bindings' hints: every key it shows is bound here.
pub(super) fn hints(cx: &mut Cx<'_, ChatState>, frame: &Frame, focus: AnyWidget) -> AnyWidget {
    use codex_tui_core::screens::select::reasoning::Direction;
    let (keymap, pages) = (&frame.keymap, frame.strings.pages);
    // Shift+Left is the edit-queued key before it is Left's agents (the chat's own keys first)
    let mut keys = crate::keymap::bindings(
        keymap,
        codex_tui_core::keymap::actions::CHAT_EDIT_QUEUED_MESSAGE,
        &cx.send(ChatMsg::EditQueued),
    );
    keys.push(("left".to_string(), cx.send(ChatMsg::Agents)));
    keys.push((pages.key_shortcuts.to_string(), cx.send(ChatMsg::Shortcuts)));
    keys.extend(crate::keymap::bindings(
        keymap,
        codex_tui_core::keymap::actions::CHAT_DECREASE_REASONING_EFFORT,
        &cx.send(ChatMsg::Reasoning(Direction::Lower)),
    ));
    keys.extend(crate::keymap::bindings(
        keymap,
        codex_tui_core::keymap::actions::CHAT_INCREASE_REASONING_EFFORT,
        &cx.send(ChatMsg::Reasoning(Direction::Raise)),
    ));
    if frame.thread.can_interrupt() {
        let escape = crate::keymap::names(keymap, fixed::ESCAPE);
        keys.extend(
            crate::keymap::bindings(keymap, CHAT_INTERRUPT_TURN, &cx.send(ChatMsg::Interrupt))
                .into_iter()
                .filter(|(key, _)| !escape.contains(key)),
        );
    }
    KeyBindings::new(crate::keymap::first_of_each(keys), focus)
        .hints([
            ("left", pages.hint_agents),
            (pages.key_shortcuts, pages.hint_shortcuts),
        ])
        .into()
}
