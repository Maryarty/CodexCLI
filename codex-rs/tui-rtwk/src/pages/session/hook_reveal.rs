//! Compat stub while `mod.rs` / `session_page.rs` / `session/frame.rs` are
//! held by `sp-transcript`'s claim. All 300 ms hook-reveal timing now lives in
//! `activity::StatusRowState`; this stub holds no state, starts no timers, and
//! always returns `None`. Delete this file whole once `mod.rs` removes
//! `mod hook_reveal;`.

use rtwk::{Cx, State};

use codex_tui_core::threads::hooks::RunningHook;

/// No-op compat placeholder for `ChatState::hooks` until `session_page.rs`
/// removes the field.
#[derive(Default)]
pub(super) struct Reveal {
    _compat: (),
}

impl Reveal {
    pub(super) fn shown<S: State>(
        &self,
        _runs: &[RunningHook],
        _cx: &mut Cx<'_, S>,
        _due: S::Msg,
    ) -> Option<String>
    where
        S::Msg: Clone + PartialEq,
    {
        None
    }

    pub(super) fn dispose(&self) {}
}
