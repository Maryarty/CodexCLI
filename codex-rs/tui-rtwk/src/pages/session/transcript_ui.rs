//! Per-thread UI slots held on [`super::thread_ui::ThreadUi`]: the first prompt (the unnamed tab's
//! label) and the async-questions editor's open flag and saved drafts.

use std::rc::Rc;

use rtwk::Str;
use rtwk::foundation::{Listenable, ValueNotifier};

use codex_tui_core::ids::TurnId;
use codex_tui_core::threads::ThreadModel;

use crate::sheets::approvals::questions::SavedAnswers;
use crate::widgets::directives::AppliedQuestionEnds;

// ---- Small per-thread UI slots ---------------------------------------------------------------

/// The first displayed prompt remains the unnamed tab's label when later turns are sent.
#[derive(Clone)]
pub struct FirstPrompt(pub Rc<ValueNotifier<Option<Str>>>);

impl Default for FirstPrompt {
    fn default() -> Self {
        FirstPrompt(Rc::new(ValueNotifier::new(None)))
    }
}

impl PartialEq for FirstPrompt {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl FirstPrompt {
    /// The recorded first prompt, if one has been seen.
    pub fn get(&self) -> Option<Str> {
        self.0.value()
    }

    /// Records the first non-empty prompt once, notifying listeners when set.
    pub fn record_once(&self, prompt: Str) {
        if self.0.with(Option::is_none) {
            self.0.set_value(Some(prompt));
        }
    }

    /// Notifies when the first prompt is recorded.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.0.clone()
    }
}

/// Per-thread async-questions editor state (open flag, saved drafts, applied ends): the open flag
/// is a listenable, so what stands where the composer is (and what hides while the editor shows)
/// follows it by listening.
#[derive(Clone, Default)]
pub struct QuestionsHold(Rc<QuestionsInner>);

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
        self.0.answered.set_value(answered);
    }

    /// Whether the submit the model accepted was an answer (and forget it).
    pub fn take_answered(&self) -> bool {
        let was = self.0.answered.value();
        self.0.answered.set_value(false);
        was
    }

    /// Controller holding drafts and selections across editor open/close cycles.
    pub fn saved(&self) -> SavedAnswers {
        self.0.saved.clone()
    }

    /// Takes the saved draft for question `id` (flushing any burst/history preview), if present.
    pub fn take_answer(&self, id: &str) -> Option<String> {
        self.0.saved.take_answer(id)
    }

    /// Drops any saved draft for question `id`.
    pub fn discard_answer(&self, id: &str) {
        self.0.saved.discard_answer(id);
    }

    /// Claims a live turn end for `turn` once so its question drafts are recovered at most once.
    pub fn take_ended(&self, model: &ThreadModel, turn: &TurnId) -> bool {
        self.0.ended.take(model, turn)
    }
}

struct QuestionsInner {
    open: Rc<ValueNotifier<bool>>,
    answered: ValueNotifier<bool>,
    saved: SavedAnswers,
    ended: AppliedQuestionEnds,
}

impl Default for QuestionsInner {
    fn default() -> Self {
        QuestionsInner {
            open: Rc::new(ValueNotifier::new(false)),
            answered: ValueNotifier::new(false),
            saved: SavedAnswers::default(),
            ended: AppliedQuestionEnds::default(),
        }
    }
}
