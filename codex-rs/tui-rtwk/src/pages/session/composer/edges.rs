//! What the model's edges do to the composer's draft (tree §2 "edges": Submitted, Restore, Draft,
//! Replayed, Recorded, Ready), and what a line that went out leaves of it. The page's
//! `directives::Listener` handler calls one function per edge (the composer unmounts under a
//! notice while the page lives, so the controllers, which live in `ThreadUi` (`composer`), are
//! carried out here as plain functions over them). The other edges (a due command, the page in
//! front, a turn's end, a plan, a removal) are not the draft's.

use std::rc::Rc;

use rtwk::provider::read;
use rtwk::{Cx, State};

use codex_tui_core::kit::paste_burst::FlushResult;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{Restore, ThreadModel, UserMessage};

use crate::app::view::Hs;
use crate::pages::session::composer_slot::send;
use crate::pages::session::live::{put_back, recalled_entry, seed_history};
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::directives::Restored;

use super::box_::flush_burst;

/// The text the composer of `ui` would submit now: its draft with every paste placeholder
/// expanded and shell mode's `!` in front.
pub fn submission(ui: &ThreadUi) -> Rc<str> {
    Rc::from(ui.composer.draft.sent_text())
}

/// What the composer of `ui` holds that was not sent, as it would read once the keys the paste
/// detector still holds went in: the submission's text (every placeholder expanded) with the held
/// keys at the caret, a typed one over the character it covers in Replace mode. The detector is
/// read, not flushed: a launch that failed prints this after the terminal is restored.
pub fn unsent(ui: &ThreadUi) -> String {
    let c = &ui.composer;
    let mut text = c.draft.sent_text();
    let (held, covers) = match c.burst.held() {
        FlushResult::None => return text,
        FlushResult::Paste(pasted) => (pasted, false),
        FlushResult::Typed(ch) => (
            ch.to_string(),
            c.vim.enabled() && c.vim.mode() == VimMode::Replace,
        ),
    };
    let mut at = c
        .draft
        .sent_offset(c.text.selection().extent_offset)
        .min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    if covers && let Some(under) = text[at..].chars().next() {
        text.replace_range(at..at + under.len_utf8(), &held);
    } else {
        text.insert_str(at, &held);
    }
    text
}

/// The composer of `ui` emptied for a line that went out or a command that took it (not for a
/// submit the thread did not accept: that clears nothing): the line is kept for Up and Ctrl+R with
/// its pastes expanded (`record_local_submission`), the walk over, shell mode and the rows of
/// remote images gone with the text, and what went out is no edit to undo.
pub fn clear_sent(ui: &ThreadUi) {
    let c = &ui.composer;
    c.history.record(c.draft.sent_entry());
    discard(ui);
}

/// A stopped conversation's unsent draft is dropped, the one an open search keeps aside with it,
/// and everything that could bring it back (the walk, a picture's read, Vim's history).
pub fn discard(ui: &ThreadUi) {
    let c = &ui.composer;
    c.history.edit_stored(|| c.draft.clear());
    c.history.cancel();
    c.history.forget_walk();
    c.clipboard.finish();
    c.vim.reset_for_new_buffer();
}

/// A line the composer keeps because it was refused (a command while a task runs, `/review`
/// validated by dispatch): it is in the local recall and stays in the composer, to be corrected
/// (`record_pending_slash_command_history`).
pub fn kept(ui: &ThreadUi) {
    let c = &ui.composer;
    c.history.record(c.draft.sent_entry());
}

/// A restore of this thread: the guard (another thread's, or a rejected start already taken)
/// and the draft's edit.
pub fn restored<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, held: &Restored) {
    let Restored {
        thread,
        restore: held,
        rejected_start,
    } = held;
    if read::<ThreadModel, _>(cx).id() != thread
        || rejected_start.is_some_and(|seq| !ui.composer.draft.accept_rejected_restore(seq))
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
    let states = read::<ScreenStates, _>(cx);
    let c = &ui.composer;
    c.history.edit_stored(|| {
        flush_burst(c);
        if rejected_start {
            c.draft.prepend_rejected(&recalled_entry(&restore.merged()));
            return;
        }
        let draft = c.draft.message(states.popovers.sources().mentions);
        put_back(ui, &restore.onto(draft), restore.replaces());
    });
}

/// The prompt an edit of the backtrack gives back replaces the draft.
pub fn draft(ui: &ThreadUi, message: &UserMessage) {
    ui.composer
        .history
        .edit_stored(|| put_back(ui, message, true));
}

/// A resume's replayed submissions seed the draft's history (Up walks them).
pub fn replayed<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    seed_history(ui, read::<ThreadModel, _>(cx).replayed_submissions());
}

/// A message sent for the user without the composer: its recall keeps it.
pub fn recorded(ui: &ThreadUi, message: &UserMessage) {
    ui.composer.history.record_replayed(recalled_entry(message));
}

/// The answers a turn's end gave back join the draft as one edit: what the paste burst held goes
/// in first, a Vim command, query or text object that waited is cancelled, and `.` does not
/// repeat the append.
pub fn recovered(ui: &ThreadUi, drafts: &str) {
    let c = &ui.composer;
    c.history.edit_stored(|| {
        flush_burst(c);
        c.vim.cancel_pending();
        if c.vim.enabled() {
            c.vim.transaction(|| c.draft.append_recovered(drafts));
        } else {
            c.draft.append_recovered(drafts);
        }
    });
}
