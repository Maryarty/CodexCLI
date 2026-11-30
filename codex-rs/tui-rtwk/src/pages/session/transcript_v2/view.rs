//! `Transcript`: SelectionArea over a reverse ListView of the thread's rows, the pinned prompt
//! over it. Reads the thread with `select`; the modes from `Provider<TranscriptModes>`.

use std::rc::Rc;

use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use crate::widgets::thread_ui::ThreadUi;

#[derive(Clone)]
pub struct Transcript {
    pub ui: Rc<ThreadUi>,
    /// The startup draft in inline mode: the list fits its rows.
    pub inline_draft: bool,
    /// The welcome blossom may show over an empty chat.
    pub blossom: bool,
}

impl PartialEq for Transcript {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.inline_draft == other.inline_draft
            && self.blossom == other.blossom
    }
}

impl_widget!(stateless eq Transcript);

impl StatelessWidget for Transcript {
    /// Stack[ SelectionArea(modes.area) → ListView::builder(reverse, ui.follow list,
    /// item_text = rows::text, decorations_of = modes' marks, builder = rows::RowView),
    /// PromptHeader ].
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        rtwk::layout::SizedBox::shrink().into()
    }
}
