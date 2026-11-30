//! Self-selecting `QuestionSummary` leaf (`session-page-tree.md` §1):
//! `  ? N questions` (and countdown in its last 20 s) while questions wait and
//! their editor is closed.

use rtwk::layout::SizedBox;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::threads::ThreadModel;

/// Self-selecting leaf for waiting async questions while their editor is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::pages::session) struct QuestionSummary {
    /// True while the questions editor stands in the composer's place.
    pub editing: bool,
}

impl_widget!(stateless eq QuestionSummary);

impl StatelessWidget for QuestionSummary {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if self.editing {
            return SizedBox::shrink().into();
        }
        let thread = select::<ThreadModel, ThreadId, _>(cx, |thread| thread.id().clone());
        let (count, countdown) =
            select::<FeatureStates, (usize, Option<u64>), _>(cx, move |features| {
                (
                    features.async_questions.of(&thread).len(),
                    features.async_questions.countdown(&thread),
                )
            });
        if count == 0 {
            return SizedBox::shrink().into();
        }
        crate::pages::session::status::QuestionSummary { count, countdown }.into()
    }
}
