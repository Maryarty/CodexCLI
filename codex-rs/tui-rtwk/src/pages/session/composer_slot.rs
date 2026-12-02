//! What stands where the composer is (tree §1 `ComposerSlot`, cards §5): the fork in flight, the
//! provider's lock, the external writer's notice, the editor of the waiting questions, or the
//! composer itself; each brings its own footer. Which of them stands is [`Stand`], read by
//! whoever needs it from the facts that decide it. A notice that replaces the composer takes its
//! own keys in its own `Focus` (the composer's field is not mounted then). The draft's own edges
//! (restore, recorded, ready ...) are the composer's; the page's are the page's.

use std::rc::Rc;

use rtwk::editing::TakeKey;
use rtwk::foundation::{ListenableBuilder, Listening};
use rtwk::layout::{EdgeInsets, Padding, SizedBox};
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::app::{CloudSwitch, ConnectionState, NewSession, Session, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{BackendId, ThreadId};
use codex_tui_core::keymap::actions::COMPOSER_HISTORY_SEARCH_PREVIOUS;
use codex_tui_core::keymap::fixed::OPEN_SHORTCUTS;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::screens::composer::restricted::Restricted;
use codex_tui_core::screens::{ScreenStates, chat};
use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::composer::{ComposerState, composer_state};

use crate::app::theme::Tokens;
use crate::app::view::Hs;
use crate::keymap::{holds_command_mod, holds_ctrl_or_alt, pressed, pressed_fixed};
use crate::pages::session::composer::box_::{
    ChatComposer, ComposerBox, Field, Keys, Layers, ModeWrap,
};
use crate::pages::session::composer::edit_keys::wants_search_key;
use crate::pages::session::composer::footer::{ComposerFooter, GlobalScope};
use crate::pages::session::composer::restricted::restrict;
use crate::pages::session::composer::strings as composer_strings;
use crate::pages::session::footer::{FooterSlot, Sparkle};
use crate::pages::session::live::provider_error::Lock;
use crate::pages::session::slice;
use crate::pages::session::strings as chat_strings;
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi};
use crate::sheets::approvals::questions::Outcome;
use crate::sheets::voice::strip::Strip as VoiceStrip;
use crate::widgets::composer_sparkle::Key as SparkleKey;
use crate::widgets::status_line::{Notice, with_warning_notice};
use crate::widgets::thread_scope::thread_scope;

use super::Presentation;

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

/// What the slot's state is told.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Msg {
    /// Enter in the composer.
    Submit,
    /// The draft's text changed (a key, a history search's preview).
    Text,
}

/// What the composer and the editor send, made once per thread.
#[derive(Clone)]
struct Wired {
    submit: Handler<()>,
    outcome: Handler<Outcome>,
    /// The sparkle hears of each key before the field does.
    owner: TakeKey,
}

#[derive(Default)]
pub(super) struct ComposerSlotState {
    wired: Option<Wired>,
    wired_ui: Option<Rc<ThreadUi>>,
    wired_keys: Option<Rc<codex_tui_core::keymap::Keymap>>,
    text: Option<Listening>,
    offline: bool,
    read_only: bool,
}

/// Whether the connection of the thread's backend is lost (`reconnect.offline`: reconnecting or
/// given up).
fn offline<S: 'static>(cx: &mut Cx<'_, S>, thread: &ThreadId) -> bool {
    let id = thread.as_str().to_owned();
    let backend =
        select::<ScreenStates, BackendId, _>(cx, move |states| states.agents.owner_of(&id));
    select::<SessionSlice, bool, _>(cx, move |session| {
        matches!(
            session.connections.get(&backend),
            Some(ConnectionState::Reconnecting | ConnectionState::Disconnected)
        )
    })
}

impl ComposerSlotState {
    fn wire(&mut self, ui: &Rc<ThreadUi>, cx: &mut Cx<'_, Self>) {
        let keys = crate::keymap::keymap(cx);
        if self.wired.is_some()
            && self.wired_ui.as_ref().is_some_and(|u| Rc::ptr_eq(u, ui))
            && self.wired_keys.as_ref().is_some_and(|k| Rc::ptr_eq(k, &keys))
        {
            return;
        }
        self.wired_ui = Some(ui.clone());
        self.wired_keys = Some(keys.clone());
        let on_outcome = ui.clone();
        self.wired = Some(Wired {
            submit: cx.send(Msg::Submit),
            outcome: cx.callback_with(move |_, outcome: Outcome, cx| {
                let hs = read::<Hs, _>(cx);
                question_outcome(&on_outcome, cx, &hs, outcome);
                Rebuild::No
            }),
            owner: sparkle_owner(ui.clone(), keys),
        });
        let text: Rc<dyn rtwk::foundation::Listenable> = ui.composer.text.listenable();
        match &mut self.text {
            Some(listening) => listening.set(&text),
            None => self.text = Some(Listening::new(cx, text, Msg::Text)),
        }
    }
}

impl StatefulWidget for ComposerSlot {
    type State = ComposerSlotState;
    fn create_state(&self) -> ComposerSlotState {
        ComposerSlotState::default()
    }
}

impl State for ComposerSlotState {
    type Widget = ComposerSlot;
    type Msg = Msg;

    /// The keymap the sparkle reads is a dependency: wired here, which runs after `init_state` and
    /// again when the keymap changes.
    fn did_change_dependencies(&mut self, w: &ComposerSlot, cx: &mut Cx<'_, Self>) {
        self.wire(&w.ui, cx);
        // the connection is lost: the draft is restricted at once, its pastes expanded (the
        // oracle's app sends the composer a Null key for it); entering a read-only view collapses
        // active questions while keeping their drafts
        let (id, read_only) =
            select::<ThreadModel, (ThreadId, bool), _>(cx, |t| (t.id().clone(), t.read_only()));
        if read_only && !self.read_only {
            w.ui.questions.set_open(false);
            w.ui.composer.history.cancel();
            w.ui.composer.vim.abort_search();
        }
        self.read_only = read_only;
        let lost = offline(cx, &id);
        if lost && !self.offline {
            restrict(&w.ui.composer);
        }
        self.offline = lost;
    }

    fn did_update_widget(&mut self, old: &ComposerSlot, w: &ComposerSlot, cx: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            self.wire(&w.ui, cx);
            let thread = read::<ThreadModel, _>(cx);
            self.read_only = thread.read_only();
            let backend = read::<ScreenStates, _>(cx).agents.owner_of(thread.id().as_str());
            self.offline = matches!(
                read::<SessionSlice, _>(cx).connections.get(&backend),
                Some(ConnectionState::Reconnecting | ConnectionState::Disconnected)
            );
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.text {
            listening.cancel();
        }
    }

    fn update(&mut self, msg: Msg, w: &ComposerSlot, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Submit => {
                let hs = read::<Hs, _>(cx);
                send::submit(&w.ui, cx, &hs);
            }
            Msg::Text => {
                if let Some(listening) = &self.text {
                    listening.handled();
                }
                send::changed(cx, &w.ui);
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &ComposerSlot, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let Some(wired) = self.wired.clone() else {
            return SizedBox::shrink().into();
        };
        let (ui, presentation) = (w.ui.clone(), w.presentation);
        let listen = ui.stand_listenable(cx);
        ListenableBuilder::new(listen, move |cx, _| standing(cx, &ui, presentation, &wired)).into()
    }
}

/// What the sparkle is told of a key before the field handles it (`before_sparkle_key`); it never
/// takes the key.
fn sparkle_owner(ui: Rc<ThreadUi>, keys: Rc<codex_tui_core::keymap::Keymap>) -> TakeKey {
    Rc::new(move |text, key, _| {
        let c = &ui.composer;
        let typed = text.text();
        let empty = typed.is_empty() && !c.draft.shell();
        let plain_char = if !holds_command_mod(key) && key.ch.is_some() {
            key.text().and_then(|text| text.chars().next())
        } else {
            None
        };
        let opens_help = empty
            && !c.burst.in_burst()
            && !holds_ctrl_or_alt(key)
            && !wants_search_key(c, &keys, key)
            && pressed_fixed(OPEN_SHORTCUTS, key);
        ui.sparkle.text_changed(&typed, c.history.searching());
        ui.sparkle.before_key(&SparkleKey {
            plain_char,
            empty,
            cursor: text.selection().extent_offset,
            text: typed.to_string(),
            aside: opens_help
                || c.history.searching()
                || pressed(&keys, COMPOSER_HISTORY_SEARCH_PREVIOUS, key),
            vim_query: c.vim.searching().is_some(),
            // `/` on an empty draft goes into Insert mode first: the sparkle hears it as typed
            vim_normal: c.vim.enabled()
                && c.vim.mode() == VimMode::Normal
                && !(plain_char == Some('/') && empty),
        });
        false
    })
}

/// What [`Stand`] names, built.
fn standing(
    cx: &mut Cx<'_>,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
    wired: &Wired,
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
        Stand::Questions => questions_editor(cx, ui, &wired.outcome),
        Stand::Composer => composer(cx, ui, presentation, wired),
    }
}

/// The composer (or its passive twin in a pane beside the chat), in the sparkle's box.
fn composer(
    cx: &mut Cx<'_>,
    ui: &Rc<ThreadUi>,
    presentation: Presentation,
    wired: &Wired,
) -> AnyWidget {
    let id = read::<ThreadModel, _>(cx).id().clone();
    let shortcuts = OverlayController::of(cx).value().is_shortcuts();
    let focused = presentation.focused();
    let searching = ui.composer.history.searching();
    let drawn = slice::drawn(cx, &id);
    let held = slice::composing(cx, &drawn.status);
    // a pane beside the chat asks the features for its side flag; the chat has it in the screens
    let side = if focused {
        drawn.flags.side_conversation_active
    } else {
        let id = id.clone();
        select::<FeatureStates, _, _>(cx, move |features| features.side.is_side(&id))
    };
    let words = composer_strings::of(cx);
    let chat_words = crate::l10n::strings::of(cx).chat.placeholder;
    // the empty draft's words, the dots' protected cells (the chat's), the input being off, and why
    // the draft may only be edited
    let (mut placeholder, mut protected) = (None, chat_words);
    let (mut off, mut restricted) = (None, None);
    let setting_up =
        select::<FeatureStates, bool, _>(cx, |features| features.windows_sandbox.setting_up());
    match held.state {
        ComposerState::ParentOwned => placeholder = Some(words.parent_placeholder),
        ComposerState::ShuttingDown => off = Some(words.shutting_down),
        ComposerState::Unavailable => restricted = Some(Restricted::UnavailableThread),
        ComposerState::Open if setting_up => off = Some(words.setup_running),
        ComposerState::Open if side => {
            placeholder = Some(words.side_placeholder);
            protected = words.side_placeholder;
        }
        ComposerState::ReadOnly | ComposerState::Disabled | ComposerState::Open => {}
    }
    // the lost connection restricts the draft as well, under a cloud switch's hand-over
    if offline(cx, &id) {
        restricted = Some(Restricted::Disconnected);
    }
    let handoff = select::<SessionSlice, bool, _>(cx, |s| {
        s.cloud_switch == Some(CloudSwitch::Connecting)
            || s.new_session == Some(NewSession::Pending)
    });
    if held.state == ComposerState::Open && handoff {
        restricted = Some(Restricted::DraftHandoff);
    }
    // the gate of the draft's keys: a turn runs, a message or a question waits for its edit
    let (running, queued) = select::<ThreadModel, (bool, bool), _>(cx, |thread| {
        (
            thread.task_running(),
            !thread.queue().is_empty() || !thread.rejected_steers().is_empty(),
        )
    });
    let edit_queued = queued || asking(cx, &id) > 0;
    let queues = select::<SessionSlice, bool, _>(cx, |slice| slice.status == Session::Starting);
    let workspace = presentation != Presentation::Solo;
    let mut layers = if restricted.is_some() {
        Layers::RESTRICTED
    } else {
        Layers::CHAT
    };
    layers.chords = focused;
    let under = focused.then(|| ModeWrap {
        ui: ui.clone(),
        workspace,
    });
    let chat = ChatComposer {
        keys: Keys {
            c: ui.composer.clone(),
            thread: focused.then(|| id.clone()),
            submit: Some(wired.submit.clone()),
            gate: Some(crate::pages::session::composer::edit_keys::Gate {
                running,
                edit_queued,
                queues,
            }),
            field: Field {
                placeholder,
                max_lines: 6,
                autofocus: focused && !super::side_pane::tabs_focused(cx),
                passive: !focused || searching,
            },
            layers,
            owner: focused.then(|| wired.owner.clone()),
            under,
            restricted,
        },
        off,
    };
    if !focused {
        // a pane beside the chat shows the draft: no popups, no box, no dots
        return thread_scope(&id, chat);
    }
    // the sparkle needs to tell a command being typed from a message: the gates of the slash
    // commands and the tiers the model adds
    let tiers = chat::facts::tier_commands(
        &drawn.status,
        held.model.as_deref(),
        &drawn.catalog,
        &drawn.tiers,
    );
    let mut flags = drawn.flags;
    flags.service_tier_commands_enabled = !tiers.is_empty();
    flags.daybreak_command_description =
        crate::pages::session::popup::daybreak_row(cx, held.daybreak)
            .map(crate::features::daybreak_row);
    // the footer's overlay and search row, and a turn that runs, take the stage
    let hidden = shortcuts || held.running || searching;
    let shell = ui.composer.draft.shell();
    let sparkle = Sparkle {
        ui: ui.clone(),
        focus: ui.composer.node.clone(),
        eligible: held.eligible,
        flags,
        tiers,
        shell,
        hidden,
        placeholder: protected,
        child: SizedBox::shrink().into(),
    };
    let status_on = !drawn.status.items.as_ref().is_some_and(Vec::is_empty)
        && (held.model.is_some() || drawn.facts.agent_label.is_some());
    let slot = ComposerBox { chat, voice: VoiceStrip.into(), sparkle: Some(sparkle) }.slot();
    super::reading::cap_popup(cx, ui, status_on, slot)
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

impl_widget!(stateless eq StandFooter);

impl StatelessWidget for StandFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (ui, presentation) = (self.ui.clone(), self.presentation);
        let listen = ui.stand_listenable(cx);
        ListenableBuilder::new(listen, move |cx, _| footer(cx, &ui, presentation)).into()
    }
}

fn footer(cx: &mut Cx<'_>, ui: &Rc<ThreadUi>, presentation: Presentation) -> AnyWidget {
    let replaced =
        |footer: AnyWidget| -> AnyWidget { FooterSlot::replaced(ui.clone(), footer).into() };
    match Stand::of(cx, ui, presentation.focused()) {
        Stand::Fork | Stand::Questions => replaced(SizedBox::shrink().into()),
        Stand::Lock => replaced(lock_notice(cx, ui, true)),
        Stand::ReadOnly => {
            let base: AnyWidget = ReadOnlyNotice { ui: ui.clone(), footer: true }.into();
            if ui.composer.history.searching() {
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
            let (starting, new_failed) = select::<SessionSlice, (bool, bool), _>(cx, |s| {
                (
                    s.status == Session::Starting,
                    s.new_session == Some(NewSession::Failed),
                )
            });
            // Enter on the startup draft confirmed it: it goes when the session is ready
            let workspace_enabled = select::<TuiSettings, bool, _>(cx, |s| s.workspace_enabled);
            let hint_override = notices::composer_hint_override(
                strings,
                overlay == Overlay::Presets && !workspace_enabled,
                new_failed,
                ui.composer.draft.is_confirmed() && starting,
            );
            let slot = FooterSlot::new(ui.clone())
                .shortcuts(overlay.is_shortcuts())
                .hint_override(hint_override);
            // Ctrl+R's search and Vim's `/` query take the row while they are typed
            ComposerFooter {
                history: ui.composer.history.clone(),
                vim: ui.composer.vim.clone(),
                draft: ui.composer.draft.clone(),
                global: Some(GlobalScope {
                    c: ui.composer.clone(),
                    thread: Some(thread.id().clone()),
                }),
                slot: slot.into(),
            }
            .into()
        }
    }
}

mod notices;
mod questions;
pub(super) mod send;

use notices::{ReadOnlyNotice, lock_notice};
pub(super) use questions::{edit_queued, turn_ended};
use questions::{question_outcome, questions_editor};
