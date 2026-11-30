//! What the page's intents do (`session_page.rs` binds them): plain functions over the thread's
//! controllers and the app's providers. Esc's ladder, Ctrl+C and Ctrl+D, the transcript's
//! scroll, the overlay, the presets menu, the banner and the chat's key actions.

use std::rc::Rc;

use rtwk::focus::{Action, ActionCx, CallbackAction, Intent};
use rtwk::navigation::{Navigator, PageRoute};
use rtwk::provider::{Provider, read, select};
use rtwk::{Cx, State};

use codex_tui_core::app::{Intent as AppIntent, Session, SessionSlice};
use codex_tui_core::commands::Target;
use codex_tui_core::keymap::actions::{CHAT_INTERRUPT_TURN, PAGER_CLOSE_TRANSCRIPT};
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::backtrack::{EscStep, Targets};
use codex_tui_core::screens::select::models;
use codex_tui_core::screens::select::quick_dials::{Composer as DialComposer, Gate, Open, Settings};
use codex_tui_core::screens::select::reasoning::Direction;
use codex_tui_core::screens::select::{Intent as SelectIntent, QueueDialog, QueueOpen};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, ScreenThreadIntent, chat};
use codex_tui_core::threads::{Queued, Ran, ThreadModel, UserMessage};

use crate::app::debug::menu::DebugMenu;
use crate::app::start_page::ProvisionalDraft;
use crate::app::view::Hs;
use crate::features::{self, PageKey};
use crate::pages::session::actions::{reasoning_shortcut, reserve_only, run};
use crate::pages::session::banners::BannerGate;
use crate::pages::session::chat_keys::ChatKey;
use crate::pages::session::composer::queue::{DeferredLine, Delivery, message};
use crate::pages::session::composer::{clear_sent, submission};
use crate::pages::session::composer_slot::{self, send};
use crate::pages::session::intents::{Banner, ChatKeyIntent, PresetsIntent, Scroll};
use crate::pages::session::live::browse::Browse;
use crate::pages::session::open::open;
use crate::pages::session::side_pane;
use crate::pages::session::transcript::mode_keys;
use crate::pages::session::transcript::selection::Key as SelectionKey;
use crate::sheets::select::hud::{self, Step as PresetStep};
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::{Input, Overlay, ThreadUi};

fn hs<S: 'static>(cx: &mut Cx<'_, S>) -> Rc<Hs> {
    read::<Hs, _>(cx)
}

/// Ctrl+C: during the provisional chat it clears or quits; else the side conversation ends, a
/// feature takes it, the turn stops, or the app quits (`on_ctrl_c`).
pub(super) fn ctrl_c<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    if send::provisional(cx) {
        if ui.composer.text().is_empty() {
            cx.emit(&hs.quit, ());
        } else {
            clear_sent(ui);
            ui.draft.clear_confirmed();
        }
        return;
    }
    ui.modes.interrupt();
    let words = crate::pages::session::composer::strings::of(cx);
    let draft = ui.draft.submission(&ui.composer, |n| words.image(n));
    if draft.text.is_empty()
        && draft.images.is_empty()
        && draft.remote_images.is_empty()
        && !ui.draft.shell()
        && side_pane::interrupt_side(cx)
    {
        return;
    }
    if feature_takes(PageKey::Interrupt, ui, cx, &hs) {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    if thread.can_interrupt() {
        cx.emit(&hs.interrupt, thread.id().clone());
    } else {
        cx.emit(&hs.quit, ());
    }
}

/// Ctrl+D: a feature takes it, or the app quits on an empty draft while nothing runs.
pub(super) fn ctrl_d<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    if send::provisional(cx) {
        if ui.composer.text().is_empty() {
            cx.emit(&hs.quit, ());
        }
        return;
    }
    if feature_takes(PageKey::Quit, ui, cx, &hs) {
        return;
    }
    if ui.composer.text().is_empty() && !read::<ThreadModel, _>(cx).is_running() {
        cx.emit(&hs.quit, ());
    }
}

/// A feature that owns the thread shown takes Ctrl+C or Ctrl+D first (`maybe_return_from_side`).
fn feature_takes<S: 'static>(key: PageKey, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) -> bool {
    let thread = read::<ThreadModel, _>(cx).id().clone();
    match features::run_key(key, &thread, &submission(ui), cx) {
        Some(intent) => {
            cx.emit(&hs.intent, AppIntent::Feature(intent));
            true
        }
        None => false,
    }
}

/// Esc, the page's ladder: the overlay, the confirmed startup draft, the questions' editor, the
/// locks, browsing, the detailed transcript's backtrack, the reader's way back, a running turn, a
/// page over another, the backtrack's priming.
pub(super) fn escape<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let (modes, hs) = (&ui.modes, hs(cx));
    if ui.overlay.value() != Overlay::None {
        ui.overlay.set_value(Overlay::None);
        return;
    }
    // Esc cancels the confirmed startup draft: the text stays (`cancel_startup_submission`)
    if ui.draft.clear_confirmed() || send::provisional(cx) {
        return;
    }
    if ui.questions.0.open.replace(false) {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    if thread.provider_error().is_some() || thread.read_only() {
        modes.close();
        let target = if thread.read_only() { Target::Agents } else { Target::Resume };
        open(cx, target);
        return;
    }
    if modes.browsing() {
        modes.cancel_browsing(&ui.follow);
        return;
    }
    // the detailed transcript with an empty composer: Esc browses the prompts; with none to
    // browse the transcript closes and the chat says so
    if modes.detailed() && ui.composer.text().is_empty() {
        let targets = Targets::of(thread.transcript(), thread.can_load_history());
        modes.remember_browsing(&ui.follow);
        if modes.esc(Some(thread.id()), targets) == EscStep::NoPrevious {
            modes.close();
            no_previous(&thread, cx, &hs);
        }
        return;
    }
    let keymap = crate::keymap::keymap(cx);
    let esc_is = |id| {
        crate::keymap::press_for(fixed::ESCAPE)
            .is_some_and(|esc| crate::keymap::pressed(&keymap, id, &esc))
    };
    if ui.may_close_transcript() && esc_is(PAGER_CLOSE_TRANSCRIPT) {
        modes.switch_details(&ui.follow, ui.find.active(), true);
        return;
    }
    // Esc is the reader's way back before it is the chat's (`handle_scroll_key`)
    let empty = ui.composer.text().is_empty();
    let editing = thread.screen_slots().backtrack.editing();
    let away = ui.follow.away();
    if away && (!empty || thread.can_interrupt() || editing) {
        ui.follow.jump_to_latest();
        if !empty || thread.can_interrupt() {
            return;
        }
    }
    if thread.can_interrupt() {
        if esc_is(CHAT_INTERRUPT_TURN) {
            interrupt(&thread, cx, &hs);
        }
        return;
    }
    // the chat as a page over another (a debug entry) goes back
    if Navigator::maybe_pop(cx) {
        return;
    }
    // the first Esc primes, the second opens the detailed transcript with the newest prompt
    // marked (`handle_backtrack_esc_key`); while an edit is under way no other starts
    if !editing {
        let targets = Targets::of(thread.transcript(), thread.can_load_history());
        match modes.chat_esc(Some(thread.id()), empty, targets) {
            EscStep::Primed { .. } => {
                modes.remember_browsing(&ui.follow);
                if away {
                    ui.follow.jump_to_latest();
                }
            }
            EscStep::NoPrevious => {
                if away {
                    ui.follow.jump_to_latest();
                }
                no_previous(&thread, cx, &hs);
            }
            _ => {
                if away && !modes.browsing() {
                    ui.follow.jump_to_latest();
                }
            }
        }
    }
}

fn no_previous<S: 'static>(thread: &ThreadModel, cx: &mut Cx<'_, S>, hs: &Hs) {
    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::NoPreviousMessage);
    cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
}

/// Interrupting with steers waiting sends them together.
fn interrupt<S: 'static>(thread: &ThreadModel, cx: &mut Cx<'_, S>, hs: &Hs) {
    if !thread.can_interrupt() {
        return;
    }
    let waiting = !thread.pending_steers().is_empty()
        || (thread.screen_slots().chat.review_mode() && !thread.rejected_steers().is_empty());
    if waiting {
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::InterruptForSteers);
        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
    } else {
        cx.emit(&hs.interrupt, thread.id().clone());
    }
}

/// A configured interrupt binding other than the physical Escape.
pub(super) fn interrupt_turn<S: 'static>(cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    interrupt(&read::<ThreadModel, _>(cx), cx, &hs);
}

pub(super) fn debug_menu<S: 'static>(cx: &mut Cx<'_, S>) {
    drop(Navigator::of(cx).push::<()>(PageRoute::<()>::new(|_| DebugMenu.into())));
}

pub(super) fn scroll<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, to: Scroll) {
    match to {
        Scroll::Page(pages) => ui.follow.page(i64::from(pages)),
        Scroll::Top => crate::pages::session::transcript::history::to_beginning(cx, &ui.follow),
        Scroll::Latest => ui.follow.jump_to_latest(),
    }
}

pub(super) fn queue<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    send::queue_draft(ui, cx, &hs);
}

pub(super) fn pick<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>, text: &Rc<str>) {
    let hs = hs(cx);
    send::picked(text, ui, cx, &hs);
}

/// The edit-queued key: the questions' editor opens when questions wait, else the newest queued
/// message comes back to the composer.
pub(super) fn edit_queued<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    composer_slot::edit_queued(ui, cx, &hs);
}

/// `←` on an empty composer: the agents page.
pub(super) fn agents<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    if ui.composer.text().is_empty() || read::<ThreadModel, _>(cx).read_only() {
        open(cx, Target::Agents);
    }
}

/// `?`: the shortcut overlay above the composer.
pub(super) fn toggle_shortcuts(ui: &ThreadUi) {
    let next = if ui.overlay.value() == Overlay::Shortcuts { Overlay::None } else { Overlay::Shortcuts };
    ui.overlay.set_value(next);
}

pub(super) fn reasoning<S: 'static>(cx: &mut Cx<'_, S>, direction: Direction) {
    let hs = hs(cx);
    reasoning_shortcut(cx, &hs, direction);
}

pub(super) fn chat_key<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, key: ChatKey) {
    if key.enabled(cx) {
        let hs = hs(cx);
        key.run(cx, &hs, ui);
    }
}

pub(super) fn banner<S: 'static>(gate: &BannerGate, cx: &mut Cx<'_, S>, key: Banner) {
    let hs = hs(cx);
    let Some(shown) = gate.keys.get().backend else {
        return;
    };
    match key {
        Banner::Pick(row) => shown.pick(row, &hs, cx),
        Banner::Dismiss => drop(shown.dismiss(gate, &hs, cx)),
    }
}

/// `change_host`: the empty conversation moves to the next backend (not under the overlay).
pub(super) fn change_host<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    if ui.overlay.value() != Overlay::Shortcuts {
        let hs = hs(cx);
        cx.emit(&hs.cycle, ());
    }
}

pub(super) fn selection<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, key: SelectionKey) {
    let hs = hs(cx);
    mode_keys::selected(ui, &hs, cx, key);
}

pub(super) fn browse<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, step: Browse) {
    let hs = hs(cx);
    mode_keys::browsed(ui, &hs, cx, step);
}

/// A key of the `/presets` menu (`Step::Open`: the command, which opens it where presets can be
/// used); any other key closes it and goes on.
pub(super) fn presets<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>, key: PresetStep) {
    let hs = hs(cx);
    let gate = gate_of(cx);
    if key == PresetStep::Open {
        let intent = SelectIntent::Quick { gate, open: Open::Menu };
        cx.emit(&hs.screen, ScreenIntent::Select(intent));
        if gate == Gate::Ready {
            ui.overlay.set_value(Overlay::Presets);
        }
        return;
    }
    if key == PresetStep::Hold || ui.overlay.value() != Overlay::Presets {
        return;
    }
    ui.overlay.set_value(Overlay::None);
    let states = read::<ScreenStates, _>(cx);
    let quick = &states.select.quick;
    // a digit with a preset runs it as typed, behind the draft (`recall_quick_dial`)
    if let Some(input) = hud::recalled(key, quick) {
        if gate == Gate::Ready {
            ui.follow.jump_to_latest();
            recall(&input, ui, cx, &hs);
        } else {
            let intent = SelectIntent::Quick { gate, open: Open::Menu };
            cx.emit(&hs.screen, ScreenIntent::Select(intent));
        }
        return;
    }
    let settings = key.wants_settings().then(|| settings_of(cx, &states));
    let composer = key.wants_composer().then(|| composer_of(ui, cx, &states));
    if let Some(open) = hud::opening(key, quick, settings, composer) {
        let intent = if gate != Gate::Ready || matches!(open, Open::Recall(_)) {
            SelectIntent::Quick { gate, open }
        } else {
            SelectIntent::OpenQueueDialog(Box::new(QueueOpen {
                thread: read::<ThreadModel, _>(cx).id().clone(),
                issued: None,
                dialog: QueueDialog::Preset { gate, open },
            }))
        };
        cx.emit(&hs.screen, ScreenIntent::Select(intent));
    }
}

/// `quick_dials_available`: a conversation that takes no direct input, or one not configured
/// yet, has no presets.
fn gate_of<S: 'static>(cx: &mut Cx<'_, S>) -> Gate {
    let states = read::<ScreenStates, _>(cx);
    let thread = read::<ThreadModel, _>(cx);
    if states.chat.flags.side_conversation_active || thread.screen_slots().chat.parent_owned {
        Gate::Blocked
    } else if !matches!(read::<SessionSlice, _>(cx).status, Session::Ready) {
        Gate::Starting
    } else {
        Gate::Ready
    }
}

fn settings_of<S: 'static>(cx: &mut Cx<'_, S>, states: &ScreenStates) -> Settings {
    let (session, thread) = (read::<SessionSlice, _>(cx), read::<ThreadModel, _>(cx));
    let facts = &states.chat.status;
    let current = models::Current {
        reserve: reserve_only(&session, states, &thread),
        ..models::Current::from_facts(facts)
    };
    Settings::from_facts(facts, current)
}

fn composer_of<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, states: &ScreenStates) -> DialComposer {
    let draft = message(&submission(ui), ui, cx, states);
    DialComposer {
        images: !draft.images.is_empty() || !draft.remote_images.is_empty(),
        mentions: !draft.mentions.is_empty(),
        text: draft.text,
    }
}

/// The preset's input as typed: behind a running turn it waits in the queue, else it runs now.
fn recall<S: State>(input: &str, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) {
    let thread = read::<ThreadModel, _>(cx);
    let message = UserMessage::text(input);
    if thread.is_running() {
        let queued = ScreenThreadIntent::Chat(chat::ThreadIntent::Queue(Queued::of(message, false)));
        cx.emit(&hs.thread_screen, (thread.id().clone(), queued));
    } else {
        let deferred = Some(DeferredLine::Preset(&message));
        run(input, deferred, ui, cx, hs, Delivery::Drain, &mut Some(Ran::Submitted));
    }
}

/// What the leader chords' intents wait on (the old `target_enabled`): read at build from what
/// the thread and the session select, and from the controllers when the key comes.
#[derive(Clone)]
pub(super) struct Gates {
    ui: Rc<ThreadUi>,
    /// The startup gate is provisional: the page's leader actions wait.
    provisional: bool,
    /// The backend control is shown (`Local  ⌃x b to cycle`).
    control: bool,
    /// Nothing but the composer may stand in its place (no lock, not read-only).
    composer: bool,
    asked: usize,
}

impl Gates {
    pub(super) fn of<S: 'static>(cx: &mut Cx<'_, S>, ui: &Rc<ThreadUi>) -> Gates {
        let (idle, read_only, locked) = select::<ThreadModel, _, _>(cx, |t| {
            let idle = t.transcript().is_empty()
                && !t.is_running()
                && t.queue().is_empty()
                && t.last_submit().is_none();
            (idle, t.read_only(), composer_slot::lock_of(t).is_some())
        });
        let id = read::<ThreadModel, _>(cx).id().clone();
        let asked = composer_slot::asking(cx, &id);
        let ready = select::<SessionSlice, _, _>(cx, move |s| {
            s.status == Session::Ready && s.active.as_ref() == Some(&id)
        });
        let offered = select::<ScreenStates, _, _>(cx, |s| s.agents.cycle_offer().is_some());
        Gates {
            ui: ui.clone(),
            provisional: Provider::<ProvisionalDraft>::maybe_of(cx, true).is_some_and(|p| p.0),
            control: idle && ready && offered,
            composer: !read_only && !locked,
            asked,
        }
    }

    /// `action`, enabled while `rule` holds.
    pub(super) fn gate<T>(
        &self,
        on: CallbackAction<T>,
        rule: fn(&Gates, &T) -> bool,
    ) -> Gated<T> {
        Gated { on, gates: self.clone(), rule }
    }

    /// No history search or Find query is being edited, and the startup is not provisional.
    fn open(&self) -> bool {
        !self.provisional && !self.ui.draft.searching() && self.ui.find.mode() != FindMode::Editing
    }

    fn composer(&self) -> bool {
        self.open() && self.composer && !composer_slot::editing(&self.ui, self.asked)
    }

    /// The detailed transcript may be closed by its key now.
    fn may_close(&self) -> bool {
        let ui = &self.ui;
        ui.modes.detailed()
            && !ui.modes.browsing()
            && !ui.find.active()
            && ui.modes.input() == Input::Plain
            && !ui.selection.held()
            && !ui.select.active()
            && !ui.select.extending()
            && !ui.activity.focused()
            && !ui.copy.active()
    }

    pub(super) fn change_host(&self, _: &super::intents::ChangeHostIntent) -> bool {
        self.composer() && self.control && !self.ui.draft.searching()
    }

    pub(super) fn chat_key(&self, intent: &ChatKeyIntent) -> bool {
        match intent.0 {
            ChatKey::Select => self.composer(),
            ChatKey::VoiceMute => self.open(),
            ChatKey::CloseTranscript => self.open() && self.may_close(),
            _ => true,
        }
    }

    pub(super) fn presets(&self, intent: &PresetsIntent) -> bool {
        intent.0 != PresetStep::Open || self.composer()
    }

    pub(super) fn browse(&self, intent: &super::intents::BrowseIntent) -> bool {
        intent.0 != Browse::Details || (self.open() && self.ui.modes.browsing())
    }
}

/// An action that does its intent while its gate lets it.
pub(super) struct Gated<T> {
    on: CallbackAction<T>,
    gates: Gates,
    rule: fn(&Gates, &T) -> bool,
}

impl<T: Intent + Clone> Action<T> for Gated<T> {
    fn is_enabled(&self, intent: &T) -> bool {
        self.on.is_enabled(intent) && (self.rule)(&self.gates, intent)
    }
    fn invoke(&self, intent: &T, cx: &mut ActionCx<'_>) {
        self.on.invoke(intent, cx);
    }
}
