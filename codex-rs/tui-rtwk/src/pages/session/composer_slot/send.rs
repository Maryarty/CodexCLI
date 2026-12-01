//! What the composer sends: Enter, Tab's queue, a picked command, the startup draft confirmed
//! before the session was ready, and the keys of the notices standing in the composer's place.

use std::rc::Rc;

use rtwk::navigation::Route;
use rtwk::provider::{Provider, read};
use rtwk::{Cx, State};

use codex_tui_core::app::{NewSession, Session, SessionSlice};
use codex_tui_core::commands::{SessionIntent, SlashCommand, Target};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::screens::{ScreenIntent, ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::{Ran, ThreadModel, startup};

use crate::app::start_page::ProvisionalDraft;
use crate::app::view::Hs;
use crate::pages::session::actions::run_line;
use crate::pages::session::composer::queue::Delivery;
use crate::pages::session::composer::submission;
use crate::pages::session::live::provider_error::LockKey;
use crate::pages::session::open::open;
use crate::pages::session::strings as chat_strings;
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi};

use super::notices::ReadOnlyKey;

/// The provisional chat is up while the host checks startup.
pub(crate) fn provisional<S: 'static>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<ProvisionalDraft>::maybe_of(cx, false).is_some_and(|phase| phase.0)
}

/// The draft changed (the field's text, a history search's preview): a paste or an edit while
/// prompts are browsed ends browsing, and the shortcut panel closes on text. (A confirmed startup
/// draft that was edited is no longer confirmed: the draft's own sync says so.)
pub(super) fn changed<S: 'static>(cx: &mut Cx<'_, S>, ui: &ThreadUi) {
    ui.modes.leave_browsing();
    let overlay = OverlayController::of(cx);
    if !ui.composer.text.text().is_empty() && overlay.value().is_shortcuts() {
        overlay.set_value(Overlay::None);
    }
}

/// Enter in the composer.
pub(super) fn submit<S: State>(ui: &Rc<ThreadUi>, cx: &mut Cx<'_, S>, hs: &Hs) {
    // the composer sends: an answer the editor sent before is no longer pending
    ui.questions.mark_answered(false);
    // Enter while a `/new` session start is in flight is drained without submitting.
    let session = read::<SessionSlice, _>(cx);
    if session.new_session == Some(NewSession::Pending) {
        return;
    }
    // Enter on the startup draft confirms it: it is sent when the session is ready
    let starting = session.status == Session::Starting;
    if ui.composer.draft.confirm_startup(starting, provisional(cx)) {
        return;
    }
    let text = submission(ui);
    if !ui.composer.text.text().is_empty()
        || ui.composer.draft.shell()
        || !ui.composer.remote.is_empty()
    {
        run_line(&text, ui, cx, hs, Delivery::Submit);
    } else if !ui.modes.primed() {
        // an Enter on the empty composer is the reader's way back
        ui.follow.jump_to_latest();
    }
}

/// Tab or the queue key: queues behind a running turn and submits otherwise.
pub(crate) fn queue_draft<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    // the queue key leaves a shell command alone while nothing runs
    if !thread.task_running() && ui.composer.draft.shell() {
        return;
    }
    ui.questions.mark_answered(false);
    ui.composer.draft.clear_confirmed();
    let draft = submission(ui);
    if !draft.is_empty() || !ui.composer.remote.is_empty() {
        let send = if thread.busy() {
            Delivery::Queue
        } else {
            Delivery::Submit
        };
        run_line(&draft, ui, cx, hs, send);
    }
}

/// A command picked in the popup runs as the pick names it; what `$` and `@` put in is text.
pub(crate) fn picked<S: State>(
    text: &Rc<str>,
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    hs: &Hs,
) -> Option<Ran> {
    if !text.starts_with('/') {
        return None;
    }
    // `/clear` picked is not kept for recall; refused while a task runs, the line stays
    if &**text == "/clear" && !read::<ThreadModel, _>(cx).task_running() {
        ui.composer.text.clear();
    } else if *ui.composer.text.text() != **text {
        // the recall keeps the command as the pick names it, not what was typed of it
        ui.composer.text.set_text(text);
    }
    run_line(text, ui, cx, hs, Delivery::Submit)
}

/// The session may be ready: the confirmed draft is submitted once, as a typed Enter would.
pub(in crate::pages::session) fn startup_ready<S: State>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    hs: &Hs,
) {
    if !ui.composer.draft.is_confirmed() {
        return;
    }
    let session = read::<SessionSlice, _>(cx);
    // a declined launch can open the command center: its thread is not the Enter's target
    if matches!(session.status, Session::Failed(_))
        || (ui.composer.draft.confirmed_provisional()
            && read::<ScreenStates, _>(cx).onboarding.ends())
    {
        ui.composer.draft.clear_confirmed();
        return;
    }
    if !startup::confirm_ready(&session, &read::<ThreadModel, _>(cx)) || !Route::is_current_of(cx) {
        return;
    }
    if let Some(text) = ui.composer.draft.take_confirmed() {
        run_line(&text, ui, cx, hs, Delivery::Submit);
    }
}

/// The page is in front again (a sheet over it closed): the queue reconsiders what waits (a
/// command that ran a sheet held it), and a startup draft Enter confirmed goes on.
pub(in crate::pages::session) fn front<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let (hs, thread) = (read::<Hs, _>(cx), read::<ThreadModel, _>(cx));
    if !thread.queue().is_empty() {
        let resume = ScreenThreadIntent::Chat(chat::ThreadIntent::QueueResume);
        cx.emit(&hs.thread_screen, (thread.id().clone(), resume));
    }
    startup_ready(ui, cx, &hs);
}

/// `←` on an empty composer (or a read-only / provider-locked thread): the agents page.
pub(in crate::pages::session) fn agents<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let keymap = read::<Keymap, _>(cx);
    if !crate::pages::session::composer::edit_keys::agents_key_available(&ui.composer, &keymap) {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    let blocked = thread.read_only() || super::lock_of(&thread).is_some();
    if ui.composer.text.text().is_empty() || blocked {
        if blocked {
            ui.modes.close();
        }
        open(cx, Target::Agents);
    }
}

/// A key of the external writer's or archived thread's notice.
pub(super) fn read_only<S: 'static>(key: ReadOnlyKey, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    if !thread.read_only() {
        return;
    }
    match key {
        ReadOnlyKey::Retry if !thread.archived() => {
            cx.emit(&hs.open_thread, thread.id().clone());
        }
        ReadOnlyKey::Fork if !thread.archived() => {
            let intent = codex_tui_core::screens::agents::Intent::Fork(thread.id().to_string());
            cx.emit(&hs.screen, ScreenIntent::from(intent));
        }
        ReadOnlyKey::Unarchive if thread.archived() => {
            let intent = chat::Intent::Unarchive(thread.id().clone());
            cx.emit(&hs.screen, ScreenIntent::from(intent));
        }
        ReadOnlyKey::Quit => cx.emit(&hs.quit, ()),
        ReadOnlyKey::Center => {
            ui.modes.close();
            open(cx, Target::Agents);
        }
        _ => {}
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
        LockKey::Center => {
            ui.modes.close();
            open(cx, Target::Agents);
            return;
        }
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
