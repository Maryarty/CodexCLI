//! The pinned prompt over the list: the prompt of the turn whose rows are at the top.
//! Needs the list's first visible row through the public API only (ListController item_of /
//! selection_point / ensure_index_visible, ScrollController offset) — no render tree in the app.
//! If no public visible range suffices: a minimal example first, then a gap row.

use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

#[derive(Clone, PartialEq)]
pub struct PromptHeader;

impl_widget!(stateless eq PromptHeader);

impl StatelessWidget for PromptHeader {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        rtwk::layout::SizedBox::shrink().into()
    }
}
