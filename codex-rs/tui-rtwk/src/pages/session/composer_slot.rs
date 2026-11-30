//! What stands where the composer is (tree §1 `ComposerSlot`, cards §5): the fork in flight, the
//! provider's lock, the external writer's notice, the editor of the waiting questions, or the
//! composer itself; each brings its own footer. A notice that replaces the composer takes its own
//! keys in its own `Focus` (the composer's field is not mounted then).

use std::rc::Rc;

use rtwk::focus::Focus;
use rtwk::gestures::PointerEvent;
use rtwk::layout::SizedBox;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::app::CloudSwitch;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{BackendId, ThreadId};
use codex_tui_core::keymap::fixed;
use codex_tui_core::question_reply::{Intent as QuestionIntent, recovered};
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::screens::{ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::composer::{ComposerState, composer_state};
use codex_tui_core::threads::{LiveTurnEnd, Queued, ThreadModel, UserMessage};

use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::pages::session::composer::{
    Composer, Placeholder, burst, strings as composer_strings,
};
use crate::pages::session::external_writer;
use crate::pages::session::footer::FooterSlot;
use crate::pages::session::live::provider_error::{self, Lock, LockKey};
use crate::pages::session::slice::Drawn;
use crate::pages::session::strings as chat_strings;
use crate::sheets::approvals::questions::{AQuestion, AsyncQuestions, Host, Outcome, Seed};
use crate::widgets::status_line::{Notice, with_warning_notice};
use crate::widgets::thread_scope::thread_scope;
use crate::widgets::directives::{Edge, Listener};
use crate::widgets::thread_ui::{Overlay, ThreadUi};

use super::Presentation;

/// A key of the external writer's notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadOnlyKey {
    Retry,
    Fork,
    Quit,
    Center,
}

/// The slot's two halves and what the bottom pane reads of them.
pub(super) struct Slot {
    pub composer: AnyWidget,
    pub footer: AnyWidget,
    pub placeholder: &'static str,
    /// The questions editor stands in the composer's place.
    pub editing: bool,
}

/// How many questions wait in `thread`.
pub(super) fn asking<S: 'static>(cx: &mut Cx<'_, S>, thread: &ThreadId) -> usize {
    let thread = thread.clone();
    select::<FeatureStates, usize, _>(cx, move |f| f.async_questions.of(&thread).len())
}

/// The seconds left of the questions' countdown.
pub(super) fn countdown<S: 'static>(cx: &mut Cx<'_, S>, thread: &ThreadId) -> Option<u64> {
    let thread = thread.clone();
    select::<FeatureStates, Option<u64>, _>(cx, move |f| f.async_questions.countdown(&thread))
}

/// Whether the questions editor shows now (it closes when nothing waits).
pub(super) fn editing(ui: &ThreadUi, asked: usize) -> bool {
    if asked == 0 {
        return false;
    }
    ui.questions.is_open()
}

/// The provider's lock of `thread`, if its last failure is one.
pub(super) fn lock_of(thread: &ThreadModel) -> Option<Lock> {
    thread
        .provider_error()
        .and_then(|error| Lock::of(&serde_json::to_value(error).ok()?))
}

/// The slot of `props` on `thread`.
impl Slot {
    /// The slot of `ui` on `thread`: the composer's place is a [`ComposerSlot`]; the footer, the
    /// placeholder and whether the questions' editor stands there are read here.
    pub(super) fn of<S: 'static>(cx: &mut Cx<'_, S>, ui: &Rc<ThreadUi>, presentation: Presentation, thread: &ThreadModel, drawn: &Drawn) -> Slot {
        let (_, footer, placeholder, editing) = place(cx, ui, presentation, thread, drawn, None);
        Slot { composer: ComposerSlot { ui: ui.clone(), presentation }.into(), footer, placeholder, editing }
    }
}

/// What stands in the composer's place and its footer; with `h` none, the place is not built.
fn place<S: 'static>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
    thread: &ThreadModel,
    drawn: &Drawn,
    h: Option<&Handlers>,
) -> (AnyWidget, AnyWidget, &'static str, bool) {
    let overlay = ui.overlay.value();
    let (shortcuts, presets) = (overlay == Overlay::Shortcuts, overlay == Overlay::Presets);
    let tokens = Tokens::of(cx);
    let strings = chat_strings::of(cx);
    let searching = ui.draft.search_state().is_some();
    let mut placeholder = crate::l10n::strings::of(cx).chat.placeholder;
    let asked = asking(cx, thread.id());
    let provider = lock_of(thread);
    let editing = presentation.focused()
        && provider.is_none()
        && !thread.read_only()
        && editing(ui, asked);
    let replaced = |footer: AnyWidget| -> AnyWidget { FooterSlot::replaced(ui.clone(), footer).into() };
    // sp-page (b): the fork's wait (`bottom_pane_renderable` while `fork_in_progress`) is not carried
    let (composer, footer): (AnyWidget, AnyWidget) = if let Some(lock) = provider {
        let can_continue = thread.screen_slots().chat.path.is_some();
        let location = (drawn.owner == BackendId::default())
            .then(|| {
                select::<ScreenStates, Option<String>, _>(cx, |states| {
                    states
                        .status
                        .remote
                        .as_ref()
                        .filter(|remote| !remote.local_daemon)
                        .map(|remote| remote.address.clone())
                })
            })
            .flatten();
        let notice = ProviderLock {
            lock,
            can_continue,
            location,
            names: drawn.status.provider_names.clone(),
            footer: false,
            on_key: h.map(|h| h.lock.clone()),
        };
        let footer = ProviderLock {
            footer: true,
            ..notice.clone()
        };
        (notice.into(), replaced(footer.into()))
    } else if thread.read_only() {
        let base = ReadOnlyNotice {
            footer: true,
            on_key: h.map(|h| h.read_only.clone()),
        };
        let base: AnyWidget = if searching {
            base.into()
        } else {
            let data = rtwk::style::Theme::of(cx);
            with_warning_notice(
                base.into(),
                drawn.warnings,
                Notice {
                    badge: strings.warning_badge,
                    singular: strings.warning_singular,
                    plural: strings.warning_plural,
                    key: strings.warning_key,
                    view: strings.warning_view,
                    accent: data.warning.clone(),
                    secondary: tokens.dim(),
                    key_style: tokens.bold(),
                },
            )
        };
        let notice = ReadOnlyNotice {
            footer: false,
            on_key: h.map(|h| h.read_only.clone()),
        };
        (notice.into(), replaced(base))
    } else if editing {
        (
            match h { Some(h) => questions_editor(cx, thread, ui, &h.question), None => SizedBox::shrink().into() },
            replaced(SizedBox::shrink().into()),
        )
    } else {
        let running = thread.task_running();
        let edit_queued = !presets
            && !shortcuts
            && (asked > 0 || !thread.queue().is_empty() || !thread.rejected_steers().is_empty());
        let _ = edit_queued;
        let mut composer = Composer::new(ui.clone(), ui.composer_node.clone())
            .passive(!presentation.focused())
            .workspace(presentation != Presentation::Solo)
            .queueing(running);
        if let Some(h) = h {
            composer = composer
                .on_changed(h.changed.clone())
                .on_submitted(h.submitted.clone())
                .on_picked(h.picked.clone())
                .on_queue(h.queue.clone());
        }
        let closing = select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.shutting_down);
        let setting_up =
            select::<FeatureStates, bool, _>(cx, |features| features.windows_sandbox.setting_up());
        let held = composer_state(thread, closing);
        match held {
            ComposerState::ParentOwned => composer = composer.worded(Placeholder::ParentOwned),
            ComposerState::ShuttingDown => composer = composer.disabled(Placeholder::ShuttingDown),
            ComposerState::Unavailable => {
                composer = composer.restricted(Restricted::UnavailableThread)
            }
            ComposerState::Open if setting_up => {
                composer = composer.disabled(Placeholder::SetupRunning);
            }
            ComposerState::Open if drawn.flags.side_conversation_active => {
                composer = composer.worded(Placeholder::Side);
                placeholder = Placeholder::Side.text(composer_strings::of(cx));
            }
            ComposerState::ReadOnly | ComposerState::Disabled | ComposerState::Open => {}
        }
        let session = read::<SessionSlice, _>(cx);
        if held == ComposerState::Open && session.cloud_switch == Some(CloudSwitch::Connecting) {
            composer = composer.restricted(Restricted::DraftHandoff);
        }
        if held != ComposerState::ShuttingDown && searching {
            composer = composer.with_history_field(true);
        }
        let footer: AnyWidget = if held == ComposerState::ShuttingDown {
            replaced(SizedBox::shrink().into())
        } else {
            let startup_waiting = ui.draft.is_confirmed() && session.status == Session::Starting;
            let hint_override = presets.then(Vec::new).or_else(|| {
                startup_waiting.then(|| {
                    vec![
                        (strings.startup_waiting.to_owned(), String::new()),
                        (
                            strings.startup_cancel_key.to_owned(),
                            strings.startup_cancel.to_owned(),
                        ),
                    ]
                })
            });
            FooterSlot::new(ui.clone())
                .shortcuts(shortcuts)
                .hint_override(hint_override)
                .into()
        };
        let composer = AnyWidget::from(composer);
        let composer = if presentation == Presentation::Solo {
            composer
        } else {
            thread_scope(thread.id(), composer)
        };
        (composer, footer)
    };
    (composer, footer, placeholder, editing)
}

// ------------------------------------------------------------------ questions --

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
fn questions_editor<S: 'static>(
    cx: &mut Cx<'_, S>,
    thread: &ThreadModel,
    ui: &Rc<ThreadUi>,
    on_outcome: &Handler<Outcome>,
) -> AnyWidget {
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
pub(super) fn edit_queued<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) -> bool {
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
pub(super) fn pop_queued<S: 'static>(cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    if !thread.queue().is_empty() || !thread.rejected_steers().is_empty() {
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::EditQueued);
        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
    }
}

/// What the editor's outcome does.
pub(super) fn question_outcome<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs, outcome: Outcome) {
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
pub(super) fn turn_ended<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, thread: ThreadId, end: LiveTurnEnd) {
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
    let ended = waiting.iter().filter(|q| q.turn == end.turn).collect::<Vec<_>>();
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

// ------------------------------------------------------------- read-only notice --

/// The external writer's notice in the composer's place, or its footer: it takes its keys itself.
#[derive(Clone, PartialEq)]
pub(super) struct ReadOnlyNotice {
    pub footer: bool,
    pub on_key: Option<Handler<ReadOnlyKey>>,
}

pub(super) struct ReadOnlyNoticeState;

impl StatefulWidget for ReadOnlyNotice {
    type State = ReadOnlyNoticeState;
    fn create_state(&self) -> ReadOnlyNoticeState {
        ReadOnlyNoticeState
    }
}

impl_widget!(stateful eq ReadOnlyNotice);

impl State for ReadOnlyNoticeState {
    type Widget = ReadOnlyNotice;
    type Msg = ReadOnlyKey;

    fn update(&mut self, key: ReadOnlyKey, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(on_key) = &w.on_key {
            cx.emit(on_key, key);
        }
        Rebuild::No
    }

    fn build(&self, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        if w.footer {
            return external_writer::footer(cx, strings, &tokens);
        }
        let notice = external_writer::notice(
            cx,
            strings,
            &tokens,
            cx.map(|_: PointerEvent| ReadOnlyKey::Retry),
        );
        let keymap = crate::keymap::keymap(cx);
        let mut focus = Focus::new(notice).can_request_focus(true).autofocus();
        for (id, key) in [
            (fixed::RETRY_WRITER, ReadOnlyKey::Retry),
            (fixed::FORK_WRITER, ReadOnlyKey::Fork),
            (fixed::QUIT_READ_ONLY, ReadOnlyKey::Quit),
            (fixed::ESCAPE, ReadOnlyKey::Center),
        ] {
            for press in crate::keymap::presses(&keymap, id) {
                focus = focus.bind(press, cx.send(key));
            }
        }
        focus.into()
    }
}

// ------------------------------------------------------------------ provider lock --

/// The provider's lock in the composer's place (or its footer): `c` continues in a new chat, `n`
/// starts one, Esc and the rest open the resume picker.
#[derive(Clone, PartialEq)]
pub(super) struct ProviderLock {
    pub lock: Lock,
    pub can_continue: bool,
    pub location: Option<String>,
    pub names: Vec<codex_tui_core::screens::chat::ModelProviderName>,
    pub footer: bool,
    pub on_key: Option<Handler<LockKey>>,
}

pub(super) struct ProviderLockState;

impl StatefulWidget for ProviderLock {
    type State = ProviderLockState;
    fn create_state(&self) -> ProviderLockState {
        ProviderLockState
    }
}

impl_widget!(stateful eq ProviderLock);

impl State for ProviderLockState {
    type Widget = ProviderLock;
    type Msg = LockKey;

    fn update(&mut self, key: LockKey, w: &ProviderLock, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(on_key) = &w.on_key {
            cx.emit(on_key, key);
        }
        Rebuild::No
    }

    fn build(&self, w: &ProviderLock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        if w.footer {
            return provider_error::footer(strings, &tokens, w.can_continue, |key| {
                cx.map(move |_: PointerEvent| key)
            });
        }
        let notice = provider_error::notice(
            cx,
            strings,
            &tokens,
            &w.lock,
            w.can_continue,
            w.location.as_deref(),
            &w.names,
        );
        let keymap = crate::keymap::keymap(cx);
        let mut focus = Focus::new(notice).can_request_focus(true).autofocus();
        for (press, key) in provider_error::keys(&keymap, w.can_continue) {
            focus = focus.bind(press, cx.send(key));
        }
        for press in crate::keymap::presses(&keymap, fixed::ESCAPE) {
            focus = focus.bind(press, cx.send(LockKey::Others));
        }
        focus.into()
    }
}

// ------------------------------------------------------------------ the slot itself --

/// The composer's place: the composer (or the notice or editor standing there) and the model's
/// one-shots that concern the draft and the queue (its one `directives::Listener`).
#[derive(Clone)]
pub(super) struct ComposerSlot {
    pub ui: Rc<ThreadUi>,
    pub presentation: Presentation,
}

impl PartialEq for ComposerSlot {
    fn eq(&self, other: &ComposerSlot) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.presentation == other.presentation
    }
}

impl_widget!(stateful eq ComposerSlot);

/// Where the place's children send to, made once.
#[derive(Clone, PartialEq)]
pub(super) struct Handlers {
    changed: Handler<Rc<str>>,
    submitted: Handler<Rc<str>>,
    picked: Handler<Rc<str>>,
    queue: Handler<()>,
    question: Handler<Outcome>,
    read_only: Handler<ReadOnlyKey>,
    lock: Handler<LockKey>,
    edge: Handler<Edge>,
}

pub(super) struct ComposerSlotState {
    handlers: Option<Handlers>,
    /// A queued command opened a sheet: the queue goes on when the page is in front again.
    resume: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum SlotEvent {
    Changed(Rc<str>),
    Submitted(Rc<str>),
    Picked(Rc<str>),
    Queue,
    Question(Outcome),
    ReadOnly(ReadOnlyKey),
    Lock(LockKey),
    Edge(Edge),
}

impl StatefulWidget for ComposerSlot {
    type State = ComposerSlotState;
    fn create_state(&self) -> ComposerSlotState {
        ComposerSlotState { handlers: None, resume: false }
    }
}

impl State for ComposerSlotState {
    type Widget = ComposerSlot;
    type Msg = SlotEvent;

    fn init_state(&mut self, _: &ComposerSlot, cx: &mut Cx<'_, Self>) {
        self.handlers = Some(Handlers {
            changed: cx.map(SlotEvent::Changed),
            submitted: cx.map(SlotEvent::Submitted),
            picked: cx.map(SlotEvent::Picked),
            queue: cx.map(|()| SlotEvent::Queue),
            question: cx.map(SlotEvent::Question),
            read_only: cx.map(SlotEvent::ReadOnly),
            lock: cx.map(SlotEvent::Lock),
            edge: cx.map(SlotEvent::Edge),
        });
    }

    fn update(&mut self, event: SlotEvent, w: &ComposerSlot, cx: &mut Cx<'_, Self>) -> Rebuild {
        let ui = &w.ui;
        let hs = read::<Hs, _>(cx);
        match event {
            SlotEvent::Edge(edge) => return self.edge(edge, ui, cx, &hs),
            SlotEvent::Changed(text) => {
                ui.draft.sync_confirmed(&ui.composer);
                // a paste or an edit while prompts are browsed ends browsing
                ui.modes.cancel_browsing(&ui.follow);
                if !text.is_empty() && ui.overlay.value() == Overlay::Shortcuts {
                    ui.overlay.set_value(Overlay::None);
                }
            }
            SlotEvent::Submitted(text) => send::submit(&text, ui, cx, &hs),
            SlotEvent::Picked(text) => send::picked(&text, ui, cx, &hs),
            SlotEvent::Queue => send::queue_draft(ui, cx, &hs),
            SlotEvent::Question(outcome) => {
                question_outcome(ui, cx, &hs, outcome);
                return Rebuild::Yes;
            }
            SlotEvent::ReadOnly(key) => send::read_only(key, ui, cx, &hs),
            SlotEvent::Lock(key) => send::lock(key, ui, cx, &hs),
        }
        Rebuild::No
    }

    fn build(&self, w: &ComposerSlot, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let Some(h) = &self.handlers else {
            return SizedBox::shrink().into();
        };
        let thread = rtwk::provider::watch::<ThreadModel, _>(cx);
        let drawn = crate::pages::session::slice::drawn(cx, thread.id());
        let (place, _, _, _) = place(cx, &w.ui, w.presentation, &thread, &drawn, Some(h));
        rtwk::layout::Stack::new()
            .child(place)
            .child(Listener { on_edge: h.edge.clone() })
            .into()
    }
}

impl ComposerSlotState {
    fn edge(&mut self, edge: Edge, ui: &Rc<ThreadUi>, cx: &mut Cx<'_, Self>, hs: &Hs) -> Rebuild {
        use crate::pages::session::composer::edges as draft;
        match edge {
            Edge::Submitted => draft::submitted(ui),
            Edge::Restore { thread, restore, rejected_start } => {
                if read::<ThreadModel, _>(cx).id() != &thread
                    || rejected_start.is_some_and(|seq| !ui.draft.accept_rejected_restore(seq))
                {
                    return Rebuild::No;
                }
                draft::restore(ui, cx, &restore, rejected_start.is_some());
            }
            Edge::TurnEnded(thread, end) => turn_ended(ui, cx, thread, end),
            Edge::Replayed => draft::replayed(ui, cx),
            Edge::Recorded(message) => draft::recorded(ui, &message),
            Edge::Draft(message) => draft::draft(ui, cx, &message),
            // a command the queue waited for runs through the dispatch a typed line does
            Edge::Due(due) => {
                if read::<ThreadModel, _>(cx).due_command() != Some(&due) {
                    return Rebuild::No;
                }
                if let Some(ran) = crate::pages::session::composer::queue::run_due(&due, ui, cx, hs) {
                    self.resume |= matches!(&ran, codex_tui_core::threads::Ran::Dispatched(d) if d.modal);
                    let thread = due.operation().thread().clone();
                    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::QueueEvent(due.report(ran)));
                    cx.emit(&hs.thread_screen, (thread, intent));
                }
            }
            Edge::Front => {
                if std::mem::take(&mut self.resume) {
                    let thread = read::<ThreadModel, _>(cx).id().clone();
                    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::QueueResume);
                    cx.emit(&hs.thread_screen, (thread, intent));
                }
                send::startup_ready(ui, cx, hs);
            }
            Edge::Ready => send::startup_ready(ui, cx, hs),
            Edge::Plan => {
                // the held selection's copy before the plan prompt is the page's SelectionIntent
                crate::pages::session::live::plan_mode::ask(cx, || false);
            }
            Edge::Removed => crate::pages::session::open::open(cx, codex_tui_core::commands::Target::Agents),
            Edge::ForkFailed => {}
        }
        Rebuild::Yes
    }
}

pub(super) mod send;
