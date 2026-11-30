//! The questions the model asked while it works (`chatwidget/questions.rs`,
//! `bottom_pane/questions.rs`): `QuestionsEditor` stands in the composer's place while
//! `QuestionsController` is open and waiting questions exist.
//!
//! Tree §8.2: `open` and unfinished `saved` drafts live on `QuestionsController` (per-thread,
//! surviving unmount and thread switches; held via `ThreadUi::held` until `widgets/thread_ui.rs`
//! is free to add `pub questions: QuestionsController`); `answered` lives in `QuestionsEditor`'s
//! `State`.

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{ThreadId, TurnId};
use codex_tui_core::question_reply::{Intent, recovered};
use codex_tui_core::screens::{ScreenThreadIntent, chat};
use codex_tui_core::threads::{LiveTurnEnd, Queued, ThreadModel, UserMessage};

use crate::app::view::Hs;
use crate::pages::session::composer::{burst, strings};
use crate::sheets::approvals::questions::{AQuestion, AsyncQuestions, Host, Kept, Outcome, Seed};
use crate::widgets::directives::AppliedQuestionEnds;
use crate::widgets::thread_ui::ThreadUi;

/// The open state and unfinished drafts of the model's async questions for one thread.
///
/// Survives unmount and thread switches (tree §8.2); `answered` lives in `QuestionsEditor`'s
/// `State`, not here.
#[derive(Clone, Default)]
pub struct QuestionsController(Rc<QuestionsData>);

struct QuestionsData {
    open: Rc<ValueNotifier<bool>>,
    saved: Rc<RefCell<Kept>>,
    ended: Rc<AppliedQuestionEnds>,
}

impl Default for QuestionsData {
    fn default() -> Self {
        Self {
            open: Rc::new(ValueNotifier::new(false)),
            saved: Rc::default(),
            ended: Rc::default(),
        }
    }
}

impl PartialEq for QuestionsController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl QuestionsController {
    /// The per-thread controller stored with `ui` (survives unmount and thread switches).
    pub fn of(ui: &ThreadUi) -> Self {
        ui.held(Self::default)
    }

    /// Whether the questions editor is currently open.
    pub fn is_open(&self) -> bool {
        self.0.open.value()
    }

    /// Opens the editor; returns whether the state changed.
    #[allow(dead_code)]
    pub fn open(&self) -> bool {
        if self.0.open.value() {
            false
        } else {
            self.0.open.set_value(true);
            true
        }
    }

    /// Closes the editor; returns whether the state changed.
    pub fn close(&self) -> bool {
        if self.0.open.value() {
            self.0.open.set_value(false);
            true
        } else {
            false
        }
    }

    /// Notifies listeners when the editor opens or closes.
    pub fn listenable(&self) -> Rc<ValueNotifier<bool>> {
        self.0.open.clone()
    }

    /// The unfinished drafts and cursors kept across closings and thread switches.
    pub fn saved(&self) -> Rc<RefCell<Kept>> {
        self.0.saved.clone()
    }

    /// Claims a live turn end once while core holds its acknowledgement open.
    pub fn take_turn_end(&self, thread: &ThreadModel, turn: &TurnId) -> bool {
        self.0.ended.take(thread, turn)
    }
}

/// Close the ended turn's questions and append their unsent answers to the main draft.
pub(in crate::pages::session) fn recover_turn_end<S: 'static>(
    thread: &ThreadId,
    end: &LiveTurnEnd,
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
) -> bool {
    let features = read::<FeatureStates, _>(cx);
    let waiting = features.async_questions.of(thread);
    let ended = waiting
        .iter()
        .filter(|q| q.turn == end.turn)
        .collect::<Vec<_>>();
    if ended.is_empty() {
        return false;
    }
    let controller = QuestionsController::of(ui);
    let mut drafts = Vec::new();
    {
        let saved_rc = controller.saved();
        let mut saved = saved_rc.borrow_mut();
        for q in &ended {
            if end.recover_questions {
                if let Some(answer) = saved.take_answer(&q.id, cx)
                    && let Some(draft) = recovered(&q.title, &answer)
                {
                    drafts.push(draft);
                }
            } else {
                saved.discard_answer(&q.id);
            }
        }
    }
    if ended.len() == waiting.len() {
        controller.close();
    }
    if !drafts.is_empty() {
        let table = strings::of(cx);
        let drafts = drafts.join("\n\n");
        ui.draft.edit_stored(&ui.composer, || {
            burst::flush_pending(
                &ui.draft,
                &ui.composer,
                |chars| table.pasted(chars),
                |n| table.image(n),
            );
            ui.draft
                .append_recovered_drafts(&ui.composer, &drafts, |chars| table.pasted(chars));
        });
    }
    true
}

/// The async-questions editor mounted in `ComposerSlot`.
#[derive(Clone)]
pub(super) struct QuestionsEditor {
    pub ui: Rc<ThreadUi>,
    /// Told when an answer goes out so `Edge::Submitted` keeps the main composer's draft.
    pub on_answer_sent: Option<Handler<()>>,
    /// Told when the editor closes (`Outcome::Edge`), keeping legacy `ChatState::asking` in sync
    /// until `session_page.rs` is retired.
    pub on_close: Option<Handler<()>>,
}

impl PartialEq for QuestionsEditor {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.on_answer_sent == other.on_answer_sent
            && self.on_close == other.on_close
    }
}

pub(super) struct QuestionsEditorState {
    /// An answer went out from this editor (`Edge::Submitted` is its, not the composer's).
    answered: bool,
    ui: Rc<ThreadUi>,
}

impl StatefulWidget for QuestionsEditor {
    type State = QuestionsEditorState;

    fn create_state(&self) -> Self::State {
        QuestionsEditorState {
            answered: false,
            ui: self.ui.clone(),
        }
    }
}

impl_widget!(stateful eq QuestionsEditor);

impl QuestionsEditorState {
    fn close(&self, w: &QuestionsEditor, cx: &mut Cx<'_, Self>) {
        QuestionsController::of(&w.ui).close();
        if let Some(on_close) = &w.on_close {
            cx.emit(on_close, ());
        }
    }
}

impl State for QuestionsEditorState {
    type Widget = QuestionsEditor;
    type Msg = Outcome;

    fn init_state(&mut self, w: &QuestionsEditor, _: &mut Cx<'_, Self>) {
        self.ui = w.ui.clone();
    }

    fn did_update_widget(
        &mut self,
        _: &QuestionsEditor,
        w: &QuestionsEditor,
        _: &mut Cx<'_, Self>,
    ) {
        self.ui = w.ui.clone();
    }

    fn dispose(&mut self) {
        // Any unmount (all questions resolved remotely, thread switch, lock or safety menu) closes
        // the editor while keeping unfinished drafts in `QuestionsController::saved`.
        QuestionsController::of(&self.ui).close();
    }

    fn update(&mut self, outcome: Outcome, w: &QuestionsEditor, cx: &mut Cx<'_, Self>) -> Rebuild {
        let thread = read::<ThreadModel, _>(cx);
        let hs = read::<Hs, _>(cx);
        match outcome {
            Outcome::Submit { id, reply, queue } => {
                let owned = thread.screen_slots().chat.parent_owned;
                let message = UserMessage::text(reply);
                if queue && !owned {
                    let intent = chat::ThreadIntent::Queue(Queued::of(message, false));
                    cx.emit(
                        &hs.thread_screen,
                        (thread.id().clone(), ScreenThreadIntent::Chat(intent)),
                    );
                } else {
                    cx.emit(&hs.submit, (Some(thread.id().clone()), message));
                }
                if !owned {
                    self.answered = true;
                    if let Some(on_answer_sent) = &w.on_answer_sent {
                        cx.emit(on_answer_sent, ());
                    }
                    dismiss(thread.id(), id, cx);
                }
            }
            Outcome::Skip { id } => dismiss(thread.id(), id, cx),
            Outcome::Edge { forward: false } => {
                self.close(w, cx);
            }
            // Past the last question, the newest queued message comes back to the composer.
            Outcome::Edge { forward: true } => {
                if !thread.queue().is_empty() || !thread.rejected_steers().is_empty() {
                    self.close(w, cx);
                    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::EditQueued);
                    cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
                }
            }
            // The editor is in front of the questions: their countdown stops.
            Outcome::Seen => {
                let thread = thread.id().clone();
                crate::features::verb(cx, Intent::Snooze { thread });
                return Rebuild::No;
            }
            Outcome::Interrupt => {
                if thread.can_interrupt() {
                    cx.emit(&hs.interrupt, thread.id().clone());
                }
            }
        }
        Rebuild::Yes
    }

    fn build(&self, w: &QuestionsEditor, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (thread_id, queued) = select::<ThreadModel, _, _>(cx, |thread| {
            (
                thread.id().clone(),
                !thread.queue().is_empty() || !thread.rejected_steers().is_empty(),
            )
        });
        let questions = select::<FeatureStates, Rc<Vec<AQuestion>>, _>(cx, move |features| {
            Rc::new(
                features
                    .async_questions
                    .of(&thread_id)
                    .iter()
                    .map(|q| AQuestion {
                        id: q.id.clone(),
                        title: q.title.clone(),
                        options: q.options.clone(),
                    })
                    .collect(),
            )
        });
        let controller = QuestionsController::of(&w.ui);
        let _ = self.answered;
        AnyWidget::from(AsyncQuestions {
            questions,
            seed: Seed::default(),
            queued,
            options_only: false,
            fit: true,
            saved: Some(controller.saved()),
            host: Some(Host(w.ui.clone())),
            on_outcome: Some(cx.map(|outcome| outcome)),
        })
        .with_key(Key::value("questions"))
    }
}

fn dismiss<S: 'static>(thread: &ThreadId, id: String, cx: &mut Cx<'_, S>) {
    let thread = thread.clone();
    crate::features::verb(cx, Intent::Resolve { thread, id });
}
