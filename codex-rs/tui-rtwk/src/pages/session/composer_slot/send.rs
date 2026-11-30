//! What the composer sends: Enter, Tab's queue, a picked command, the startup draft confirmed
//! before the session was ready, and the keys of the notices standing in the composer's place.

use std::rc::Rc;

use rtwk::navigation::Route;
use rtwk::provider::{Provider, read};
use rtwk::{Cx, State};

use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::commands::{SessionIntent, SlashCommand, Target};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, chat};
use codex_tui_core::threads::{ThreadModel, startup};

use crate::app::start_page::ProvisionalDraft;
use crate::app::view::Hs;
use crate::pages::session::actions::run_line;
use crate::pages::session::composer::queue::Delivery;
use crate::pages::session::composer::submission;
use crate::pages::session::live::provider_error::LockKey;
use crate::pages::session::open::open;
use crate::pages::session::strings as chat_strings;
use crate::widgets::thread_ui::{Overlay, OverlayController, ThreadUi};

use super::ReadOnlyKey;

/// The provisional chat is up while the host checks startup.
pub(crate) fn provisional<S: 'static>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<ProvisionalDraft>::maybe_of(cx, false).is_some_and(|phase| phase.0)
}

/// The draft changed: a confirmed startup draft that was edited is no longer confirmed, a paste
/// or an edit while prompts are browsed ends browsing, and the shortcut panel closes on text.
pub(super) fn changed<S: 'static>(cx: &mut Cx<'_, S>, text: &str, ui: &ThreadUi) {
    ui.draft.sync_confirmed(&ui.composer);
    ui.modes.cancel_browsing(&ui.follow);
    let overlay = OverlayController::of(cx);
    if !text.is_empty() && overlay.value() == Overlay::Shortcuts {
        overlay.set_value(Overlay::None);
    }
}

/// Enter in the composer.
pub(super) fn submit<S: State>(text: &str, ui: &Rc<ThreadUi>, cx: &mut Cx<'_, S>, hs: &Hs) {
    // the composer sends: an answer the editor sent before is no longer pending
    ui.questions.mark_answered(false);
    // Enter on the startup draft confirms it: it is sent when the session is ready
    let starting = read::<SessionSlice, _>(cx).status == Session::Starting;
    if ui.draft.confirm_startup(text, starting, provisional(cx)) {
        return;
    }
    if !ui.composer.text().is_empty() || ui.draft.shell() || ui.draft.remote_count() > 0 {
        run_line(text, ui, cx, hs, Delivery::Submit);
    } else if !ui.modes.primed() {
        // an Enter on the empty composer is the reader's way back
        ui.follow.jump_to_latest();
    }
}

/// Tab or the queue key: queues behind a running turn and submits otherwise.
pub(crate) fn queue_draft<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    // the queue key leaves a shell command alone while nothing runs
    if !thread.task_running() && ui.draft.shell() {
        return;
    }
    ui.questions.mark_answered(false);
    ui.draft.clear_confirmed();
    let draft = submission(ui);
    if !draft.is_empty() || ui.draft.remote_count() > 0 {
        let send = if thread.busy() {
            Delivery::Queue
        } else {
            Delivery::Submit
        };
        run_line(&draft, ui, cx, hs, send);
    }
}

/// A command picked in the popup runs as the pick names it; what `$` and `@` put in is text.
pub(crate) fn picked<S: State>(text: &Rc<str>, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    if text.starts_with('/') {
        // `/clear` picked is not kept for recall; refused while a task runs, the line stays
        if &**text == "/clear" && !read::<ThreadModel, _>(cx).task_running() {
            ui.composer.clear();
        }
        run_line(text, ui, cx, hs, Delivery::Submit);
    }
}

/// The session may be ready: the confirmed draft is submitted once, as a typed Enter would.
pub(in crate::pages::session) fn startup_ready<S: State>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    hs: &Hs,
) {
    if !ui.draft.is_confirmed() {
        return;
    }
    let session = read::<SessionSlice, _>(cx);
    // a declined launch can open the command center: its thread is not the Enter's target
    if matches!(session.status, Session::Failed(_))
        || (ui.draft.confirmed_provisional() && read::<ScreenStates, _>(cx).onboarding.ends())
    {
        ui.draft.clear_confirmed();
        return;
    }
    if !startup::confirm_ready(&session, &read::<ThreadModel, _>(cx)) || !Route::is_current_of(cx) {
        return;
    }
    if let Some(text) = ui.draft.take_confirmed(&ui.composer) {
        run_line(&text, ui, cx, hs, Delivery::Submit);
    }
}

/// A key of the external writer's notice.
pub(super) fn read_only<S: 'static>(key: ReadOnlyKey, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    if !thread.read_only() {
        return;
    }
    match key {
        ReadOnlyKey::Retry => cx.emit(&hs.open_thread, thread.id().clone()),
        ReadOnlyKey::Fork => {
            let intent = codex_tui_core::screens::agents::Intent::Fork(thread.id().to_string());
            cx.emit(&hs.screen, ScreenIntent::from(intent));
        }
        ReadOnlyKey::Quit => cx.emit(&hs.quit, ()),
        ReadOnlyKey::Center => {
            ui.modes.close();
            open(cx, Target::Agents);
        }
    }
}

/// A key of the provider lock: continue in a new chat, start a fresh one, open the chats.
pub(super) fn lock<S: 'static>(key: LockKey, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    if thread.provider_error().is_none() {
        return;
    }
    let intent = match key {
        LockKey::Continue => match &thread.screen_slots().chat.path {
            Some(path) => SessionIntent::ContinueChat {
                message: chat_strings::of(cx).provider_continue_message(thread.name(), path),
            },
            None => return,
        },
        LockKey::New => SessionIntent::New { name: None },
        LockKey::Others => {
            ui.modes.close();
            open(cx, Target::Resume);
            return;
        }
    };
    cx.emit(
        &hs.screen,
        ScreenIntent::from(chat::Intent::Session {
            thread: Some(thread.id().clone()),
            command: SlashCommand::New,
            intent,
        }),
    );
}
