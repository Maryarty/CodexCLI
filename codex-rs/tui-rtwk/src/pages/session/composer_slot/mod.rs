//! `ComposerSlot` (Session Page node 6, `docs/rtwk-port/session-page-tree.md` §1):
//! a `StatelessWidget` selecting thread state and mounting one of:
//! - `ProviderLock` (`Focus` + `KeyBindings`: `c`, `n`, `esc`)
//! - `ReadOnlyNotice` (`Focus` + `KeyBindings`: `r`, `f`, `q`, `esc`, `left`; switches to
//!   `ForkWait` while a fork is in flight and ends it on `Edge::ForkFailed`)
//! - `QuestionsEditor` (`Focus` + own keys; `open` and unfinished drafts in `QuestionsController`,
//!   `answered` in its own `State`)
//! - `ComposerBox` (with `ComposerState` and Cloud-switch `Restricted::DraftHandoff`).

mod composer_box;
mod provider_lock;
pub(in crate::pages::session) mod questions;
mod read_only;

use std::rc::Rc;

use rtwk::foundation::ListenableBuilder;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Handler, StatelessWidget, impl_widget};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::threads::ThreadModel;

use crate::widgets::thread_scope::thread_scope;
use crate::widgets::thread_ui::ThreadUi;

pub(in crate::pages::session) use composer_box::ComposerBoxProps;
pub(in crate::pages::session) use questions::QuestionsController;

use composer_box::ComposerBox;
use provider_lock::{ProviderLock, lock_of_thread};
use questions::QuestionsEditor;
use read_only::ReadOnlyNotice;

/// What stands in the composer's place for the active thread.
#[derive(Clone)]
pub(in crate::pages::session) struct ComposerSlot {
    pub ui: Rc<ThreadUi>,
    pub focused: bool,
    /// Temporary bridge while `session_page.rs` (owned by another slice) still opens questions via
    /// `ChatState::edit_key`: when `true`, opens the questions editor alongside
    /// `QuestionsController`.
    pub open_questions: bool,
    pub on_questions_close: Option<Handler<()>>,
    pub on_answer_sent: Option<Handler<()>>,
    pub composer: ComposerBoxProps,
}

impl PartialEq for ComposerSlot {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.focused == other.focused
            && self.open_questions == other.open_questions
            && self.on_questions_close == other.on_questions_close
            && self.on_answer_sent == other.on_answer_sent
            && self.composer == other.composer
    }
}

impl_widget!(stateless eq ComposerSlot);

impl StatelessWidget for ComposerSlot {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (thread_id, provider, read_only) = select::<ThreadModel, _, _>(cx, |thread| {
            (
                thread.id().clone(),
                lock_of_thread(thread),
                thread.read_only(),
            )
        });
        if let Some(lock) = provider {
            return thread_scope(
                &thread_id,
                ProviderLock {
                    ui: self.ui.clone(),
                    lock,
                    focused: self.focused,
                },
            );
        }
        if read_only {
            return thread_scope(
                &thread_id,
                ReadOnlyNotice {
                    ui: self.ui.clone(),
                    focused: self.focused,
                },
            );
        }
        let asking_id = thread_id.clone();
        let asking = select::<FeatureStates, usize, _>(cx, move |features| {
            features.async_questions.of(&asking_id).len()
        });
        let controller = QuestionsController::of(&self.ui);
        let ui = self.ui.clone();
        let focused = self.focused;
        let open_questions = self.open_questions;
        let on_questions_close = self.on_questions_close.clone();
        let on_answer_sent = self.on_answer_sent.clone();
        let composer = self.composer.clone();
        ListenableBuilder::new(controller.listenable(), move |_, _| {
            if focused && asking > 0 && (open_questions || controller.is_open()) {
                thread_scope(
                    &thread_id,
                    QuestionsEditor {
                        ui: ui.clone(),
                        on_answer_sent: on_answer_sent.clone(),
                        on_close: on_questions_close.clone(),
                    },
                )
            } else {
                ComposerBox {
                    props: composer.clone(),
                }
                .into()
            }
        })
        .into()
    }
}
