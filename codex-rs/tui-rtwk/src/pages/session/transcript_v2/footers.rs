//! The rows the transcript's modes put above the composer: Find's query and status, browsing's
//! hint, the follow gap. Each a widget listening to its controller; spellings via `footer_fit`.

use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

/// Find's two rows (query field, status).
#[derive(Clone, PartialEq)]
pub struct FindFooter;

impl_widget!(stateless eq FindFooter);

impl StatelessWidget for FindFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        rtwk::layout::SizedBox::shrink().into()
    }
}
