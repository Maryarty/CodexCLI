//! `BackendControl` (`session-page-tree.md` §1): self-selecting leaf showing
//! the new-conversation backend cycle control (`Local  ⌃x b to cycle`) above
//! the composer while the session offers backend cycling on an empty thread.

use rtwk::layout::{Row, SizedBox};
use rtwk::provider::{read, select};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::app::{BackendLabel, Session, SessionSlice};
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::pages::session::strings as chat_strings;

/// Self-selecting leaf showing the backend cycle control while eligible and not hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::pages::session) struct BackendControl {
    /// Hidden while reverse search, the shortcut overlay, or the presets menu is open.
    pub hidden: bool,
}

impl_widget!(stateless eq BackendControl);

impl StatelessWidget for BackendControl {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some(label) = selected_label(cx, self.hidden) else {
            return SizedBox::shrink().into();
        };
        let tokens = Tokens::of(cx);
        let words = chat_strings::of(cx);
        Row::new()
            .child(SizedBox::new(Some(2), None, None))
            .child(Text::new(words.backend(label)))
            .child(SizedBox::new(Some(2), None, None))
            .child(Text::new(words.backend_key))
            .child(Text::new(words.backend_cycle).style(tokens.dim()))
            .into()
    }
}

/// Selects the backend cycle label if visible (used by [`BackendControl`] and by the
/// page's `ChangeHost` `CallbackAction::enabled(..)`).
pub(in crate::pages::session) fn selected_label<S: 'static>(
    cx: &mut Cx<'_, S>,
    hidden: bool,
) -> Option<BackendLabel> {
    if hidden {
        return None;
    }
    let offer =
        select::<ScreenStates, Option<BackendLabel>, _>(cx, |states| states.agents.cycle_offer())?;
    let (ready, active) = select::<SessionSlice, (bool, Option<ThreadId>), _>(cx, |session| {
        (session.status == Session::Ready, session.active.clone())
    });
    if !ready {
        return None;
    }
    let eligible = select::<ThreadModel, bool, _>(cx, move |thread| {
        active.as_ref() == Some(thread.id())
            && thread.transcript().is_empty()
            && !thread.is_running()
            && thread.queue().is_empty()
            && thread.last_submit().is_none()
    });
    eligible.then_some(offer)
}

/// Whether the `ChangeHost` page action is enabled (tree §2, §3): true while `BackendControl`
/// shows.
pub(in crate::pages::session) fn is_visible<S: 'static>(cx: &mut Cx<'_, S>, hidden: bool) -> bool {
    selected_label(cx, hidden).is_some()
}

/// Live provider check used by `ChatState::update` when handling `ChangeHost` / `Cycle`.
pub(in crate::pages::session) fn can_cycle<S: 'static>(cx: &mut Cx<'_, S>) -> bool {
    let session = read::<SessionSlice, _>(cx);
    let thread = read::<ThreadModel, _>(cx);
    let offer = read::<ScreenStates, _>(cx).agents.cycle_offer();
    session.cycle_label(&thread, offer).is_some()
}
