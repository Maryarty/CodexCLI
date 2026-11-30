//! The questions' editor of the slot and what its outcomes and the turn's end do (`chatwidget/
//! questions.rs`).

use std::rc::Rc;

use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Handler, Key};

use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::question_reply::{Intent as QuestionIntent, recovered};
use codex_tui_core::screens::{ScreenThreadIntent, chat};
use codex_tui_core::threads::{LiveTurnEnd, Queued, ThreadModel, UserMessage};

use crate::app::view::Hs;
use crate::pages::session::composer::{burst, strings as composer_strings};
use crate::sheets::approvals::questions::{AQuestion, AsyncQuestions, Host, Outcome, Seed};
use crate::widgets::thread_ui::ThreadUi;

use super::asking;

fn waiting<S: 'static>(cx: &mut Cx<'_, S>, thread: &ThreadId) -> Rc<Vec<AQuestion>> {
    let thread = thread.clone();
    select::<FeatureStates, Rc<Vec<AQuestion>>, _>(cx, move |features| {
        Rc::new(
            features
                .async_questions
                .of(&thread)
                .iter()
                .map(|q| AQuestion {
                    id: q.id.clone(),
                    title: q.title.clone(),
                    options: q.options.clone(),
                })
                .collect(),
        )
    })
}

/// The editor of the waiting questions (`chatwidget/questions.rs`), keyed so it keeps its state.
pub(super) fn questions_editor<S: 'static>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    on_outcome: &Handler<Outcome>,
) -> AnyWidget {
    let thread = read::<ThreadModel, _>(cx);
    AnyWidget::from(AsyncQuestions {
        questions: waiting(cx, thread.id()),
        seed: Seed::default(),
        queued: !thread.queue().is_empty() || !thread.rejected_steers().is_empty(),
        options_only: false,
        fit: true,
        saved: Some(ui.questions.0.saved.clone()),
        host: Some(Host(ui.clone())),
        on_outcome: Some(on_outcome.clone()),
    })
    .with_key(Key::value("questions"))
}

/// The edit-queued key: the questions editor opens when questions wait, else the newest queued
/// message comes back to the composer.
pub(in crate::pages::session) fn edit_queued<S: 'static>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    hs: &Hs,
) -> bool {
    let thread = read::<ThreadModel, _>(cx);
    if asking(cx, thread.id()) > 0 && !ui.questions.is_open() {
        ui.questions.set_open(true);
        return true;
    }
    if !ui.questions.is_open() {
        pop_queued(cx, hs);
    }
    false
}

/// The newest queued message back to the composer (`ThreadIntent::EditQueued`).
pub(in crate::pages::session) fn pop_queued<S: 'static>(cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    if !thread.queue().is_empty() || !thread.rejected_steers().is_empty() {
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::EditQueued);
        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
    }
}

/// What the editor's outcome does.
pub(super) fn question_outcome<S: 'static>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    hs: &Hs,
    outcome: Outcome,
) {
    let thread = read::<ThreadModel, _>(cx);
    let resolve = |cx: &mut Cx<'_, S>, id: String| {
        let thread = thread.id().clone();
        crate::features::verb(cx, QuestionIntent::Resolve { thread, id });
    };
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
                ui.questions.mark_answered(true);
                resolve(cx, id);
            }
        }
        Outcome::Skip { id } => resolve(cx, id),
        Outcome::Edge { forward: false } => {
            ui.questions.set_open(false);
        }
        Outcome::Edge { forward: true } => {
            if !thread.queue().is_empty() || !thread.rejected_steers().is_empty() {
                ui.questions.set_open(false);
                pop_queued(cx, hs);
            }
        }
        Outcome::Seen => {
            let thread = thread.id().clone();
            crate::features::verb(cx, QuestionIntent::Snooze { thread });
        }
        Outcome::Interrupt => {
            if thread.can_interrupt() {
                cx.emit(&hs.interrupt, thread.id().clone());
            }
        }
    }
}

/// A turn whose questions were left ends: their answers come back to the draft (or are dropped),
/// the editor closes when none waits any more.
pub(in crate::pages::session) fn turn_ended<S: 'static>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    thread: ThreadId,
    end: LiveTurnEnd,
) {
    let model = read::<ThreadModel, _>(cx);
    if model.id() != &thread || !ui.questions.0.ended.take(&model, &end.turn) {
        return;
    }
    if let Some(restore) = &end.restore {
        crate::pages::session::composer::edges::restore(ui, cx, restore, false);
    }
    recover(ui, cx, &thread, &end);
    crate::features::verb(
        cx,
        QuestionIntent::TurnEnded {
            thread,
            turn: end.turn,
        },
    );
}

fn recover<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, thread: &ThreadId, end: &LiveTurnEnd) {
    let features = read::<FeatureStates, _>(cx);
    let waiting = features.async_questions.of(thread);
    let ended = waiting
        .iter()
        .filter(|q| q.turn == end.turn)
        .collect::<Vec<_>>();
    if ended.is_empty() {
        return;
    }
    let mut drafts = Vec::new();
    {
        let mut saved = ui.questions.0.saved.borrow_mut();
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
        ui.questions.set_open(false);
    }
    if !drafts.is_empty() {
        let table = composer_strings::of(cx);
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
}
