//! Bridge between `session_page.rs` (while owned by another slice) and the native `ComposerSlot`
//! node (`pages/session/composer_slot/`).
//!
//! `ComposerSlot` itself is a `StatelessWidget` selecting thread state and mounting one of
//! `ProviderLock | ReadOnlyNotice (→ ForkWait) | QuestionsEditor | ComposerBox`. Once
//! `session_page.rs`, `session/bottom.rs` and `pages/session/mod.rs` are released, this file is
//! deleted whole (`git rm`) and `mod composer_slot;` moves to `pages/session/mod.rs`.

#[path = "../composer_slot/mod.rs"]
pub(in crate::pages::session) mod composer_slot;

use std::cell::RefCell;
use std::collections::BTreeSet;

use rtwk::layout::SizedBox;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Rebuild};

use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::composer::{ComposerState, composer_state};

use crate::pages::session::composer::Placeholder;
use crate::pages::session::composer::strings as composer_strings;
use crate::pages::session::composer::vim as composer_vim;
use crate::pages::session::footer::{Flash, Footer, Line};
use crate::pages::session::keys::Action;
use crate::pages::session::transcript;

use self::composer_slot::{ComposerBoxProps, ComposerSlot, QuestionsController};
use super::cloud_wait;
use super::frame::Frame;
use super::{Chat, ChatMsg, ChatState};

thread_local! {
    /// Threads whose latest `Edge::Submitted` came from `QuestionsEditor` rather than the main
    /// composer (temporary bridge while `ChatState` in `session_page.rs` is held by another slice).
    static QUESTION_ANSWERED: RefCell<BTreeSet<ThreadId>> = const { RefCell::new(BTreeSet::new()) };
}

fn mark_question_answered(thread: ThreadId) {
    QUESTION_ANSWERED.with(|set| {
        set.borrow_mut().insert(thread);
    });
}

pub(super) fn take_question_answered(thread: &ThreadId) -> bool {
    QUESTION_ANSWERED.with(|set| set.borrow_mut().remove(thread))
}

pub(super) fn clear_question_answered(thread: &ThreadId) {
    QUESTION_ANSWERED.with(|set| {
        set.borrow_mut().remove(thread);
    });
}

/// The composer's place and the footer's, and the footer's props where the page's own keys need
/// them (the status rows show the same hints).
pub(super) struct Slot {
    pub composer: AnyWidget,
    pub footer: AnyWidget,
    pub hints: Option<Footer>,
    /// What the empty draft says (the sparkle keeps its dots off the words).
    pub placeholder: &'static str,
    /// The composer's place is the editor of the model's questions (it brings its own surface
    /// and no footer).
    pub editing: bool,
}

pub(super) fn slot(state: &ChatState, w: &Chat, cx: &mut Cx<'_, ChatState>, frame: &Frame) -> Slot {
    let (thread, chat_strings) = (&frame.thread, frame.chat_strings);
    let searching = &frame.searching;
    let mut hints: Option<Footer> = None;
    let mut placeholder = frame.strings.chat.placeholder;
    let open_questions = state.editing(frame.run.asking);
    let editing = w.presentation.focused()
        && frame.provider.is_none()
        && !thread.read_only()
        && frame.run.asking > 0
        && (open_questions || QuestionsController::of(&w.ui).is_open());

    let closing = select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.shutting_down);
    let held = composer_state(thread, closing);
    if held == ComposerState::Open
        && !frame.setting_up
        && frame.drawn.flags.side_conversation_active
    {
        placeholder = Placeholder::Side.text(composer_strings::of(cx));
    }

    let answered_thread = thread.id().clone();
    let composer: AnyWidget = ComposerSlot {
        ui: w.ui.clone(),
        focused: w.presentation.focused(),
        open_questions,
        on_questions_close: Some(cx.callback_with(|state, (), _| {
            state.close_editor();
            Rebuild::Yes
        })),
        on_answer_sent: Some(cx.callback_with(move |_, (), _| {
            mark_question_answered(answered_thread.clone());
            Rebuild::No
        })),
        composer: ComposerBoxProps {
            ui: w.ui.clone(),
            focus: state.node.clone(),
            presentation: w.presentation,
            on_changed: cx.map(ChatMsg::Changed),
            on_submitted: cx.map(ChatMsg::Submit),
            on_picked: cx.map(ChatMsg::Picked),
            on_queue: cx.send(ChatMsg::QueueDraft),
            side_conversation_active: frame.drawn.flags.side_conversation_active,
            searching: searching.is_some(),
        },
    }
    .into();

    // `ProviderLock` and `ReadOnlyNotice` render their own footers (and hide them during
    // `ForkWait` or when Find is active); `QuestionsEditor` has no footer. Only `ComposerBox`
    // uses the legacy footer slot until Slice 1 (`FooterSlot`) lands.
    let footer: AnyWidget = if frame.provider.is_some()
        || thread.read_only()
        || editing
        || held == ComposerState::ShuttingDown
    {
        SizedBox::shrink().into()
    } else if let Some((query, status)) = searching.clone() {
        // Reverse history search: its row is the footer (`history_search_footer_line`).
        crate::pages::session::composer::search::footer(
            &w.ui,
            state.node.clone(),
            cx.map(ChatMsg::Changed),
            query,
            status,
        )
    } else if let Some(row) = crate::pages::session::composer::search::query_footer(cx, &w.ui.draft)
    {
        // Normal mode's `/` query: its row is the footer too.
        row
    } else {
        let line = if state.shortcuts {
            // Open: the footer is the close hint (`close_hint`).
            Line::Close
        } else if w.ui.modes.primed()
            && Targets::of(thread.transcript(), thread.can_load_history()).count > 0
        {
            Line::EscPrimed
        } else {
            Line::Passive
        };
        let props = Footer {
            line,
            // The startup draft has no agents page to go to yet.
            agents: !super::super::transcript_header::startup_draft(&frame.session)
                && composer_vim::agents_key_available(&w.ui.draft, &crate::keymap::keymap(cx)),
            draft_empty: state.draft_empty,
            shell: state.draft_shell,
            vim: w
                .ui
                .draft
                .with_vim(|vim| vim.is_enabled().then(|| vim.mode())),
            // The menu of `/presets` takes the hints away (`set_footer_hint_override`).
            hint_override: state.banner.quick_menu.get().then(Vec::new).or_else(|| {
                state.startup_waiting(&frame.session).then(|| {
                    vec![
                        (chat_strings.startup_waiting.to_owned(), String::new()),
                        (
                            chat_strings.startup_cancel_key.to_owned(),
                            chat_strings.startup_cancel.to_owned(),
                        ),
                    ]
                })
            }),
            flash: None,
            on_queue: Some(cx.send(ChatMsg::QueueDraft)),
            on_warnings: Some(cx.send(ChatMsg::Action(Action::Warnings))),
            on_close: Some(cx.send(ChatMsg::Shortcuts)),
        };
        hints = Some(props.clone());
        // `show_footer_flash`: the line the app or the thread raised (`facts::Ev::Flash`)
        // takes the footer's left side until its time is up.
        let flash = select::<ScreenStates, Option<Flash>, _>(cx, |states| {
            states.chat.facts.flash().map(Flash::of)
        });
        let footer = cloud_wait::footer(
            Footer { flash, ..props },
            cloud_wait::Hint::of(&frame.session, chat_strings),
        );
        if line == Line::Passive {
            let passive = transcript::follow::footer(
                cx,
                w.ui.follow.clone(),
                w.ui.selection.clone(),
                state.draft_empty && !w.ui.modes.primed(),
                footer,
            );
            // While prompts are browsed the mode's keys are the footer
            // (`prompt_navigation_footer`); Find, a selection and copy mode wrap it.
            transcript::browsing::footer(cx, w.ui.modes.clone(), passive)
        } else {
            footer
        }
    };

    Slot {
        composer,
        footer,
        hints,
        placeholder,
        editing,
    }
}

/// Keeps the retired `session/questions.rs` (held by another slice and not yet deletable)
/// warning-free under `-D warnings` without running any of its replaced code at runtime.
#[allow(dead_code)]
fn _keep_locked_questions_module_quiet(
    state: &ChatState,
    cx: &mut Cx<'_, ChatState>,
    thread: &codex_tui_core::threads::ThreadModel,
    end: &codex_tui_core::threads::LiveTurnEnd,
    ui: &std::rc::Rc<crate::widgets::thread_ui::ThreadUi>,
) {
    let _ = state.asking.ended.take(thread, &end.turn);
    let _ = state.recover_questions(thread.id(), end, ui, cx);
    let _ = state.editor(cx, thread, ui);
}
