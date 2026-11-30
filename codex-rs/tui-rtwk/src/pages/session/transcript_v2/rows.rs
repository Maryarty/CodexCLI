//! The rows of the list: what the thread's transcript shows, one widget per row from cells/,
//! folds as ExpansionTiles. The grouping into turns and folds is core's (`threads` plan).

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::{AnyWidget, Cx};

/// One row of the list (an index into the thread's projection, chosen by core).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub index: usize,
}

/// The fold controllers by fold id, kept across builds (F4 walks them).
#[derive(Clone)]
pub struct Folds(pub Rc<ValueNotifier<Vec<(u64, rtwk::layout::ExpansionController)>>>);

/// The widget of `row`: the cells/ widget, or an ExpansionTile for a fold.
pub fn row_view<S: 'static>(cx: &mut Cx<'_, S>, row: &Row) -> AnyWidget {
    rtwk::layout::SizedBox::shrink().into()
}

/// The plain text of `row` as the SelectionArea and Find see it (`ListView::item_text`).
pub fn text_of(row: &Row) -> String {
    String::new()
}

impl Default for Folds {
    fn default() -> Self {
        Folds(Rc::new(ValueNotifier::new(Vec::new())))
    }
}
