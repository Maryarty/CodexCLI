//! The keys of browsing prompts on the owned screen (`handle_backtrack_preview_key`,
//! `navigate_pager`): while the second Esc's mode is on, they come before the
//! composer's; any other key or paste ends browsing and goes on to the composer
//! (`app.rs`, "leave browsing before unhandled editing input").
//!
//! Flutter's `FocusNode.onKeyEvent` of the composer's node: the primary focus
//! gets a key first, so the mode's keys are read there, never by an ancestor.

use codex_tui_core::keymap::actions::{GLOBAL_OPEN_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT};
use codex_tui_core::keymap::{Keymap, fixed};

use crate::pages::session::thread_ui::{Follow, Modes};
use crate::pages::session::transcript::pager;

/// One step of the browsing mode.
#[derive(Clone, Debug, PartialEq)]
pub enum Browse {
    /// A key of the pager: the transcript scrolls.
    Pager(pager::Msg),
    /// Left: the next older prompt.
    Older,
    /// Right: the next newer prompt.
    Newer,
    /// Enter: the prompt marked is the one to edit.
    Confirm,
    /// Ctrl+T: the transcript shows its details, or hides them; browsing goes on.
    Details,
    /// Esc: browsing ends, the transcript is as it was.
    Cancel,
    /// Another key or a paste: browsing ends, the key goes on to the composer.
    Leave,
}

/// Single-key browsing bindings in priority order, deduplicated by key combo.
pub fn singles(keymap: &Keymap) -> Vec<(String, Browse)> {
    let fixed_step = |id, step: Browse| {
        crate::keymap::fixed_names(id)
            .into_iter()
            .map(move |name| (name, step.clone()))
    };
    let mut pairs: Vec<(String, Browse)> = [
        fixed_step(fixed::DISMISS, Browse::Cancel).collect::<Vec<_>>(),
        fixed_step(fixed::ENTER, Browse::Confirm).collect(),
        fixed_step(fixed::BROWSE_OLDER, Browse::Older).collect(),
        fixed_step(fixed::BROWSE_OLDER_VIM, Browse::Older).collect(),
        fixed_step(fixed::BROWSE_NEWER, Browse::Newer).collect(),
        fixed_step(fixed::BROWSE_NEWER_VIM, Browse::Newer).collect(),
    ]
    .into_iter()
    .flatten()
    .collect();
    pairs.extend(
        pager::single_actions(keymap)
            .into_iter()
            .map(|(name, msg)| (name, Browse::Pager(msg))),
    );
    for id in [GLOBAL_OPEN_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT] {
        pairs.extend(
            crate::keymap::names(keymap, id)
                .into_iter()
                .filter(|name| !name.contains(' '))
                .map(|name| (name, Browse::Details)),
        );
    }
    crate::keymap::first_of_each(pairs)
}

/// Takes the step: the prompt marked moves (`prompts`: how many there are),
/// the transcript scrolls, browsing ends. Enter is the chat's: it knows the
/// thread the prompt is of.
pub fn take(step: &Browse, modes: &Modes, follow: &Follow, prompts: usize) {
    match step {
        Browse::Pager(msg) => pager(msg, modes, follow),
        Browse::Older => {
            modes.older(prompts);
        }
        Browse::Newer => {
            modes.newer(prompts);
        }
        Browse::Details => modes.toggle_detailed(),
        Browse::Cancel | Browse::Leave => modes.leave_browsing(),
        Browse::Confirm => {}
    }
}

/// A key of the pager: the transcript scrolls (a page that only reads takes them too).
pub fn pager(msg: &pager::Msg, modes: &Modes, follow: &Follow) {
    match msg {
        pager::Msg::Rows(rows) => follow.scroll_by(*rows),
        pager::Msg::Pages(pages) => follow.page(*pages),
        pager::Msg::HalfPages(pages) => follow.half_page(*pages),
        pager::Msg::Top => follow.jump_to_first(),
        pager::Msg::Bottom => follow.jump_to_latest(),
        // `q` and Ctrl+C: the detailed transcript is done (`close_transcript_overlay`)
        pager::Msg::Close | pager::Msg::Action => modes.close(),
    }
}
