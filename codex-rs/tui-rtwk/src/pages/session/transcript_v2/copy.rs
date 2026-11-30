//! Copy mode (`/copy`): pick a target (a message, a code block), mark it, copy its source on
//! Enter. Target choice and Markdown serialization are core's; this marks and sends.

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::focus::KeyPress;

#[derive(Clone)]
pub struct CopyController {
    /// The target under the cursor (row index), none before the first move.
    pub target: Rc<ValueNotifier<Option<usize>>>,
}

impl CopyController {
    /// A key of the mode; true when taken.
    pub fn key(&self, key: &KeyPress) -> bool {
        false
    }
}

impl Default for CopyController {
    fn default() -> Self {
        CopyController {
            target: Rc::new(ValueNotifier::new(None)),
        }
    }
}
