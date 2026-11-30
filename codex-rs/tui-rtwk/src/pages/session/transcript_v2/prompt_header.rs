//! The pinned prompt over the list: the prompt of the turn whose rows are at the top.
//! Needs the list's first visible row: rtwk has no public visible range (gap, minimal example
//! required before a row) — `RenderList::item_place` probing until then.

use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

#[derive(Clone, PartialEq)]
pub struct PromptHeader;

impl_widget!(stateless eq PromptHeader);

impl StatelessWidget for PromptHeader {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        rtwk::layout::SizedBox::shrink().into()
    }
}
