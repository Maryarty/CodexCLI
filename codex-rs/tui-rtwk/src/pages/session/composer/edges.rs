//! What the model's edges do to the composer's draft (tree §2 "edges": Submitted, Restore, Draft,
//! Replayed, Recorded, Ready). The page's `directives::Listener` handler calls one function per
//! edge (the composer unmounts under a notice while the page lives, so the draft, which lives in
//! `ThreadUi` (`composer`, `draft`), is carried out here as plain functions over it). The other
//! edges (a due command, the page in front, a turn's end, a plan, a removal) are not the draft's.

use rtwk::provider::read;
use rtwk::{Cx, State};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{Restore, ThreadModel, UserMessage};

use crate::app::view::Hs;
use crate::pages::session::composer_slot::send;
use crate::pages::session::live::{put_back, recalled_entry, seed_history};
use crate::widgets::directives::Restored;
use crate::widgets::thread_ui::ThreadUi;

use super::{burst, clear_sent, strings};

/// A restore of this thread: the guard (another thread's, or a rejected start already taken)
/// and the draft's edit.
pub fn restored<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, held: &Restored) {
    let Restored {
        thread,
        restore: held,
        rejected_start,
    } = held;
    if read::<ThreadModel, _>(cx).id() != thread
        || rejected_start.is_some_and(|seq| !ui.draft.accept_rejected_restore(seq))
    {
        return;
    }
    restore(ui, cx, held, rejected_start.is_some());
}

/// The session is ready: a startup draft the user confirmed goes.
pub fn ready<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = read::<Hs, _>(cx);
    send::startup_ready(ui, cx, &hs);
}

/// The model accepted a submit: the draft that went out clears and the reader goes back to the
/// latest row; an answer to a question sent from its editor leaves the draft alone.
pub fn submitted(ui: &ThreadUi) {
    if ui.questions.take_answered() {
        return;
    }
    clear_sent(ui);
    if ui.follow.away() || ui.follow.beginning() {
        ui.follow.jump_to_latest();
    }
}

/// The messages the model gave back (an interrupt, a failed steer, the edit-queued key): put in
/// front of the draft, or the rejected start's message prepended.
pub fn restore<S: 'static>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    restore: &Restore,
    rejected_start: bool,
) {
    let table = strings::of(cx);
    let states = read::<ScreenStates, _>(cx);
    ui.draft.edit_stored(&ui.composer, || {
        burst::flush_pending(
            &ui.draft,
            &ui.composer,
            |chars| table.pasted(chars),
            |n| table.image(n),
        );
        if rejected_start {
            ui.draft.prepend_rejected_message(
                &ui.composer,
                recalled_entry(&restore.merged()),
                |n| table.image(n),
            );
            return;
        }
        let draft = ui.draft.submission_with(
            &ui.composer,
            |n| table.image(n),
            states.popovers.sources().mentions,
        );
        put_back(ui, &restore.onto(draft), restore.replaces(), |n| {
            table.image(n)
        });
    });
}

/// The prompt an edit of the backtrack gives back replaces the draft.
pub fn draft<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, message: &UserMessage) {
    let table = strings::of(cx);
    ui.draft.edit_stored(&ui.composer, || {
        put_back(ui, message, true, |n| table.image(n))
    });
}

/// A resume's replayed submissions seed the draft's history (Up walks them).
pub fn replayed<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    seed_history(ui, read::<ThreadModel, _>(cx).replayed_submissions());
}

/// A message sent for the user without the composer: its recall keeps it.
pub fn recorded(ui: &ThreadUi, message: &UserMessage) {
    ui.draft.replayed(recalled_entry(message));
}
