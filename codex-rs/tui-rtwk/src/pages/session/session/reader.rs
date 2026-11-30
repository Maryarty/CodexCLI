//! The transcript the page shows (the `Transcript` node, with its startup header and welcome
//! blossom) and what its keys do: the selection's copy keys, browsing the prompts.

use rtwk::Cx;
use rtwk::layout::{Alignment, Stack};
use rtwk::provider::read;
use rtwk_render::objects::stack::StackFit;

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::app::view::Hs;
use crate::pages::session::backtrack;
use crate::pages::session::live::browse::{self, Browse};
use crate::pages::session::transcript::copy::{CopyJob, CopyOrigin};
use crate::pages::session::transcript::selection::Key as SelectionKey;
use crate::pages::session::transcript::view::Transcript;

use super::frame::Frame;
use super::{Chat, ChatState};

/// A key that is the transcript selection's (copy, copy and follow, clear).
pub(super) fn selected(w: &Chat, cx: &mut Cx<'_, ChatState>, hs: &Hs, key: SelectionKey) {
    let selection = w.ui.selection.controller();
    if key == SelectionKey::Clear {
        w.ui.select.end_extension();
        selection.clear();
        return;
    }
    let mut text = selection.text();
    // a target the mode filled is not selected: what Enter kept is its text
    if text.is_empty()
        && let Some(kept) = w.ui.copy.kept()
    {
        text = kept;
    }
    if !text.is_empty() {
        // a copy mode that ended on Enter keeps what its target copies as is (a response's
        // Markdown source, a code block): the copy of the selection it left is that
        let job = w.ui.copy.shape(CopyJob::selected(
            text,
            true,
            &read::<TuiSettings, _>(cx),
            CopyOrigin::capture(&w.ui.selection, &w.ui.follow, &w.ui.find, &w.ui.select, cx),
        ));
        let job = if key == SelectionKey::CopyAndFollow {
            job.following()
        } else {
            job
        };
        cx.emit(&hs.copy, job);
    }
}

/// A key of the mode that browses the prompts.
pub(super) fn browsed(w: &Chat, cx: &mut Cx<'_, ChatState>, hs: &Hs, step: Browse) {
    if matches!(step, Browse::Cancel | Browse::Leave) {
        w.ui.modes.cancel_browsing(&w.ui.follow);
        return;
    }
    let modes = &w.ui.modes;
    let thread = read::<ThreadModel, _>(cx);
    let targets = Targets::of(thread.transcript(), thread.can_load_history());
    browse::take(&step, modes, &w.ui.follow, targets.count);
    // the prompt chosen: the transcript is the chat's again; the
    // edit itself is the thread's intent (`ThreadIntent::EditPrompt`)
    if step == Browse::Confirm
        && let Some(chosen) = modes.confirm(Some(thread.id()), targets.count)
    {
        modes.close();
        if let Some(intent) = backtrack::edit_intent(cx, &thread, &chosen) {
            cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
        }
    }
}

/// The transcript node (`session-page-tree.md` §1a): list, startup header, pinned prompt header,
/// and welcome blossom over an empty chat.
pub(super) fn pane(state: &ChatState, w: &Chat, frame: &Frame, inline_draft: bool) -> Stack {
    let allow_blossom = state.draft_empty && !state.shortcuts && frame.searching.is_none();
    Stack::new()
        .fit(StackFit::Passthrough)
        .alignment(Alignment::CENTER)
        .child(Transcript::live(
            (*w.ui).clone(),
            inline_draft,
            allow_blossom,
        ))
}
