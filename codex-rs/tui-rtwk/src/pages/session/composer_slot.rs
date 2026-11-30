//! What stands where the composer is (tree §1 `ComposerSlot`, cards §5): the fork in flight, the
//! provider's lock, the external writer's notice, the editor of the waiting questions, or the
//! composer itself; each brings its own footer. Which of them stands is [`Stand`], read by
//! whoever needs it from the facts that decide it. A notice that replaces the composer takes its
//! own keys in its own `Focus` (the composer's field is not mounted then). The draft's own edges
//! (restore, recorded, ready ...) are the composer's; the page's are the page's.

use std::rc::Rc;

use rtwk::focus::Focus;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::PointerEvent;
use rtwk::layout::{EdgeInsets, Padding, SizedBox};
use rtwk::provider::{read, select, watch};
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::CloudSwitch;
use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{BackendId, ThreadId};
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::chat::ModelProviderName;
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::screens::{ScreenStates, chat};
use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::composer::{ComposerState, composer_state};

use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::pages::session::bottom_pane::watching;
use crate::pages::session::composer::box_widget::ComposerBox;
use crate::pages::session::composer::{Composer, Placeholder, strings as composer_strings};
use crate::pages::session::external_writer;
use crate::pages::session::footer::FooterSlot;
use crate::pages::session::live::provider_error::{self, Lock, LockKey};
use crate::pages::session::slice;
use crate::pages::session::strings as chat_strings;
use crate::sheets::approvals::questions::Outcome;
use crate::widgets::status_line::{Notice, with_warning_notice};
use crate::widgets::thread_scope::thread_scope;
use crate::widgets::thread_ui::{Overlay, OverlayController, ThreadUi};

use super::Presentation;

/// A key of the external writer's notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadOnlyKey {
    Retry,
    Fork,
    Quit,
    Center,
}

/// What stands in the composer's place, decided by the facts that decide it (no payload: each
/// part reads what it shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stand {
    /// The fork was asked and not answered.
    Fork,
    /// The provider's lock.
    Lock,
    /// The external writer owns the thread.
    ReadOnly,
    /// The editor of the waiting questions.
    Questions,
    /// The composer.
    Composer,
}

impl Stand {
    /// What stands now; `focused`: the page is the chat in front (a pane beside it never edits
    /// questions).
    pub(super) fn of<S: 'static>(cx: &mut Cx<'_, S>, ui: &ThreadUi, focused: bool) -> Stand {
        let id = read::<ThreadModel, _>(cx).id().clone();
        let forking = {
            let id = id.clone();
            select::<SessionSlice, bool, _>(cx, move |session| session.fork_pending(&id))
        };
        let (locked, read_only) =
            select::<ThreadModel, (bool, bool), _>(cx, |t| (lock_of(t).is_some(), t.read_only()));
        let asked = asking(cx, &id);
        match () {
            () if forking => Stand::Fork,
            () if locked => Stand::Lock,
            () if read_only => Stand::ReadOnly,
            () if focused && editing(ui, asked) => Stand::Questions,
            () => Stand::Composer,
        }
    }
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
    asked > 0 && ui.questions.is_open()
}

/// The provider's lock of `thread`, if its last failure is one.
pub(super) fn lock_of(thread: &ThreadModel) -> Option<Lock> {
    thread
        .provider_error()
        .and_then(|error| Lock::of(&serde_json::to_value(error).ok()?))
}

// ------------------------------------------------------------------- the slot --

/// The composer's place: what [`Stand`] names, keyed by what changes it (the overlay, the
/// questions' editor, the draft's flags).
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

/// What the composer and the editor send, made once per thread.
#[derive(Clone)]
pub(super) struct Sends {
    changed: Handler<Rc<str>>,
    submitted: Handler<Rc<str>>,
    picked: Handler<Rc<str>>,
    queue: Handler<()>,
    outcome: Handler<Outcome>,
}

pub(super) struct ComposerSlotState {
    sends: Option<Sends>,
}

impl ComposerSlotState {
    fn wire(&mut self, ui: &Rc<ThreadUi>, cx: &mut Cx<'_, Self>) {
        let (u1, u2, u3, u4, u5) = (ui.clone(), ui.clone(), ui.clone(), ui.clone(), ui.clone());
        self.sends = Some(Sends {
            changed: cx.callback_with(move |_, text: Rc<str>, cx| {
                send::changed(cx, &text, &u1);
                Rebuild::No
            }),
            submitted: cx.callback_with(move |_, text: Rc<str>, cx| {
                let hs = read::<Hs, _>(cx);
                send::submit(&text, &u2, cx, &hs);
                Rebuild::No
            }),
            picked: cx.callback_with(move |_, text: Rc<str>, cx| {
                let hs = read::<Hs, _>(cx);
                send::picked(&text, &u3, cx, &hs);
                Rebuild::No
            }),
            queue: cx.callback_with(move |_, (): (), cx| {
                let hs = read::<Hs, _>(cx);
                send::queue_draft(&u4, cx, &hs);
                Rebuild::No
            }),
            outcome: cx.callback_with(move |_, outcome: Outcome, cx| {
                let hs = read::<Hs, _>(cx);
                question_outcome(&u5, cx, &hs, outcome);
                Rebuild::No
            }),
        });
    }
}

impl StatefulWidget for ComposerSlot {
    type State = ComposerSlotState;
    fn create_state(&self) -> ComposerSlotState {
        ComposerSlotState { sends: None }
    }
}

impl State for ComposerSlotState {
    type Widget = ComposerSlot;
    type Msg = ();

    fn init_state(&mut self, w: &ComposerSlot, cx: &mut Cx<'_, Self>) {
        self.wire(&w.ui, cx);
    }

    fn did_update_widget(&mut self, old: &ComposerSlot, w: &ComposerSlot, cx: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            self.wire(&w.ui, cx);
        }
    }

    fn update(&mut self, (): (), _: &ComposerSlot, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ComposerSlot, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let Some(sends) = self.sends.clone() else {
            return SizedBox::shrink().into();
        };
        let (ui, presentation) = (w.ui.clone(), w.presentation);
        let listen = watching(cx, &ui);
        ListenableBuilder::new(listen, move |cx, _| standing(cx, &ui, presentation, &sends)).into()
    }
}

/// What [`Stand`] names, built.
fn standing(
    cx: &mut Cx<'_>,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
    sends: &Sends,
) -> AnyWidget {
    match Stand::of(cx, ui, presentation.focused()) {
        Stand::Fork => {
            let dim = Tokens::of(cx).dim();
            Padding::new(
                EdgeInsets::only(2, 1, 2, 1),
                rtwk::widgets::Text::new(chat_strings::of(cx).forking).style(dim),
            )
            .into()
        }
        Stand::Lock => lock_notice(cx, ui, false),
        Stand::ReadOnly => ReadOnlyNotice {
            ui: ui.clone(),
            footer: false,
        }
        .into(),
        Stand::Questions => questions_editor(cx, ui, &sends.outcome),
        Stand::Composer => composer(cx, ui, presentation, sends),
    }
}

/// The composer (or its passive twin in a pane beside the chat), in the sparkle's box.
fn composer(
    cx: &mut Cx<'_>,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
    sends: &Sends,
) -> AnyWidget {
    let thread = watch::<ThreadModel, _>(cx);
    let shortcuts = OverlayController::of(cx).value() == Overlay::Shortcuts;
    let focused = presentation.focused();
    let searching = ui.draft.search_state();
    let drawn = slice::drawn(cx, thread.id());
    // a pane beside the chat asks the features for its side flag; the chat has it in the screens
    let side = if focused {
        drawn.flags.side_conversation_active
    } else {
        let id = thread.id().clone();
        select::<FeatureStates, _, _>(cx, move |features| features.side.is_side(&id))
    };
    let mut placeholder = crate::l10n::strings::of(cx).chat.placeholder;
    let mut composer = Composer::new(ui.clone(), ui.composer_node.clone())
        .passive(!focused)
        .workspace(presentation != Presentation::Solo)
        .queueing(thread.task_running())
        .on_changed(sends.changed.clone())
        .on_submitted(sends.submitted.clone())
        .on_picked(sends.picked.clone())
        .on_queue(sends.queue.clone());
    let closing = select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.shutting_down);
    let setting_up =
        select::<FeatureStates, bool, _>(cx, |features| features.windows_sandbox.setting_up());
    let held = composer_state(&thread, closing);
    match held {
        ComposerState::ParentOwned => composer = composer.worded(Placeholder::ParentOwned),
        ComposerState::ShuttingDown => composer = composer.disabled(Placeholder::ShuttingDown),
        ComposerState::Unavailable => composer = composer.restricted(Restricted::UnavailableThread),
        ComposerState::Open if setting_up => {
            composer = composer.disabled(Placeholder::SetupRunning)
        }
        ComposerState::Open if side => {
            composer = composer.worded(Placeholder::Side);
            placeholder = Placeholder::Side.text(composer_strings::of(cx));
        }
        ComposerState::ReadOnly | ComposerState::Disabled | ComposerState::Open => {}
    }
    let session = read::<SessionSlice, _>(cx);
    if held == ComposerState::Open && session.cloud_switch == Some(CloudSwitch::Connecting) {
        composer = composer.restricted(Restricted::DraftHandoff);
    }
    if held != ComposerState::ShuttingDown && searching.is_some() {
        composer = composer.with_history_field(true);
    }
    let composer = AnyWidget::from(composer);
    let composer = if presentation == Presentation::Solo {
        composer
    } else {
        thread_scope(thread.id(), composer)
    };
    if !focused {
        return composer;
    }
    // the sparkle needs to tell a command being typed from a message: the gates of the slash
    // commands and the tiers the model adds
    let tiers = chat::facts::tier_commands(
        &drawn.status,
        thread.screen_slots().chat.model.as_deref(),
        &drawn.catalog,
        &drawn.tiers,
    );
    let mut flags = drawn.flags;
    flags.service_tier_commands_enabled = !tiers.is_empty();
    flags.daybreak_command_description =
        crate::pages::session::popup::daybreak_row(cx, &thread).map(crate::features::daybreak_row);
    ComposerBox {
        ui: ui.clone(),
        focus: ui.composer_node.clone(),
        flags,
        tiers,
        shell: ui.draft.shell(),
        eligible: thread.screen_slots().chat.sparkle_eligible(&drawn.status),
        // the footer's overlay and search row, and a turn that runs, take the stage
        hidden: shortcuts || thread.task_running() || searching.is_some(),
        placeholder,
        passive: false,
        composer,
    }
    .slot()
}

// ------------------------------------------------------------------- the footer --

/// The footer under the slot: the one the stand brings.
#[derive(Clone)]
pub(super) struct StandFooter {
    pub ui: Rc<ThreadUi>,
    pub presentation: Presentation,
}

impl PartialEq for StandFooter {
    fn eq(&self, other: &StandFooter) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.presentation == other.presentation
    }
}

impl_widget!(stateful eq StandFooter);

/// The footer hears of a history search's preview as the composer hears of an edit.
pub(super) struct StandFooterState {
    changed: Option<Handler<Rc<str>>>,
}

impl StatefulWidget for StandFooter {
    type State = StandFooterState;
    fn create_state(&self) -> StandFooterState {
        StandFooterState { changed: None }
    }
}

impl State for StandFooterState {
    type Widget = StandFooter;
    type Msg = ();

    fn init_state(&mut self, w: &StandFooter, cx: &mut Cx<'_, Self>) {
        let ui = w.ui.clone();
        self.changed = Some(cx.callback_with(move |_, text: Rc<str>, cx| {
            send::changed(cx, &text, &ui);
            Rebuild::No
        }));
    }

    fn update(&mut self, (): (), _: &StandFooter, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &StandFooter, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (ui, presentation) = (w.ui.clone(), w.presentation);
        let changed = self.changed.clone();
        let listen = watching(cx, &ui);
        ListenableBuilder::new(listen, move |cx, _| {
            footer(cx, &ui, presentation, changed.clone())
        })
        .into()
    }
}

fn footer(
    cx: &mut Cx<'_>,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
    changed: Option<Handler<Rc<str>>>,
) -> AnyWidget {
    let replaced =
        |footer: AnyWidget| -> AnyWidget { FooterSlot::replaced(ui.clone(), footer).into() };
    match Stand::of(cx, ui, presentation.focused()) {
        Stand::Fork | Stand::Questions => replaced(SizedBox::shrink().into()),
        Stand::Lock => replaced(lock_notice(cx, ui, true)),
        Stand::ReadOnly => {
            let base: AnyWidget = ReadOnlyNotice {
                ui: ui.clone(),
                footer: true,
            }
            .into();
            if ui.draft.search_state().is_some() {
                return replaced(base);
            }
            let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
            let warnings =
                select::<ScreenStates, usize, _>(cx, |states| states.dialogs.retained.len());
            let accent = rtwk::style::Theme::of(cx).warning.clone();
            replaced(with_warning_notice(
                base,
                warnings,
                Notice {
                    badge: strings.warning_badge,
                    singular: strings.warning_singular,
                    plural: strings.warning_plural,
                    key: strings.warning_key,
                    view: strings.warning_view,
                    accent,
                    secondary: tokens.dim(),
                    key_style: tokens.bold(),
                },
            ))
        }
        Stand::Composer => {
            let thread = read::<ThreadModel, _>(cx);
            let closing =
                select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.shutting_down);
            if composer_state(&thread, closing) == ComposerState::ShuttingDown {
                return replaced(SizedBox::shrink().into());
            }
            let overlay = OverlayController::of(cx).value();
            let strings = chat_strings::of(cx);
            let starting = select::<SessionSlice, bool, _>(cx, |s| s.status == Session::Starting);
            // Enter on the startup draft confirmed it: it goes when the session is ready
            let startup_waiting = ui.draft.is_confirmed() && starting;
            let hint_override = (overlay == Overlay::Presets).then(Vec::new).or_else(|| {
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
            let slot = FooterSlot::new(ui.clone())
                .shortcuts(overlay == Overlay::Shortcuts)
                .hint_override(hint_override);
            match changed {
                Some(changed) => slot.search_hooks(ui.composer_node.clone(), changed),
                None => slot,
            }
            .into()
        }
    }
}

// ------------------------------------------------------------- read-only notice --

/// The external writer's notice in the composer's place, or its footer: it takes its keys itself.
#[derive(Clone)]
pub(super) struct ReadOnlyNotice {
    pub ui: Rc<ThreadUi>,
    pub footer: bool,
}

impl PartialEq for ReadOnlyNotice {
    fn eq(&self, other: &ReadOnlyNotice) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.footer == other.footer
    }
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
    type Msg = ();

    fn update(&mut self, (): (), _: &ReadOnlyNotice, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ReadOnlyNotice, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        if w.footer {
            return external_writer::footer(cx, strings, &tokens);
        }
        let key = |cx: &Cx<'_, Self>, key: ReadOnlyKey| {
            let ui = w.ui.clone();
            cx.callback_with(move |_, (): (), cx| {
                let hs = read::<Hs, _>(cx);
                send::read_only(key, &ui, cx, &hs);
                Rebuild::No
            })
        };
        let ui = w.ui.clone();
        let retry = cx.callback_with(move |_, _: PointerEvent, cx| {
            let hs = read::<Hs, _>(cx);
            send::read_only(ReadOnlyKey::Retry, &ui, cx, &hs);
            Rebuild::No
        });
        let notice = external_writer::notice(cx, strings, &tokens, retry);
        let keymap = crate::keymap::keymap(cx);
        let mut focus = Focus::new(notice).can_request_focus(true).autofocus();
        for (id, which) in [
            (fixed::RETRY_WRITER, ReadOnlyKey::Retry),
            (fixed::FORK_WRITER, ReadOnlyKey::Fork),
            (fixed::QUIT_READ_ONLY, ReadOnlyKey::Quit),
            (fixed::ESCAPE, ReadOnlyKey::Center),
        ] {
            for press in crate::keymap::presses(&keymap, id) {
                focus = focus.bind(press, key(cx, which));
            }
        }
        focus.into()
    }
}

// ------------------------------------------------------------------ provider lock --

/// The provider's lock of the thread in the composer's place (`footer` false) or as its footer.
fn lock_notice(cx: &mut Cx<'_>, ui: &Rc<ThreadUi>, footer: bool) -> AnyWidget {
    let thread = read::<ThreadModel, _>(cx);
    let Some(lock) = lock_of(&thread) else {
        return SizedBox::shrink().into();
    };
    let id = thread.id().clone();
    let (owner, names, address) = select::<
        ScreenStates,
        (BackendId, Vec<ModelProviderName>, Option<String>),
        _,
    >(cx, move |states| {
        let remote = states
            .status
            .remote
            .as_ref()
            .filter(|remote| !remote.local_daemon)
            .map(|remote| remote.address.clone());
        (
            states.agents.owner_of(id.as_str()),
            states.chat.status.provider_names.clone(),
            remote,
        )
    });
    ProviderLock {
        ui: ui.clone(),
        lock,
        can_continue: thread.screen_slots().chat.path.is_some(),
        location: address.filter(|_| owner == BackendId::default()),
        names,
        footer,
    }
    .into()
}

/// The provider's lock in the composer's place (or its footer): `c` continues in a new chat, `n`
/// starts one, Esc and the rest open the resume picker.
#[derive(Clone)]
pub(super) struct ProviderLock {
    pub ui: Rc<ThreadUi>,
    pub lock: Lock,
    pub can_continue: bool,
    pub location: Option<String>,
    pub names: Vec<ModelProviderName>,
    pub footer: bool,
}

impl PartialEq for ProviderLock {
    fn eq(&self, other: &ProviderLock) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.lock == other.lock
            && self.can_continue == other.can_continue
            && self.location == other.location
            && self.names == other.names
            && self.footer == other.footer
    }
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
    type Msg = ();

    fn update(&mut self, (): (), _: &ProviderLock, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ProviderLock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (strings, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        let ui = w.ui.clone();
        let sends = move |cx: &Cx<'_, Self>, key: LockKey| {
            let ui = ui.clone();
            cx.callback_with(move |_, (): (), cx| {
                let hs = read::<Hs, _>(cx);
                send::lock(key, &ui, cx, &hs);
                Rebuild::No
            })
        };
        if w.footer {
            return provider_error::footer(strings, &tokens, w.can_continue, |key| {
                let tap = sends(cx, key);
                cx.callback_with(move |_, _: PointerEvent, cx| {
                    cx.emit(&tap, ());
                    Rebuild::No
                })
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
            focus = focus.bind(press, sends(cx, key));
        }
        for press in crate::keymap::presses(&keymap, fixed::ESCAPE) {
            focus = focus.bind(press, sends(cx, LockKey::Others));
        }
        focus.into()
    }
}

mod questions;
pub(super) mod send;

pub(super) use questions::{edit_queued, turn_ended};
use questions::{question_outcome, questions_editor};
