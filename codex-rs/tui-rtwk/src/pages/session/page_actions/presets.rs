//! A key of the `/presets` menu and the way a preset's input runs: as a line typed in the
//! composer does (queued behind a running turn, else at once).

use rtwk::provider::read;
use rtwk::{Cx, State};

use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::screens::select::models;
use codex_tui_core::screens::select::quick_dials::{
    Composer as DialComposer, Gate, Open, Settings,
};
use codex_tui_core::screens::select::{Intent as SelectIntent, QueueDialog, QueueOpen};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::{Queued, Ran, ThreadModel, UserMessage};

use crate::app::view::Hs;
use crate::pages::session::actions::{reserve_only, run};
use crate::pages::session::composer::queue::{DeferredLine, Delivery, message};
use crate::pages::session::composer::submission;
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi};
use crate::sheets::select::hud::{self, Step as PresetStep};

use super::hs;

/// A key of the `/presets` menu (`Step::Open`: the command, which opens it where presets can be
/// used); any other key closes it and goes on.
pub(in crate::pages::session) fn presets<S: State>(
    ui: &ThreadUi,
    overlay: &OverlayController,
    cx: &mut Cx<'_, S>,
    key: PresetStep,
) {
    let hs = hs(cx);
    let gate = gate_of(cx);
    let dial = |open| ScreenIntent::Select(SelectIntent::Quick { gate, open });
    if key == PresetStep::Open {
        cx.emit(&hs.screen, dial(Open::Menu));
        if gate == Gate::Ready {
            overlay.set_value(Overlay::Presets);
        }
        return;
    }
    if key == PresetStep::Hold || overlay.value() != Overlay::Presets {
        return;
    }
    overlay.set_value(Overlay::None);
    let states = read::<ScreenStates, _>(cx);
    let quick = &states.select.quick;
    // a digit with a preset runs it as typed, behind the draft (`recall_quick_dial`)
    if let Some(input) = hud::recalled(key, quick) {
        if gate == Gate::Ready {
            ui.follow.jump_to_latest();
            recall(&input, ui, cx, &hs);
        } else {
            cx.emit(&hs.screen, dial(Open::Menu));
        }
        return;
    }
    let settings = key.wants_settings().then(|| settings_of(cx, &states));
    let composer = key.wants_composer().then(|| composer_of(ui, &states));
    if let Some(open) = hud::opening(key, quick, settings, composer) {
        let intent = if gate != Gate::Ready || matches!(open, Open::Recall(_)) {
            SelectIntent::Quick { gate, open }
        } else {
            SelectIntent::OpenQueueDialog(Box::new(QueueOpen {
                thread: read::<ThreadModel, _>(cx).id().clone(),
                issued: None,
                dialog: QueueDialog::Preset { gate, open },
            }))
        };
        cx.emit(&hs.screen, ScreenIntent::Select(intent));
    }
}

/// `quick_dials_available`: a conversation that takes no direct input, or one not configured
/// yet, has no presets.
fn gate_of<S: 'static>(cx: &mut Cx<'_, S>) -> Gate {
    let states = read::<ScreenStates, _>(cx);
    let thread = read::<ThreadModel, _>(cx);
    if states.chat.flags.side_conversation_active || thread.screen_slots().chat.parent_owned {
        Gate::Blocked
    } else if !matches!(read::<SessionSlice, _>(cx).status, Session::Ready) {
        Gate::Starting
    } else {
        Gate::Ready
    }
}

fn settings_of<S: 'static>(cx: &mut Cx<'_, S>, states: &ScreenStates) -> Settings {
    let (session, thread) = (read::<SessionSlice, _>(cx), read::<ThreadModel, _>(cx));
    let facts = &states.chat.status;
    let current = models::Current {
        reserve: reserve_only(&session, states, &thread),
        ..models::Current::from_facts(facts)
    };
    Settings::from_facts(facts, current)
}

fn composer_of(ui: &ThreadUi, states: &ScreenStates) -> DialComposer {
    let draft = message(&submission(ui), ui, states);
    DialComposer {
        images: !draft.images.is_empty() || !draft.remote_images.is_empty(),
        mentions: !draft.mentions.is_empty(),
        text: draft.text,
    }
}

/// The preset's input as typed: behind a running turn it waits in the queue, else it runs now.
fn recall<S: State>(input: &str, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    let message = UserMessage::text(input);
    if thread.is_running() {
        let queued =
            ScreenThreadIntent::Chat(chat::ThreadIntent::Queue(Queued::of(message, false)));
        cx.emit(&hs.thread_screen, (thread.id().clone(), queued));
    } else {
        let deferred = Some(DeferredLine::Preset(&message));
        run(
            input,
            deferred,
            ui,
            cx,
            hs,
            Delivery::Drain,
            &mut Some(Ran::Submitted),
        );
    }
}
