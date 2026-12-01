//! The session page (tree §0, §1): the transcript over the bottom pane, assembled from widgets
//! that read what they show themselves. Its keys are rtwk's Shortcuts and Actions: the page binds
//! its keys (and the leader chords) to intents (`intents.rs`, the tables in `chat_keys.rs`); the
//! composer's layers raise the keys they take before the field as intents too; one `Action` per
//! intent does it (`page_actions.rs`, `chat_keys.rs`) while it is enabled. What the page owns is
//! the banner controller and the overlay (`?`, `/presets`); the controllers of the reader's modes
//! (`TranscriptModes`, the thread's) are given to the tree below by Providers, and the one-shots of the model it
//! carries out (`Listener`). One `PlanScope` stands above the transcript and the composer's mode
//! layers; the reader's verbs are `ModeActions` (`reading.rs`) below it.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::foundation::{ChangeNotifier, Listening};
use rtwk::layout::{Stack, StackFit};
use rtwk::provider::{ChangeNotifierProvider, Provider, read};
use rtwk::{AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::SessionSlice;
use codex_tui_core::commands::Target;

use crate::pages::session::composer::edges;
use crate::pages::session::thread_ui::{OverlayController, ThreadUi};
use crate::widgets::directives::{Edge, Listener};

use super::banners::BannerController;
use super::bottom_pane::{self, BottomPane};
use super::chat_keys as keys;
use super::intents::*;
use super::page_actions as act;
use super::reading::{ModeActions, ReaderBody};
use super::transcript_slot::{plan_scope, transcript};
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
    /// element with its own overlay, banner controller and listener. The first thread takes over
    /// the blank controllers (`ThreadUiMap::ensure`), and its page the blank's: a help open over
    /// the start stays open.
    pub fn scoped(self) -> AnyWidget {
        let ui = Rc::as_ptr(&self.ui) as usize;
        AnyWidget::from(self).with_key(Key::value(ui))
    }
}

/// What the page keeps: the banner controller, the overlay and the thread's controllers (the
/// reader's modes among them, Providers below it),
/// the controllers the actions' callbacks use (an rtwk callback sees its state, not its widget),
/// and the handler of the model's one-shots, made once.
pub struct SessionPageScope {
    pub(super) banner: Rc<BannerController>,
    pub(super) overlay: OverlayController,
    pub(super) ui: Rc<ThreadUi>,
    edges: Option<Handler<Edge>>,
    /// One-shot bridge for `live::plan_mode::ask`'s copy callback (`pick_plan` / `PlanRoute` in
    /// `sheets/select/generic.rs` is outside `sp-l-page`'s area and takes a plain `FocusOnKeyEventCallback`).
    plan_copy: Rc<ChangeNotifier>,
    plan_copy_listening: Option<Listening>,
}

pub(super) type St = SessionPageScope;

impl StatefulWidget for SessionPage {
    type State = SessionPageScope;

    fn create_state(&self) -> SessionPageScope {
        SessionPageScope {
            banner: BannerController::new(),
            overlay: OverlayController::default(),
            ui: self.ui.clone(),
            edges: None,
            plan_copy: Rc::new(ChangeNotifier::new()),
            plan_copy_listening: None,
        }
    }
}

impl State for SessionPageScope {
    type Widget = SessionPage;
    type Msg = ();

    fn init_state(&mut self, _: &SessionPage, cx: &mut Cx<'_, Self>) {
        self.plan_copy_listening = Some(Listening::new(cx, self.plan_copy.clone(), ()));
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
                Edge::Draft(message) => edges::draft(&s.ui, &message),
                Edge::Ready => edges::ready(&s.ui, cx),
            }
            Rebuild::No
        }));
    }

    fn did_update_widget(&mut self, old: &SessionPage, w: &SessionPage, cx: &mut Cx<'_, Self>) {
        if w.presentation.focused() && !old.presentation.focused() && !side_pane::tabs_focused(cx) {
            w.ui.composer.node.request_focus();
        }
    }

    fn update(&mut self, (): (), _: &SessionPage, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.plan_copy_listening {
            listening.handled();
        }
        act::selection(&self.ui.reader, cx, Held::Copy);
        Rebuild::No
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.plan_copy_listening.take() {
            listening.cancel();
        }
        self.plan_copy.dispose();
        self.banner.dispose();
        // the page leaves: the reader's mode with it
        self.ui.modes.close();
        self.ui.reader.leave();
    }

    fn build(&self, w: &SessionPage, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let ui = &w.ui;
        let keymap = crate::keymap::keymap(cx);
        let workspace = !matches!(w.presentation, Presentation::Solo | Presentation::Reader);
        let pane: AnyWidget = if w.presentation == Presentation::Reader {
            ReaderBody { ui: ui.clone() }.into()
        } else {
            BottomPane {
                ui: ui.clone(),
                presentation: w.presentation,
            }
            .into()
        };
        let inline = AppBinding::maybe_of(cx).is_some_and(|b| b.mode() == ScreenMode::Inline);
        let inline_draft =
            inline && super::transcript_header::startup_draft(&read::<SessionSlice, _>(cx));
        let transcript = transcript(ui, &self.ui.reader, &self.overlay, inline_draft);
        let page = bottom_pane::page(transcript, pane, inline_draft, ui, w.presentation);
        let page: AnyWidget = super::leader::layer(&keymap, workspace, page.into());
        let page = keys::overriding_layer(keys::overriding_keys(&keymap), page);
        let page = keys::page_layer(
            keys::page_keys(&keymap, workspace, w.presentation == Presentation::Reader),
            page,
        );
        let page = keys::hints(cx, &keymap, page);
        let page = ModeActions {
            ui: ui.clone(),
            child: page,
        };
        let page = plan_scope(ui, page.into());
        let page = self.actions(cx, w, page);
        let mut stack = Stack::new().fit(StackFit::Passthrough).child(page);
        if let Some(on_edge) = self.edges.clone() {
            stack = stack.child(Listener { on_edge });
        }
        let page = stack;
        let modes = Provider::value(self.ui.reader.clone())
            .update_should_notify(|_, _| false)
            .child(page);
        // the prompt browsing marks: the rows of prompts read it (`RowView`)
        let browsing = Provider::value(self.ui.modes.clone())
            .update_should_notify(|_, _| false)
            .child(modes);
        let overlay = Provider::value(self.overlay.clone()).child(browsing);
        ChangeNotifierProvider::value(self.banner.clone())
            .child(overlay)
            .into()
    }
}

impl SessionPageScope {
    /// The prompt "Implement this plan?": a selection the reader holds is copied by its keys.
    fn plan_prompt(&self, cx: &mut Cx<'_, Self>) {
        let copy = self.plan_copy.clone();
        let area = self.ui.reader.area.clone();
        crate::pages::session::live::plan_mode::ask(cx, move || {
            let held = area.has_selection();
            if held {
                copy.notify_listeners();
            }
            held
        });
    }
}
