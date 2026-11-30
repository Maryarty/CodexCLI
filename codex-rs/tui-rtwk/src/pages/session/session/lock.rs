//! Retired: read-only and provider-error lock key handlers now live on the focused
//! `ReadOnlyNotice` and `ProviderLock` widgets in `pages/session/composer_slot/`.
//!
//! These empty signatures stay only while `session_page.rs` (held by another slice) still names
//! them; delete this file whole (`git rm`) when `session_page.rs` removes its `mod lock;` and
//! `ChatMsg::{RetryWriter, ForkWriter, ProviderContinue, ProviderNew, ProviderOthers}` arms.

use rtwk::Cx;

use crate::app::view::Hs;
use crate::widgets::thread_ui::Modes;

use super::ChatState;

pub(super) fn retry(_cx: &mut Cx<'_, ChatState>, _hs: &Hs) {}

pub(super) fn provider_continue(_cx: &mut Cx<'_, ChatState>, _hs: &Hs) {}

pub(super) fn provider_new(_cx: &mut Cx<'_, ChatState>, _hs: &Hs) {}

pub(super) fn provider_others(_modes: &Modes, _cx: &mut Cx<'_, ChatState>) -> bool {
    false
}

impl ChatState {
    pub(super) fn fork_writer(&mut self, _cx: &mut Cx<'_, ChatState>, _hs: &Hs) -> bool {
        false
    }
}
