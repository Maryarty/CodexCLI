//! The session page (tree §0, §1): the transcript over the bottom pane, assembled from widgets
//! that read what they show themselves. Its keys are rtwk's Shortcuts and Actions: the page binds
//! its keys (and the leader chords) to intents (`intents.rs`); the composer's layers raise the
//! keys they take before the field as intents too; the page's `Actions` do them
//! (`page_actions.rs`). The banner gate is the page's one piece of state, given to the tree below.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::focus::{
    Action, ActionCx, Actions, AnyIntent, CallbackAction, Focus, Intent, KeyBindings, KeyCombo,
    KeyEventResult, KeyPress, Shortcuts,
};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::layout::{Alignment, Stack, StackFit};
use rtwk::provider::{Provider, read, select};
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::SessionSlice;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    CHAT_DECREASE_REASONING_EFFORT, CHAT_EDIT_QUEUED_MESSAGE, CHAT_INCREASE_REASONING_EFFORT,
    CHAT_INTERRUPT_TURN, CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE,
    CHAT_TOGGLE_VOICE, PAGER_CLOSE_TRANSCRIPT, VOICE_TOGGLE_VOICE_MUTE,
};
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::select::reasoning::Direction;
use codex_tui_core::threads::ThreadModel;

use crate::pages::session::composer::chords;
use crate::pages::session::transcript::view::Transcript;
use crate::widgets::finder::Mode as FindMode;
use crate::widgets::thread_ui::{Overlay, ThreadUi};

use super::Presentation;
use super::banners::BannerGate;
use super::bottom_pane::{self, BottomPane};
use super::chat_keys::{self, ChatKey};
use super::intents::*;
use super::page_actions as act;
use super::side_pane;

/// The chat screen of one thread's controllers.
#[derive(Clone)]
pub struct SessionPage {
    pub ui: Rc<ThreadUi>,
    pub(super) presentation: Presentation,
}

impl PartialEq for SessionPage {
    fn eq(&self, other: &SessionPage) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.presentation == other.presentation
    }
}

impl_widget!(stateful eq SessionPage);

/// The banner gate, and the widget's controllers for the actions' callbacks (an rtwk callback
/// sees its state, not its widget).
pub struct SessionPageScope {
    banner: BannerGate,
    ui: Rc<ThreadUi>,
    focused: bool,
}

type St = SessionPageScope;

/// A handler of the page's state for an event (Rebuild answered by the closure).
macro_rules! cb {
    ($cx:expr, $event:ty, $f:expr) => {
        $cx.callback_with::<$event>($f)
    };
}

impl StatefulWidget for SessionPage {
    type State = SessionPageScope;

    fn create_state(&self) -> SessionPageScope {
        SessionPageScope {
            banner: BannerGate::new(),
            ui: self.ui.clone(),
            focused: self.presentation.focused(),
        }
    }
}

impl State for SessionPageScope {
    type Widget = SessionPage;
    type Msg = ();

    fn did_update_widget(&mut self, old: &SessionPage, w: &SessionPage, cx: &mut Cx<'_, Self>) {
        self.focused = w.presentation.focused();
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            // the thread under the page changed: what it had open closes
            old.ui.questions.0.open.set(false);
            old.ui.modes.close();
            old.ui.overlay.set_value(Overlay::None);
            self.ui = w.ui.clone();
        }
        if w.presentation.focused() && !old.presentation.focused() && !side_pane::tabs_focused(cx) {
            w.ui.composer_node.request_focus();
        }
    }

    fn dispose(&mut self) {
        self.banner.options.dispose();
    }

    fn build(&self, w: &SessionPage, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let ui = &w.ui;
        let keymap = crate::keymap::keymap(cx);
        let workspace = w.presentation != Presentation::Solo;
        let (can_interrupt, running) =
            select::<ThreadModel, _, _>(cx, |t| (t.can_interrupt(), t.task_running()));
        let pane = BottomPane { ui: ui.clone(), presentation: w.presentation };
        let inline = AppBinding::maybe_of(cx).is_some_and(|b| b.mode() == ScreenMode::Inline);
        let inline_draft =
            inline && super::transcript_header::startup_draft(&read::<SessionSlice, _>(cx));
        let pet = bottom_pane::page_pet(cx, &pane);
        let page = bottom_pane::page(transcript(ui, inline_draft), pane.into(), inline_draft, pet);
        let page: AnyWidget = chords::leader_layer(&keymap, workspace, page.into());
        let keys = page_keys(cx, &keymap, workspace, can_interrupt);
        let page = Shortcuts::combos(keys, page).debug_label("session-page");
        let gates = act::Gates::of(cx, ui);
        let page = actions(cx, ui, running, can_interrupt, gates, page.into());
        let page = find_keys(ui, &keymap, page);
        let page = hints(cx, &keymap, can_interrupt, page);
        // the overlay and the draft change the page's shape: the page listens to them itself
        let listen = Rc::new(<dyn Listenable>::merge([
            Some(ui.overlay.listenable() as Rc<dyn Listenable>),
            Some(ui.draft.listenable() as Rc<dyn Listenable>),
        ]));
        let shown = ListenableBuilder::new(listen, move |_, _| page.clone());
        Provider::value(self.banner.clone()).child(shown).into()
    }
}

/// The transcript node with its startup header and welcome blossom (shown over an empty draft).
fn transcript(ui: &Rc<ThreadUi>, inline_draft: bool) -> Stack {
    let blossom = ui.composer.text().is_empty()
        && !ui.draft.shell()
        && ui.overlay.value() == Overlay::None
        && ui.draft.search_state().is_none();
    Stack::new()
        .fit(StackFit::Passthrough)
        .alignment(Alignment::CENTER)
        .child(Transcript::live((**ui).clone(), inline_draft, blossom))
}

/// The page's keys: the fixed keys, Tab's queue and the chat's key actions, each to its intent.
fn page_keys(
    cx: &mut Cx<'_, St>,
    keymap: &Keymap,
    workspace: bool,
    can_interrupt: bool,
) -> Vec<(KeyCombo, AnyIntent)> {
    let mut pairs: Vec<(KeyCombo, AnyIntent)> = Vec::new();
    let mut bind = |key: KeyPress, intent: AnyIntent| {
        let combo = KeyCombo::of(key);
        if !pairs.iter().any(|(bound, _)| *bound == combo) {
            pairs.push((combo, intent));
        }
    };
    let fixed_keys = [
        (fixed::INTERRUPT_OR_QUIT, AnyIntent::new(InterruptIntent)),
        (fixed::QUIT_ON_EMPTY, AnyIntent::new(QuitIntent)),
        (fixed::ESCAPE, AnyIntent::new(EscapeIntent)),
        (fixed::DEBUG_KEY, AnyIntent::new(DebugMenuIntent)),
        (fixed::TRANSCRIPT_PAGE_UP, AnyIntent::new(ScrollIntent(Scroll::Page(-1)))),
        (fixed::TRANSCRIPT_PAGE_DOWN, AnyIntent::new(ScrollIntent(Scroll::Page(1)))),
        (fixed::TRANSCRIPT_TOP, AnyIntent::new(ScrollIntent(Scroll::Top))),
        (fixed::TRANSCRIPT_TOP_ALT, AnyIntent::new(ScrollIntent(Scroll::Top))),
        (fixed::TRANSCRIPT_LATEST, AnyIntent::new(ScrollIntent(Scroll::Latest))),
        (fixed::TRANSCRIPT_LATEST_ALT, AnyIntent::new(ScrollIntent(Scroll::Latest))),
    ];
    for (id, intent) in fixed_keys {
        for key in crate::keymap::presses(keymap, id) {
            let claimed = workspace && side_pane::claims_key(keymap, &key);
            // a chord prefix belongs to the leader layer; a configured turn binding wins over
            // the page's keys (the physical Escape still runs the ladder)
            let prefix =
                id == fixed::DEBUG_KEY && chords::is_any_chord_prefix(keymap, workspace, &key);
            let turn = id != fixed::ESCAPE
                && can_interrupt
                && crate::keymap::pressed(keymap, CHAT_INTERRUPT_TURN, &key);
            if !(claimed || prefix || turn) {
                bind(key, intent.clone());
            }
        }
    }
    for key in crate::keymap::presses(keymap, fixed::TAB) {
        bind(key, AnyIntent::new(QueueDraftIntent));
    }
    let voice = ChatKey::VoiceMute.enabled(cx);
    for (chat_key, key) in chat_keys::presses(keymap) {
        let id = chat_key.id();
        let skip = (workspace && side_pane::claims_key(keymap, &key))
            || chat_key == ChatKey::CloseTranscript
            || (id == CHAT_TOGGLE_VOICE
                && [CHAT_NEXT_PERMISSION_MODE, CHAT_PREVIOUS_PERMISSION_MODE]
                    .into_iter()
                    .any(|p| crate::keymap::pressed(keymap, p, &key)))
            || (id == VOICE_TOGGLE_VOICE_MUTE && !voice)
            || (id != VOICE_TOGGLE_VOICE_MUTE
                && voice
                && crate::keymap::pressed(keymap, VOICE_TOGGLE_VOICE_MUTE, &key));
        if !skip {
            bind(key, AnyIntent::new(ChatKeyIntent(chat_key)));
        }
    }
    pairs
}

/// Tab's queue is the page's only for a draft it may send (`queue_keys`): read when the key comes.
struct QueueAction {
    ui: Rc<ThreadUi>,
    running: bool,
    on: Handler<QueueDraftIntent>,
}

impl Action<QueueDraftIntent> for QueueAction {
    fn is_enabled(&self, _: &QueueDraftIntent) -> bool {
        let shell = self.ui.draft.shell();
        (self.running || !shell)
            && !(self.ui.composer.text().is_empty() && !shell)
            && self.ui.draft.search_state().is_none()
    }
    fn invoke(&self, intent: &QueueDraftIntent, cx: &mut ActionCx<'_>) {
        cx.emit(&self.on, intent.clone());
    }
}

fn on<T: Intent + Clone>(h: Handler<T>) -> CallbackAction<T> {
    CallbackAction::new(h)
}

/// The page's actions: one per intent.
fn actions(
    cx: &mut Cx<'_, St>,
    ui: &Rc<ThreadUi>,
    running: bool,
    can_interrupt: bool,
    gates: act::Gates,
    child: AnyWidget,
) -> AnyWidget {
    // the leader chords' intents wait on the gates (the key passes on while they do not)
    let queue = cb!(cx, QueueDraftIntent, |s, _, cx| {
        act::queue(&s.ui, cx);
        Rebuild::No
    });
    Actions::new(child)
        .action(on(cb!(cx, InterruptIntent, |s, _, cx| { act::ctrl_c(&s.ui, cx); Rebuild::No })))
        .action(on(cb!(cx, QuitIntent, |s, _, cx| { act::ctrl_d(&s.ui, cx); Rebuild::No })))
        .action(on(cb!(cx, EscapeIntent, |s, _, cx| { act::escape(&s.ui, cx); Rebuild::No })))
        .action(on(cb!(cx, DebugMenuIntent, |_, _, cx| { act::debug_menu(cx); Rebuild::No })))
        .action(on(cb!(cx, ScrollIntent, |s, i, cx| { act::scroll(&s.ui, cx, i.0); Rebuild::No })))
        .action(QueueAction { ui: ui.clone(), running, on: queue })
        .action(on(cb!(cx, EditQueuedIntent, |s, _, cx| { act::edit_queued(&s.ui, cx); Rebuild::No })))
        .action(on(cb!(cx, AgentsIntent, |s, _, cx| { act::agents(&s.ui, cx); Rebuild::No })))
        .action(on(cb!(cx, ShortcutsIntent, |s, _, _| { act::toggle_shortcuts(&s.ui); Rebuild::No })))
        .action(on(cb!(cx, InterruptTurnIntent, |_, _, cx| { act::interrupt_turn(cx); Rebuild::No })).enabled(can_interrupt))
        .action(on(cb!(cx, ReasoningIntent, |_, i, cx| { act::reasoning(cx, i.0); Rebuild::No })))
        .action(gates.gate(on(cb!(cx, ChatKeyIntent, |s, i, cx| { act::chat_key(&s.ui, cx, i.0); Rebuild::No })), act::Gates::chat_key))
        .action(on(cb!(cx, BannerIntent, |s, i, cx| { act::banner(&s.banner, cx, i.0); Rebuild::Yes })))
        .action(gates.gate(on(cb!(cx, PresetsIntent, |s, i, cx| { act::presets(&s.ui, cx, i.0); Rebuild::No })), act::Gates::presets))
        .action(gates.gate(on(cb!(cx, ChangeHostIntent, |s, _, cx| { act::change_host(&s.ui, cx); Rebuild::No })), act::Gates::change_host))
        .action(on(cb!(cx, SelectionIntent, |s, i, cx| { act::selection(&s.ui, cx, i.0); Rebuild::No })))
        .action(gates.gate(on(cb!(cx, BrowseIntent, |s, i, cx| { act::browse(&s.ui, cx, i.0); Rebuild::No })), act::Gates::browse))
        .action(on(cb!(cx, WorkspaceIntent, |s, i, cx| { if s.focused { side_pane::take(cx, i.0); } Rebuild::No })))
        .action(on(cb!(cx, PickIntent, |s, i, cx| { act::pick(&s.ui, cx, &i.0); Rebuild::No })))
        .into()
}

/// The Find field is a sibling of the composer: its selection keys reach this common ancestor,
/// and a close key its query did not use must not close the reader or reach a chat action.
fn find_keys(ui: &Rc<ThreadUi>, keymap: &Rc<Keymap>, child: AnyWidget) -> AnyWidget {
    let (ui, keymap) = (ui.clone(), keymap.clone());
    Focus::new(child)
        .on_key_event(move |_, key| {
            if ui.find.paused()
                && !ui.select.active()
                && crate::pages::session::transcript::selection::key(&key).is_some()
            {
                // the selection's copy keys while Find holds a match: the composer's layer takes
                // them when it has the focus; here only the Find field's own keys arrive
                KeyEventResult::Ignored
            } else if ui.find.mode() == FindMode::Editing
                && crate::keymap::pressed(&keymap, PAGER_CLOSE_TRANSCRIPT, &key)
            {
                KeyEventResult::Handled
            } else {
                KeyEventResult::Ignored
            }
        })
        .into()
}

/// The footer's entries are these bindings' hints: every key it shows is bound here.
fn hints(cx: &mut Cx<'_, St>, keymap: &Keymap, can_interrupt: bool, child: AnyWidget) -> AnyWidget {
    let pages = crate::l10n::strings::of(cx).pages;
    let edit = cb!(cx, (), |s, (), cx| { act::edit_queued(&s.ui, cx); Rebuild::No });
    let agents = cb!(cx, (), |s, (), cx| { act::agents(&s.ui, cx); Rebuild::No });
    let overlay = cb!(cx, (), |s, (), _| { act::toggle_shortcuts(&s.ui); Rebuild::No });
    let lower = cb!(cx, (), |_, (), cx| { act::reasoning(cx, Direction::Lower); Rebuild::No });
    let higher = cb!(cx, (), |_, (), cx| { act::reasoning(cx, Direction::Raise); Rebuild::No });
    let interrupt = cb!(cx, (), |_, (), cx| { act::interrupt_turn(cx); Rebuild::No });
    // Shift+Left is the edit-queued key before it is Left's agents (the chat's own keys first)
    let mut keys = crate::keymap::bindings(keymap, CHAT_EDIT_QUEUED_MESSAGE, &edit);
    keys.push(("left".to_string(), agents));
    keys.push((pages.key_shortcuts.to_string(), overlay));
    keys.extend(crate::keymap::bindings(keymap, CHAT_DECREASE_REASONING_EFFORT, &lower));
    keys.extend(crate::keymap::bindings(keymap, CHAT_INCREASE_REASONING_EFFORT, &higher));
    if can_interrupt {
        let escape = crate::keymap::names(keymap, fixed::ESCAPE);
        keys.extend(
            crate::keymap::bindings(keymap, CHAT_INTERRUPT_TURN, &interrupt)
                .into_iter()
                .filter(|(key, _)| !escape.contains(key)),
        );
    }
    KeyBindings::new(crate::keymap::first_of_each(keys), child)
        .hints([
            ("left", pages.hint_agents),
            (pages.key_shortcuts, pages.hint_shortcuts),
        ])
        .into()
}
