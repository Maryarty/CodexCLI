//! What the model's edges do to the composer's draft (tree §2 "edges": Submitted, Restore, Draft,
//! Replayed, Recorded, Ready). The composer's own `directives::Listener` hands each edge to
//! [`take`]; the draft lives in `ThreadUi` (`composer`, `draft`), so these are plain functions
//! over it. The other edges (a due command, the page in front, a turn's end, a plan, a removal, a
//! failed fork) are not the draft's.

use rtwk::provider::read;
use rtwk::{Cx, Rebuild, State};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{Restore, ThreadModel, UserMessage};

use crate::app::view::Hs;
use crate::pages::session::composer_slot::send;
use crate::pages::session::live::{put_back, recalled_entry, seed_history};
use crate::widgets::directives::Edge;
use crate::widgets::thread_ui::ThreadUi;

use super::{burst, clear_sent, strings};

/// What the composer does of an edge of its thread; whether it rebuilds. The edges that are not the
/// draft's it leaves alone.
pub fn take<S: State>(ui: &ThreadUi, edge: Edge, cx: &mut Cx<'_, S>) -> Rebuild {
    match edge {
        Edge::Submitted => submitted(ui),
        Edge::Restore {
            thread,
            restore: held,
            rejected_start,
        } => {
            if read::<ThreadModel, _>(cx).id() != &thread
                || rejected_start.is_some_and(|seq| !ui.draft.accept_rejected_restore(seq))
            {
                return Rebuild::No;
            }
            restore(ui, cx, &held, rejected_start.is_some());
        }
        Edge::Replayed => replayed(ui, cx),
        Edge::Recorded(message) => recorded(ui, &message),
        Edge::Draft(message) => draft(ui, cx, &message),
        Edge::Ready => {
            let hs = read::<Hs, _>(cx);
            send::startup_ready(ui, cx, &hs);
        }
        _ => return Rebuild::No,
    }
    Rebuild::Yes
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
