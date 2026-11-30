//! The normal composer branch of `ComposerSlot` (tree §1b): applies `ComposerState` and the
//! Cloud-switch wait restriction (`SessionSlice::cloud_switch == Connecting` ->
//! `Restricted::DraftHandoff`), and wraps in `thread_scope` for multi-pane workspaces.

use std::rc::Rc;

use rtwk::focus::FocusNode;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Handler, StatelessWidget, impl_widget};

use codex_tui_core::app::{CloudSwitch, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::composer::{ComposerState, composer_state};

use crate::pages::session::Presentation;
use crate::pages::session::composer::{Composer, Placeholder};
use crate::widgets::thread_scope::thread_scope;
use crate::widgets::thread_ui::ThreadUi;

/// Props passed to `ComposerBox` from `ComposerSlot`.
#[derive(Clone)]
pub(in crate::pages::session) struct ComposerBoxProps {
    pub ui: Rc<ThreadUi>,
    pub focus: FocusNode,
    pub presentation: Presentation,
    pub on_changed: Handler<Rc<str>>,
    pub on_submitted: Handler<Rc<str>>,
    pub on_picked: Handler<Rc<str>>,
    pub on_queue: Handler<()>,
    pub side_conversation_active: bool,
    pub searching: bool,
}

impl PartialEq for ComposerBoxProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.focus == other.focus
            && self.presentation == other.presentation
            && self.on_changed == other.on_changed
            && self.on_submitted == other.on_submitted
            && self.on_picked == other.on_picked
            && self.on_queue == other.on_queue
            && self.side_conversation_active == other.side_conversation_active
            && self.searching == other.searching
    }
}

/// The composer node inside `ComposerSlot`.
#[derive(Clone, PartialEq)]
pub(super) struct ComposerBox {
    pub props: ComposerBoxProps,
}

impl_widget!(stateless eq ComposerBox);

impl StatelessWidget for ComposerBox {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let p = &self.props;
        let closing = select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.shutting_down);
        let setting_up =
            select::<FeatureStates, bool, _>(cx, |features| features.windows_sandbox.setting_up());
        let cloud_connecting = select::<SessionSlice, bool, _>(cx, |session| {
            session.cloud_switch == Some(CloudSwitch::Connecting)
        });
        let (thread_id, task_running, held) = select::<ThreadModel, _, _>(cx, move |thread| {
            (
                thread.id().clone(),
                thread.task_running(),
                composer_state(thread, closing),
            )
        });
        let mut composer = Composer::new(p.ui.clone(), p.focus.clone())
            .passive(!p.presentation.focused())
            .on_changed(p.on_changed.clone())
            .on_submitted(p.on_submitted.clone())
            .on_picked(p.on_picked.clone())
            // The queue key when it is not Tab (`composer.queue`): Tab is the page's.
            .on_queue(p.on_queue.clone())
            .queueing(task_running);
        match held {
            ComposerState::ParentOwned => composer = composer.worded(Placeholder::ParentOwned),
            ComposerState::ShuttingDown => composer = composer.disabled(Placeholder::ShuttingDown),
            ComposerState::Unavailable => {
                composer = composer.restricted(Restricted::UnavailableThread)
            }
            ComposerState::Open if setting_up => {
                composer = composer.disabled(Placeholder::SetupRunning);
            }
            // A side conversation asks for a follow-up (`set_side_conversation_active`).
            ComposerState::Open if p.side_conversation_active => {
                composer = composer.worded(Placeholder::Side);
            }
            ComposerState::ReadOnly | ComposerState::Disabled | ComposerState::Open => {}
        }
        // Cloud switch wait: keep the draft editable while Cloud prepares the destination,
        // swallowing Enter, Tab and the queue key (`RestrictedInputMode::DraftHandoff`).
        if held == ComposerState::Open && cloud_connecting {
            composer = composer.restricted(Restricted::DraftHandoff);
        }
        if p.searching {
            composer = composer.with_history_field(true);
        }
        let composer = AnyWidget::from(composer);
        if p.presentation == Presentation::Solo {
            composer
        } else {
            thread_scope(&thread_id, composer)
        }
    }
}
