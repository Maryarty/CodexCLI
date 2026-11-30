//! Select mode (`leader [`): a keyboard caret and mark over the rows' text, built on
//! SelectionAreaController (select_between, caret decorations): rtwk has no keyboard caret.

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::focus::KeyPress;

/// Where the caret is: a row and a byte in its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub row: usize,
    pub byte: usize,
}

#[derive(Clone)]
pub struct SelectController {
    pub caret: Rc<ValueNotifier<Caret>>,
    pub mark: Rc<ValueNotifier<Option<Caret>>>,
}

impl SelectController {
    /// A key of the mode; true when taken.
    pub fn key(&self, key: &KeyPress) -> bool {
        false
    }
}

impl Default for SelectController {
    fn default() -> Self {
        SelectController {
            caret: Rc::new(ValueNotifier::new(Caret::default())),
            mark: Rc::new(ValueNotifier::new(None)),
        }
    }
}
