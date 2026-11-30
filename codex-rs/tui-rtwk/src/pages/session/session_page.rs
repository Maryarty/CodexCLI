//! The session page (tree §0, §1): the transcript over the bottom pane, assembled from widgets
//! that read what they show themselves. Its keys are rtwk's Shortcuts and Actions: the page binds
//! its keys (and the leader chords) to intents (`intents.rs`, the tables in `chat_keys.rs`); the
//! composer's layers raise the keys they take before the field as intents too; one `Action` per
//! intent does it (`page_actions.rs`, `chat_keys.rs`) while it is enabled. What the page owns is
//! the banner gate and the overlay (`?`, `/presets`), given to the tree below by Providers, and
//! the one-shots of the model it carries out (`Listener`).

use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::focus::{AnyIntent, KeyCombo, KeyPress, Shortcuts};
use rtwk::foundation::ListenableBuilder;
use rtwk::layout::{Alignment, Stack, StackFit};
use rtwk::provider::{Provider, read};
use rtwk::{AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::SessionSlice;
use codex_tui_core::commands::Target;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    CHAT_DECREASE_REASONING_EFFORT, CHAT_EDIT_QUEUED_MESSAGE, CHAT_INCREASE_REASONING_EFFORT,
};
use codex_tui_core::screens::select::reasoning::Direction;

use crate::pages::session::composer::{chords, edges};
use crate::pages::session::transcript::view::Transcript;
use crate::widgets::directives::{Edge, Listener};
use crate::widgets::thread_ui::{Overlay, OverlayController, ThreadUi, merged};

use super::banners::BannerGate;
use super::bottom_pane::{self, BottomPane};
use super::chat_keys as keys;
use super::intents::*;
use super::page_actions as act;
use super::{Presentation, composer_slot, side_pane};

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

impl SessionPage {
    /// The page of these controllers: another thread's are other controllers, and another
    /// element with its own overlay, banner gate and listener. The first thread takes over the
    /// blank controllers (`ThreadUiMap::ensure`), and its page the blank's: a help open over the
    /// start stays open.
    pub fn scoped(self) -> AnyWidget {
        let ui = Rc::as_ptr(&self.ui) as usize;
        AnyWidget::from(self).with_key(Key::value(ui))
    }
}

/// What the page keeps: the banner gate and the overlay (Providers below it), the controllers the
/// actions' callbacks use (an rtwk callback sees its state, not its widget), and the handler of
/// the model's one-shots, made once.
pub struct SessionPageScope {
    pub(super) banner: BannerGate,
    pub(super) overlay: OverlayController,
    pub(super) ui: Rc<ThreadUi>,
    presentation_focused: bool,
    edges: Option<Handler<Edge>>,
}

pub(super) type St = SessionPageScope;

impl StatefulWidget for SessionPage {
    type State = SessionPageScope;

    fn create_state(&self) -> SessionPageScope {
        SessionPageScope {
            banner: BannerGate::new(),
            overlay: OverlayController::default(),
            ui: self.ui.clone(),
            presentation_focused: self.presentation.focused(),
            edges: None,
        }
    }
}

impl State for SessionPageScope {
    type Widget = SessionPage;
    /// The held selection's copy, asked of the plan prompt's keys (they have no context).
    type Msg = SelectionIntent;

    fn init_state(&mut self, _: &SessionPage, cx: &mut Cx<'_, Self>) {
        // the composer takes the focus where its scope holds none: asked once the first frame is
        // built (a pet's cover mounts the page while it lays out)
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.callback_with(|s: &mut St, _: Duration, cx| {
                if s.presentation_focused && !side_pane::tabs_focused(cx) {
                    s.ui.composer_node.request_focus();
                }
                Rebuild::No
            }));
        }
        self.edges = Some(cx.callback_with(|s: &mut St, edge: Edge, cx| {
            match edge {
                Edge::Due(due) => act::due(s, cx, &due),
                Edge::Front => act::front(&s.ui, cx),
                Edge::TurnEnded(thread, end) => composer_slot::turn_ended(&s.ui, cx, thread, end),
                Edge::Plan => s.plan_prompt(cx),
                Edge::Removed => crate::pages::session::open::open(cx, Target::Agents),
                // the draft's edges: the page lives while the composer comes and goes under a
                // notice, so none is a first look
                Edge::Submitted => edges::submitted(&s.ui),
                Edge::Restore(restored) => edges::restored(&s.ui, cx, &restored),
                Edge::Replayed => edges::replayed(&s.ui, cx),
                Edge::Recorded(message) => edges::recorded(&s.ui, &message),
                Edge::Draft(message) => edges::draft(&s.ui, cx, &message),
                Edge::Ready => edges::ready(&s.ui, cx),
            }
            Rebuild::No
        }));
    }

    fn did_update_widget(&mut self, old: &SessionPage, w: &SessionPage, cx: &mut Cx<'_, Self>) {
        if w.presentation.focused() && !old.presentation.focused() && !side_pane::tabs_focused(cx) {
            w.ui.composer_node.request_focus();
        }
    }

    fn dispose(&mut self) {
        self.banner.options.dispose();
        // the page leaves: the reader's mode with it
        self.ui.modes.close();
    }

    fn update(&mut self, copy: SelectionIntent, _: &SessionPage, cx: &mut Cx<'_, Self>) -> Rebuild {
        act::selection(&self.ui, cx, copy.0);
        Rebuild::No
    }

    fn build(&self, w: &SessionPage, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let ui = &w.ui;
        let keymap = crate::keymap::keymap(cx);
        let workspace = w.presentation != Presentation::Solo;
        let pane = BottomPane {
            ui: ui.clone(),
            presentation: w.presentation,
        };
        let inline = AppBinding::maybe_of(cx).is_some_and(|b| b.mode() == ScreenMode::Inline);
        let inline_draft =
            inline && super::transcript_header::startup_draft(&read::<SessionSlice, _>(cx));
        let transcript = transcript(ui, &self.overlay, inline_draft);
        let page = bottom_pane::page(transcript, pane.into(), inline_draft, ui, w.presentation);
        let page: AnyWidget = chords::leader_layer(&keymap, workspace, page.into());
        let page = layer(keys::overriding_keys(&keymap), keys::found_layer(page));
        let page = layer(page_keys(&keymap, workspace), page);
        let page = hints(cx, &keymap, page);
        let page = self.actions(cx, w, page);
        let mut stack = Stack::new().fit(StackFit::Passthrough).child(page);
        if let Some(on_edge) = self.edges.clone() {
            stack = stack.child(Listener { on_edge });
        }
        let page = stack;
        let overlay = Provider::value(self.overlay.clone()).child(page);
        Provider::value(self.banner.clone()).child(overlay).into()
    }
}

impl SessionPageScope {
    /// The prompt "Implement this plan?": a selection the reader holds is copied by its keys.
    fn plan_prompt(&self, cx: &mut Cx<'_, Self>) {
        let send = cx.local_sender();
        let selection = self.ui.selection.clone();
        crate::pages::session::live::plan_mode::ask(cx, move || {
            let held = selection.held();
            if held {
                send(SelectionIntent(super::transcript::selection::Key::Copy));
            }
            held
        });
    }
}

/// The transcript with its startup header; the welcome blossom shows over an empty draft, so the
/// transcript listens to the draft and the overlay itself.
fn transcript(ui: &Rc<ThreadUi>, overlay: &OverlayController, inline_draft: bool) -> Stack {
    let listen = merged([overlay.listenable(), ui.draft.flags()]);
    let (ui, overlay) = (ui.clone(), overlay.clone());
    let live = ListenableBuilder::new(listen, move |_, _| {
        let blossom = ui.composer.text().is_empty()
            && !ui.draft.shell()
            && overlay.value() == Overlay::None
            && ui.draft.search_state().is_none();
        Transcript::live((*ui).clone(), inline_draft, blossom).into()
    });
    Stack::new()
        .fit(StackFit::Passthrough)
        .alignment(Alignment::CENTER)
        .child(live)
}

/// `keys` bound to their intents over `child`; a key two sources name goes to the first.
fn layer(keys: Vec<(KeyPress, AnyIntent)>, child: AnyWidget) -> AnyWidget {
    let mut seen = Vec::new();
    let mut bound = Vec::new();
    for (key, intent) in keys {
        let combo = KeyCombo::of(key);
        if !seen.contains(&combo) {
            seen.push(combo);
            bound.push((combo, intent));
        }
    }
    Shortcuts::combos(bound, child)
        .debug_label("session-page")
        .into()
}

/// The page's own keys: the fixed keys and the chat's key actions, but those a workspace pane
/// claims.
fn page_keys(keymap: &Keymap, workspace: bool) -> Vec<(KeyPress, AnyIntent)> {
    let mut keys = keys::fixed_keys(keymap, workspace);
    keys.extend(keys::chat_keys(keymap));
    keys.retain(|(key, _)| !(workspace && side_pane::claims_key(keymap, key)));
    keys
}

/// The footer's entries are these bindings' hints: every key it shows is bound here.
fn hints(cx: &mut Cx<'_, St>, keymap: &Keymap, child: AnyWidget) -> AnyWidget {
    let pages = crate::l10n::strings::of(cx).pages;
    let bind = |id, intent: AnyIntent| crate::keymap::bindings(keymap, id, &intent);
    // Shift+Left is the edit-queued key before it is Left's agents (the chat's own keys first)
    let mut named = bind(CHAT_EDIT_QUEUED_MESSAGE, AnyIntent::new(EditQueuedIntent));
    named.push(("left".to_string(), AnyIntent::new(AgentsIntent)));
    named.push((
        pages.key_shortcuts.to_string(),
        AnyIntent::new(ShortcutsIntent),
    ));
    let lower = AnyIntent::new(ReasoningIntent(Direction::Lower));
    named.extend(bind(CHAT_DECREASE_REASONING_EFFORT, lower));
    let higher = AnyIntent::new(ReasoningIntent(Direction::Raise));
    named.extend(bind(CHAT_INCREASE_REASONING_EFFORT, higher));
    Shortcuts::new(crate::keymap::first_of_each(named), child)
        .hints([
            ("left", pages.hint_agents),
            (pages.key_shortcuts, pages.hint_shortcuts),
        ])
        .into()
}
