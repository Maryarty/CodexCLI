//! The bindings of the page: the keys its focus binds (interrupt, quit, Esc, the debug key, the
//! transcript's pages, Tab's queue, the read-only thread's and the provider lock's keys, the
//! chat's actions), keyed by the two states that change which of them are bound, and the footer's
//! hints, one `KeyBindings` over it. The keys the page sees before the field are `FieldKeys`'.

use rtwk::binding::InputListener;
use rtwk::focus::{Focus, KeyBindings, KeyEventResult, KeyPress};
use rtwk::layout::Stack;
use rtwk::provider::Provider;
use rtwk::{AnyWidget, Cx, Key};
use rtwk_core::input::{InputEvent, KeyKind};

use codex_tui_core::keymap::actions::{
    CHAT_INTERRUPT_TURN, CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE,
    CHAT_TOGGLE_VOICE, COMPOSER_SUBMIT, PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::fixed;

use crate::keymap::press::PaneActivationGuard;
use crate::pages::session::keys::{self, ChatAction};
use crate::pages::session::live::provider_error;
use crate::pages::session::transcript::activity_focus;
use crate::pages::session::transcript::selection::Key as SelectionKey;
use crate::pages::session::transcript::{self, select as caret};
use crate::widgets::finder::{Finder, Mode as FindMode};
use crate::widgets::thread_ui::{Input, ThreadUi};

use super::frame::Frame;
use super::{ChatMsg, ChatState, Presentation};

pub(super) fn find_selection_key(finder: &Finder, key: &KeyPress) -> Option<SelectionKey> {
    if finder.paused() && !caret::of(finder).active() {
        transcript::selection::key(key)
    } else {
        None
    }
}

/// The page's focus over `page`: the keys the page binds (interrupt, quit, Esc, the debug key,
/// the transcript's pages, Tab's queue, the read-only thread's and the provider lock's keys, the
/// chat's actions), keyed by the two states that change which of them are bound. The voice keys
/// are the mute key's while a voice control owns them.
pub(super) fn focus(
    state: &ChatState,
    cx: &mut Cx<'_, ChatState>,
    frame: &Frame,
    ui: &ThreadUi,
    presentation: Presentation,
    voice_controls: bool,
    page: Stack,
) -> AnyWidget {
    let (thread, keymap) = (&frame.thread, &frame.keymap);
    let finder = ui.find.clone();
    let find_keymap = keymap.clone();
    let send = cx.local_sender();
    // The Find field is a sibling of the composer. Its selection keys reach this common ancestor.
    let mut focus = Focus::new(page).on_key_event(move |_, key| {
        if let Some(step) = find_selection_key(&finder, &key) {
            send(ChatMsg::Selection(step));
            KeyEventResult::Handled
        } else if finder.mode() == FindMode::Editing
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
            if presentation != Presentation::Solo
                && super::super::side_pane::claims_key(keymap, &key)
            {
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
    for (action, key) in keys::presses(keymap) {
        if presentation != Presentation::Solo && super::super::side_pane::claims_key(keymap, &key) {
            continue;
        }
        if action == ChatAction::CloseTranscript {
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
        focus = focus.bind(key, cx.send(ChatMsg::Key(action)));
    }
    let focus =
        AnyWidget::from(focus).with_key(Key::value((thread.read_only(), frame.provider.is_some())));
    let ui = ui.clone();
    let node = state.node.clone();
    let menu = state.banner.quick_menu.clone();
    let submit_on_enter = crate::keymap::press_for(fixed::ENTER)
        .is_some_and(|key| crate::keymap::pressed(keymap, COMPOSER_SUBMIT, &key));
    let activation = Provider::<PaneActivationGuard>::maybe_of(cx, false);
    // Ordinary Enter returns an empty composer to the latest row. The native
    // focus path treats repeats as presses, so filter this gesture before it.
    InputListener::with_raw_key_repeats(focus, move |event| {
        let InputEvent::Key(key) = event else {
            return false;
        };
        if activation
            .as_ref()
            .is_some_and(|guard| guard.suppresses(key))
            && node.has_primary_focus()
        {
            return true;
        }
        key.kind == KeyKind::Repeat
            && submit_on_enter
            && crate::keymap::event_is_fixed(fixed::ENTER, key)
            && node.has_primary_focus()
            && ui.follow.away()
            && ui.input() == Input::Plain
            && !ui.modes.browsing()
            && !ui.selection.held()
            && !activity_focus::of(&ui.find).focused()
            && !menu.get()
            && ui.composer.text().is_empty()
            && !ui.draft.shell()
            && ui.draft.remote_count() == 0
            && !ui.draft.in_burst()
            && !ui.draft.searching()
    })
    .into()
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
