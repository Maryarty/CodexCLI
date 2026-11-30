//! What the composer sends: Enter, Tab's queue, a command picked in a popup, the edit-queued key,
//! and the startup draft confirmation stored in `ComposerDraft` (`startup_draft_input.rs`,
//! `chatwidget/startup_submission.rs`). The line itself runs through `actions::run_line`.

use std::rc::Rc;

use rtwk::navigation::Route;
use rtwk::provider::{Provider, read};
use rtwk::{Cx, Rebuild};

use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::screens::{ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::{ThreadModel, startup};

use crate::app::{start_page::ProvisionalDraft, view::Hs};
use crate::pages::session::actions::run_line;
use crate::pages::session::composer::queue::Delivery;
use crate::pages::session::composer::{clear_sent, submission};

use super::{Chat, ChatMsg, ChatState};

pub(super) fn provisional<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<ProvisionalDraft>::maybe_of(cx, false).is_some_and(|phase| phase.0)
}

impl ChatState {
    /// The provisional chat accepts editing, confirmation and quit while the host checks
    /// startup. Commands and navigation become available once the startup gate opens.
    pub(super) fn provisional_input(
        &mut self,
        msg: &ChatMsg,
        w: &Chat,
        cx: &mut Cx<'_, ChatState>,
    ) -> Option<Rebuild> {
        if !provisional(cx) {
            return None;
        }
        let rebuild = match msg {
            ChatMsg::Changed(_) => return None,
            ChatMsg::Submit(text)
                if w.ui.draft.confirm_startup(
                    text,
                    read::<SessionSlice, _>(cx).status == Session::Starting,
                    true,
                ) =>
            {
                Rebuild::Yes
            }
            ChatMsg::Escape if w.ui.draft.clear_confirmed() => Rebuild::Yes,
            ChatMsg::CtrlC | ChatMsg::CtrlD if w.ui.composer.text().is_empty() => {
                let hs = read::<Hs, _>(cx);
                cx.emit(&hs.quit, ());
                Rebuild::No
            }
            ChatMsg::CtrlC => {
                clear_sent(&w.ui);
                w.ui.draft.clear_confirmed();
                self.sync_draft(w);
                Rebuild::Yes
            }
            _ => Rebuild::No,
        };
        Some(rebuild)
    }

    /// The session may be ready (`Edge::Ready`, or the page in front again): the confirmed
    /// draft is submitted once, through the line a typed Enter takes. A draft that changed in
    /// the meantime is dropped silently; one in shell mode stays for a second Enter (the startup
    /// editor cannot show shell mode, `prepare_startup_submission`).
    pub(super) fn startup_ready(&mut self, w: &Chat, cx: &mut Cx<'_, ChatState>) -> Rebuild {
        if !w.ui.draft.is_confirmed() {
            return Rebuild::No;
        }
        let session = read::<SessionSlice, _>(cx);
        // A declined launch can open the command center. Its thread is not the target
        // of an Enter pressed before the startup prompts.
        if matches!(session.status, Session::Failed(_))
            || (w.ui.draft.confirmed_provisional() && read::<ScreenStates, _>(cx).onboarding.ends())
        {
            w.ui.draft.clear_confirmed();
            return Rebuild::Yes;
        }
        if !startup::confirm_ready(&session, &read::<ThreadModel, _>(cx))
            || !Route::is_current_of(cx)
        {
            return Rebuild::No;
        }
        if let Some(text) = w.ui.draft.take_confirmed(&w.ui.composer) {
            let hs = read::<Hs, _>(cx);
            run_line(&text, w, cx, &hs, Delivery::Submit);
            self.sync_draft(w);
        }
        Rebuild::Yes
    }

    /// Enter in the composer.
    pub(super) fn submit(
        &mut self,
        text: &str,
        w: &Chat,
        cx: &mut Cx<'_, ChatState>,
        hs: &Hs,
        primed: bool,
    ) {
        // The same Enter may have run it through a popup's pick. A
        // draft in shell mode has the `!` as its mode, not as text: a
        // bare `!` is the help line (`submit_shell_command`). Remote
        // images alone are a message of their own.
        self.composer_sends();
        // Enter on the startup draft confirms it: it is sent when the session is ready
        if w.ui.draft.confirm_startup(
            text,
            read::<SessionSlice, _>(cx).status == Session::Starting,
            provisional(cx),
        ) {
            return;
        }
        if !w.ui.composer.text().is_empty() || w.ui.draft.shell() || w.ui.draft.remote_count() > 0 {
            run_line(text, w, cx, hs, Delivery::Submit);
            // a command that took the line cleared the composer
            self.sync_draft(w);
        } else if !primed {
            // an Enter on the empty composer is the reader's way
            // back (`empty_enter_returns_to_latest`)
            w.ui.follow.jump_to_latest();
        }
    }

    /// Tab or the queue key (`composer.queue`): queues behind a running turn and submits
    /// otherwise.
    pub(super) fn queue_draft(&mut self, w: &Chat, cx: &mut Cx<'_, ChatState>, hs: &Hs) {
        // a compaction asked for holds the thread as a running turn does: a message waits then
        // (`is_user_turn_pending_or_running`); a server that still starts waits for nothing
        let thread = read::<ThreadModel, _>(cx);
        let running = thread.busy();
        // the queue key leaves a shell command alone while nothing runs
        // (`queue_keys` in `handle_key_event_without_popup`)
        if !thread.task_running() && w.ui.draft.shell() {
            return;
        }
        self.composer_sends();
        w.ui.draft.clear_confirmed();
        let draft = submission(&w.ui);
        if !draft.is_empty() || w.ui.draft.remote_count() > 0 {
            let send = if running {
                Delivery::Queue
            } else {
                Delivery::Submit
            };
            run_line(&draft, w, cx, hs, send);
            self.sync_draft(w);
        }
    }

    /// `SlashOptions` / mention pick: a command picked in the popup runs as the pick names it
    /// (the command clears the composer itself); what `$` and `@` put in is text and stays.
    pub(super) fn picked(&mut self, text: &Rc<str>, w: &Chat, cx: &mut Cx<'_, ChatState>, hs: &Hs) {
        if text.starts_with('/') {
            // `/clear` picked in the popup is not kept for recall
            // (`stage_selected_slash_command_history`): it clears the line first, so the
            // command finds nothing to record; refused while a task runs, the line stays
            if &**text == "/clear" && !read::<ThreadModel, _>(cx).task_running() {
                w.ui.composer.clear();
            }
            run_line(text, w, cx, hs, Delivery::Submit);
            self.sync_draft(w);
        }
    }
}

/// The edit-queued key: the newest queued message goes back to the composer
/// (`has_queued_follow_up_messages`: something waits behind the turn).
pub(super) fn edit_queued(cx: &mut Cx<'_, ChatState>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    if !thread.queue().is_empty() || !thread.rejected_steers().is_empty() {
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::EditQueued);
        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
    }
}
