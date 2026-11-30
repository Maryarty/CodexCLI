//! F4: the keys of a list walk the folds of the turn details (their ExpansionControllers).

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::focus::KeyPress;

#[derive(Clone)]
pub struct ActivityController {
    /// The fold in focus (index into `Folds`).
    pub focused: Rc<ValueNotifier<Option<usize>>>,
}

impl ActivityController {
    /// A key of the walk; true when taken.
    pub fn key(&self, key: &KeyPress) -> bool {
        false
    }
}

impl Default for ActivityController {
    fn default() -> Self {
        ActivityController {
            focused: Rc::new(ValueNotifier::new(None)),
        }
    }
}
