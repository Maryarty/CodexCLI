//! Per-thread UI slots held on [`super::thread_ui::ThreadUi`]: the first prompt (the unnamed tab's
//! label) and the async-questions editor's open flag and saved drafts.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rtwk::Str;
use rtwk::foundation::{Listenable, ValueNotifier};

use crate::sheets::approvals::questions::Kept;
use crate::widgets::directives::AppliedQuestionEnds;

// ---- Small per-thread UI slots ---------------------------------------------------------------

/// The first displayed prompt remains the unnamed tab's label when later turns are sent.
#[derive(Clone, Default)]
pub struct FirstPrompt(pub Rc<RefCell<Option<Str>>>);

impl PartialEq for FirstPrompt {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Per-thread async-questions editor state (open flag, saved drafts, applied ends): the open flag
/// is a listenable, so what stands where the composer is (and what hides while the editor shows)
/// follows it by listening.
#[derive(Clone, Default)]
pub struct QuestionsHold(pub(crate) Rc<QuestionsInner>);

impl PartialEq for QuestionsHold {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl QuestionsHold {
    /// The editor of the waiting questions is open.
    pub fn is_open(&self) -> bool {
        self.0.open.value()
    }

    /// Opens or closes the editor (listeners hear a change only); whether it was open.
    pub fn set_open(&self, open: bool) -> bool {
        let was = self.0.open.value();
        self.0.open.set_value(open);
        was
    }

    /// What a widget listens to for the editor to open or close.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.0.open.clone()
    }

    /// An answer went out from the editor: the next accepted submit is not the composer's.
    pub fn mark_answered(&self, answered: bool) {
        self.0.answered.set(answered);
    }

    /// Whether the submit the model accepted was an answer (and forget it).
    pub fn take_answered(&self) -> bool {
        self.0.answered.replace(false)
    }
}

pub(crate) struct QuestionsInner {
    pub(crate) open: Rc<ValueNotifier<bool>>,
    pub(crate) answered: Cell<bool>,
    pub(crate) saved: Rc<RefCell<Kept>>,
    pub(crate) ended: AppliedQuestionEnds,
}

impl Default for QuestionsInner {
    fn default() -> Self {
        QuestionsInner {
            open: Rc::new(ValueNotifier::new(false)),
            answered: Cell::new(false),
            saved: Rc::default(),
            ended: AppliedQuestionEnds::default(),
        }
    }
}
