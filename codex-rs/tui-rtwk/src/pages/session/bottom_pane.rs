//! The bottom pane under the transcript (tree §1): a Column of leaves, each a widget that selects
//! what it draws. The overlay (`?`, `/presets`), the status row, the question summary, the backend
//! control, the banners, the gap above the composer, the composer's slot and the footer line stand
//! side by side; one leaf, [`Body`], listens to the overlay and the editor only to choose the
//! column's shape. Around them: the page's Stack ([`page`]: transcript, chord guide, blank sheet,
//! the pet) and the terminal title.

use std::rc::Rc;

use rtwk::animation::SpinnerFrames;
use rtwk::binding::{AppBinding, ScreenMode, TerminalTitle};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Flexible, MainAxisSize, Row, SizedBox,
};
use rtwk::provider::{read, select};
use rtwk::style::Span;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_protocol::account::PlanType;
use codex_tui_core::app::{BackendLabel, ConnectionState, RequestQueue, Session, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{BackendId, ThreadId};
use codex_tui_core::screens::pets::Motion;
use codex_tui_core::screens::startup::Action;
use codex_tui_core::screens::status::{Account, Figure};
use codex_tui_core::screens::{ScreenStates, chat};
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::l10n::strings as l10n;
use crate::pages::session::activity::Run;
use crate::pages::session::backtrack::EditWatch;
use crate::pages::session::banners::{
    BackendBanners, NoticeLine, ReserveSelector, reserve_visible,
};
use crate::pages::session::composer::edit_keys::agents_key_available;
use crate::pages::session::footer::StatusRows;
use crate::pages::session::hook_reveal::StatusRow;
use crate::pages::session::live::limits;
use crate::pages::session::slice::{self, Drawn};
use crate::pages::session::status::QuestionSummary;
use crate::pages::session::status_surfaces::{
    self, StatusContext, TitleInputs, line_interests, raise,
};
use crate::pages::session::strings as chat_strings;
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi, merged};
use crate::pages::session::transcript::TranscriptModes;
use crate::pages::session::{transcript, window_title};
use crate::sheets::approvals::PendingThreadsBanner;
use crate::sheets::dialogs::{Panel, ShortcutView, shortcut_panel};
use crate::sheets::pets::ambient;
use crate::sheets::select::hud;
use crate::widgets::status_line::{SEPARATOR, status_spans, thread_color};

mod page;

pub(in crate::pages::session) use page::OverlayPopups;
pub(super) use page::page;

use super::Presentation;
use super::composer_slot::{self, ComposerSlot, Stand, StandFooter};

/// A widget of one thread's pane: equal when it shows the same controllers.
macro_rules! leaf {
    ($name:ident, $($field:ident: $ty:ty),*) => {
        #[derive(Clone)]
        pub(super) struct $name {
            pub ui: Rc<ThreadUi>,
            $(pub $field: $ty,)*
        }
        impl PartialEq for $name {
            fn eq(&self, other: &$name) -> bool {
                Rc::ptr_eq(&self.ui, &other.ui) $(&& self.$field == other.$field)*
            }
        }
        impl_widget!(stateless eq $name);
    };
}

// ------------------------------------------------------------------------------- the pane --

leaf!(BottomPane, presentation: Presentation);

impl StatelessWidget for BottomPane {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let content = Content {
            ui: self.ui.clone(),
            presentation: self.presentation,
        };
        let pane = if self.presentation.focused() {
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(content)
                .child(PageTitle {
                    ui: self.ui.clone(),
                })
                .into()
        } else {
            AnyWidget::from(content)
        };
        // the one owner of the effort ignition: the status line, the composer's aura and its
        // prompt are played by its clock
        crate::pages::session::footer::Effort::over(cx, pane).into()
    }
}

leaf!(Content, presentation: Presentation);

impl StatelessWidget for Content {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        // a Luna Reserve selector owns the pane: no composer, no footer, the draft waits
        let (id, model) = select::<ThreadModel, (ThreadId, Option<String>), _>(cx, |t| {
            (t.id().clone(), t.screen_slots().chat.model.clone())
        });
        let (owner, status_model) =
            select::<ScreenStates, (BackendId, Option<String>), _>(cx, move |s| {
                (s.agents.owner_of(id.as_str()), s.chat.status.model.clone())
            });
        let reserve = select::<SessionSlice, bool, _>(cx, move |session| {
            let active = model.as_deref().or(status_model.as_deref());
            reserve_visible(session, owner, active)
        });
        let ui = &self.ui;
        let column = || {
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
        };
        if reserve {
            return column().child(ReserveSelector).into();
        }
        if !self.presentation.focused() {
            let slot = ComposerSlot {
                ui: ui.clone(),
                presentation: self.presentation,
            };
            return column()
                .child(StatusRow)
                .child(
                    BoxWidget::new()
                        .padding(EdgeInsets::only(0, 1, 1, 1))
                        .child(slot),
                )
                .child(SizedBox::new(None, Some(1), None))
                .into();
        }
        let body = Body {
            ui: ui.clone(),
            presentation: self.presentation,
        };
        let guarded =
            crate::pages::session::footer::safety::slot(ui, ui.composer.node.clone(), body.into());
        column().child(guarded).into()
    }
}

leaf!(Body, presentation: Presentation);

/// The column's shape. The rows above the composer yield room to it, except while an overlay,
/// the editor of the questions or a notice owns the pane.
impl StatelessWidget for Body {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (ui, presentation) = (self.ui.clone(), self.presentation);
        // the overlay and the questions' editor choose the shape
        let listen = merged([OverlayController::listen(cx), ui.questions.listenable()]);
        ListenableBuilder::new(listen, move |cx, _| {
            let stand = Stand::of(cx, &ui, true);
            let owned =
                OverlayController::of(cx).value() != Overlay::None || stand == Stand::Questions;
            let column = || {
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .overflow_intended(true)
            };
            let top = column()
                .child(BottomOverlay {
                    ui: ui.clone(),
                    show: OverlaySlot::Presets,
                })
                .child(StatusRow)
                .child(QuestionNotice { ui: ui.clone() })
                .child(NoticeLine)
                .child(EditWatch)
                .child(BottomOverlay {
                    ui: ui.clone(),
                    show: OverlaySlot::Shortcuts,
                })
                .child(BackendControl { ui: ui.clone() })
                .child(PendingThreadsBanner);
            let slot = ComposerSlot {
                ui: ui.clone(),
                presentation,
            };
            let line = BottomLine {
                ui: ui.clone(),
                presentation,
            };
            if matches!(stand, Stand::Fork | Stand::Lock | Stand::ReadOnly) {
                return top
                    .child(Flexible::new(1, BackendBanners))
                    .child(slot)
                    .child(line)
                    .into();
            }
            let room = column()
                .child(Flexible::new(1, BackendBanners))
                .child(ComposerGap { ui: ui.clone() });
            let top = top.child(Flexible::new(1, room));
            if owned {
                top.child(slot).child(line).into()
            } else {
                column()
                    .child(Flexible::new(1, top))
                    .child(slot)
                    .child(line)
                    .into()
            }
        })
        .into()
    }
}

// ------------------------------------------------------------------------------- the leaves --

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OverlaySlot {
    Presets,
    Shortcuts,
}

leaf!(BottomOverlay, show: OverlaySlot);

/// The `/presets` menu over the pane, or the shortcut panel over the composer.
impl StatelessWidget for BottomOverlay {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (ui, show) = (self.ui.clone(), self.show);
        // the panel over the composer gives way to a history search
        let draft = (show == OverlaySlot::Shortcuts).then(|| ui.draft_flags());
        let listen = Rc::new(<dyn Listenable>::merge([
            Some(OverlayController::listen(cx)),
            draft,
        ]));
        ListenableBuilder::new(listen, move |cx, _| {
            let current = OverlayController::of(cx).value();
            match (show, current) {
                (OverlaySlot::Presets, Overlay::Presets) => hud::view(cx),
                (OverlaySlot::Shortcuts, Overlay::Shortcuts(view))
                    if !ui.composer.history.searching() =>
                {
                    shortcuts(cx, &ui, view)
                }
                _ => SizedBox::shrink().into(),
            }
        })
        .into()
    }
}

fn shortcuts<S: 'static>(cx: &mut Cx<'_, S>, ui: &ThreadUi, view: ShortcutView) -> AnyWidget {
    use codex_tui_core::screens::backtrack::Targets;
    let (running, has_targets) = select::<ThreadModel, (bool, bool), _>(cx, |t| {
        (t.task_running(), Targets::of(t.transcript(), t.can_load_history()).count > 0)
    });
    let starting = select::<SessionSlice, bool, _>(cx, |s| s.status == Session::Starting);
    let keymap = crate::keymap::keymap(cx);
    let inline = AppBinding::maybe_of(cx).is_some_and(|b| b.mode() == ScreenMode::Inline);
    // `set_esc_backtrack_hint`: the primed backtrack with a prompt to edit
    let panel = Panel {
        running,
        // the empty prompt's `←` opens the agents page: the panel names it as the footer does
        agents: !starting && agents_key_available(&ui.composer, &keymap),
        queue: starting,
        esc_primed: ui.modes.primed() && has_targets,
        // the terminal's keyboard protocol is not a fact a widget can read yet
        enhanced: false,
        modes: false,
        voice: false,
        is_wsl: crate::services::clipboard::is_wsl_session(),
        view,
        leave_room: !inline,
        overrides: &[],
    };
    let panel = panel.with_flags(cx);
    shortcut_panel(cx, panel).0
}

leaf!(QuestionNotice,);

/// `  ? N questions`: the questions that wait while the editor is closed.
impl StatelessWidget for QuestionNotice {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let ui = self.ui.clone();
        ListenableBuilder::new(Rc::new(ui.questions.listenable()), move |cx, _| {
            // the first thread takes the blank controllers over, and the page with them
            let id = select::<ThreadModel, ThreadId, _>(cx, |t| t.id().clone());
            let count = composer_slot::asking(cx, &id);
            if count == 0 || Stand::of(cx, &ui, true) == Stand::Questions {
                return SizedBox::shrink().into();
            }
            QuestionSummary {
                count,
                countdown: composer_slot::countdown(cx, &id),
            }
            .into()
        })
        .into()
    }
}

leaf!(BackendControl,);

/// The backend that carries the empty conversation, and the key to the next one
/// (`visible_new_backend_control`); the overlays and a history search take its row.
impl StatelessWidget for BackendControl {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let ui = self.ui.clone();
        let listen = merged([OverlayController::listen(cx), ui.draft_flags()]);
        ListenableBuilder::new(listen, move |cx, _| {
            let (id, idle) = select::<ThreadModel, (ThreadId, bool), _>(cx, |t| {
                (
                    t.id().clone(),
                    t.transcript().is_empty()
                        && !t.is_running()
                        && t.queue().is_empty()
                        && t.last_submit().is_none(),
                )
            });
            let offer =
                select::<ScreenStates, Option<BackendLabel>, _>(cx, |s| s.agents.cycle_offer());
            let label = select::<SessionSlice, Option<BackendLabel>, _>(cx, move |s| {
                (idle && s.status == Session::Ready && s.active.as_ref() == Some(&id))
                    .then_some(offer)
                    .flatten()
            });
            let covered = OverlayController::of(cx).value() != Overlay::None
                || ui.composer.history.searching();
            let (words, tokens) = (chat_strings::of(cx), Tokens::of(cx));
            match label {
                Some(label) if !covered => Row::new()
                    .child(SizedBox::new(Some(2), None, None))
                    .child(Text::new(words.backend(label)))
                    .child(SizedBox::new(Some(2), None, None))
                    .child(Text::new(words.backend_key))
                    .child(Text::new(words.backend_cycle).style(tokens.dim()))
                    .into(),
                _ => SizedBox::shrink().into(),
            }
        })
        .into()
    }
}

leaf!(ComposerGap,);

/// The row above the composer (`composer_gap`): the follow control, the usage notice or the copy
/// feedback; the named session opening says what it does there instead. The editor's surface and
/// a popup above the draft take the row.
impl StatelessWidget for ComposerGap {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let ui = self.ui.clone();
        let (id, chat_model) = select::<ThreadModel, (ThreadId, Option<String>), _>(cx, |t| {
            (t.id().clone(), t.screen_slots().chat.model.clone())
        });
        let (words, tokens) = (chat_strings::of(cx), Tokens::of(cx));
        let (owner, status_model) =
            select::<ScreenStates, (BackendId, Option<String>), _>(cx, move |s| {
                (s.agents.owner_of(id.as_str()), s.chat.status.model.clone())
            });
        let (starting, launching, notice, reconnecting, session_failed) =
            select::<SessionSlice, _, _>(cx, move |s| {
                let model = chat_model.as_deref().or(status_model.as_deref());
                let reconnecting = s.connections.get(&owner) == Some(&ConnectionState::Reconnecting);
                let failed = matches!(s.status, Session::Failed(_));
                (s.status == Session::Starting, s.launching, limits::notice_of(s, owner, model), reconnecting, failed)
            });
        let gap = match (starting, launching) {
            (true, Some(Action::Resume)) => Text::new(words.resuming_session).style(tokens.dim()).into(),
            (true, Some(Action::Fork)) => Text::new(words.forking_session).style(tokens.dim()).into(),
            _ => {
                let notice = notice.map(AnyWidget::from);
                let run = select::<ThreadModel, Run, _>(cx, Run::of);
                // the reader's gap sets itself apart from a row above it with a blank row
                let above = !run.read_only
                    && (run.word_with(session_failed, reconnecting) != "Ready" || run.has_activity_rows());
                let area = read::<TranscriptModes, _>(cx).area.clone();
                transcript::follow::gap(cx, ui.follow.clone(), area, above, notice)
            }
        };
        let (mentions, slash) = (ui.composer.mentions.clone(), ui.composer.slash.clone());
        let listen = Rc::new(<dyn Listenable>::merge([
            Some(mentions.session().clone() as Rc<dyn Listenable>),
            Some(slash.shown().clone() as Rc<dyn Listenable>),
            Some(ui.questions.listenable()),
        ]));
        ListenableBuilder::new(listen, move |cx, _| {
            let editing = Stand::of(cx, &ui, true) == Stand::Questions;
            if editing || mentions.is_open() || slash.is_open() {
                SizedBox::shrink().into()
            } else {
                gap.clone()
            }
        })
        .into()
    }
}

leaf!(BottomLine, presentation: Presentation);

/// The status line over the footer where the composer stands; the footer alone where a notice or
/// the editor does, and while the session starts.
impl StatelessWidget for BottomLine {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let (ui, presentation) = (self.ui.clone(), self.presentation);
        ListenableBuilder::new(Rc::new(ui.questions.listenable()), move |cx, _| {
            let footer = AnyWidget::from(StandFooter {
                ui: ui.clone(),
                presentation,
            });
            let facts = select::<ScreenStates, _, _>(cx, |s| s.chat.status.clone());
            let starting = select::<SessionSlice, bool, _>(cx, |s| s.status == Session::Starting);
            let line = Stand::of(cx, &ui, true) == Stand::Composer && !starting;
            let pane = if line {
                AnyWidget::from(StatusRows {
                    spans: status_line(cx),
                    composer: ui.composer.text.clone(),
                    footer: Some(footer),
                })
            } else {
                footer
            };
            // a status line that names the credits or the cost wants them, shown or not
            match line_interests(&facts) {
                wanted if wanted.is_empty() => pane,
                wanted => raise(wanted, pane),
            }
        })
        .into()
    }
}

/// Narrow `ThreadModel` projection for [`surfaces`]: ignores streamed transcript/reasoning deltas.
#[derive(Clone)]
struct SurfaceThread {
    id: ThreadId,
    name: Option<String>,
    daybreak: bool,
    run: Run,
    usage_pending: bool,
    usage: codex_tui_core::screens::status::ThreadPart,
    chat: chat::ThreadPart,
}

impl PartialEq for SurfaceThread {
    fn eq(&self, o: &Self) -> bool {
        let (a, b) = (&self.chat, &o.chat);
        self.id == o.id && self.name == o.name && self.daybreak == o.daybreak
            && self.run.surface_eq(&o.run) && self.usage_pending == o.usage_pending
            && self.usage == o.usage && a.model == b.model && a.effort == b.effort
            && a.thread_reasoning() == b.thread_reasoning() && a.service_tier == b.service_tier
            && a.provider == b.provider && a.cwd == b.cwd && a.progress == b.progress
    }
}

/// What the status line and the title draw from: the thread, the session and the slices of the
/// screens, each taken here; `f` gets them as the status surfaces read them.
fn surfaces<S: 'static, R>(
    cx: &mut Cx<'_, S>,
    f: impl FnOnce(&StatusContext<'_>, &Drawn, &Run) -> R,
) -> R {
    let thread = select::<ThreadModel, SurfaceThread, _>(cx, |thread| {
        let slots = thread.screen_slots();
        SurfaceThread {
            id: thread.id().clone(),
            name: thread.name().map(str::to_owned),
            daybreak: codex_tui_core::features::daybreak_of(thread.view()).unwrap_or(false),
            run: Run::of(thread),
            usage_pending: chat::facts::usage_pending(slots),
            usage: slots.status.clone(),
            chat: slots.chat.clone(),
        }
    });
    let drawn = slice::drawn(cx, &thread.id);
    let owner = drawn.owner;
    let (reconnecting, session_failed, rate_limits) = select::<SessionSlice, _, _>(cx, move |s| {
        (
            s.connections.get(&owner) == Some(&ConnectionState::Reconnecting),
            matches!(s.status, Session::Failed(_)),
            s.rate_limits.get(&owner).cloned(),
        )
    });
    let id = thread.id.clone();
    let cost =
        select::<FeatureStates, Option<Figure>, _>(cx, move |f| f.thread_usage.figure_of(&id));
    let plan = select::<ScreenStates, Option<PlanType>, _>(cx, |s| match s.status.account {
        Some(Account::ChatGpt { plan, .. }) => plan,
        Some(Account::ApiKey) | None => None,
    });
    let strings = l10n::of(cx);
    let context = StatusContext {
        thread_id: (!thread.id.as_str().is_empty()).then_some(&thread.id),
        thread: Some(&thread.chat),
        name: thread.name.as_deref(),
        daybreak_enabled: !drawn.flags.side_conversation_active && thread.daybreak,
        usage: Some(&thread.usage),
        rate_limits: rate_limits.as_ref(),
        run_state: Some(thread.run.word_with(session_failed, reconnecting)),
        strings,
        catalog: &drawn.catalog,
        chat: &drawn.facts,
        raw_output: drawn.raw_output,
        usage_pending: thread.usage_pending,
        cost: cost.as_ref(),
        plan,
    };
    f(&context, &drawn, &thread.run)
}

/// The spans of the status line, with the viewed agent's name at its end.
fn status_line<S: 'static>(cx: &mut Cx<'_, S>) -> Vec<Span> {
    let tokens = Tokens::of(cx);
    let active = select::<SessionSlice, Option<ThreadId>, _>(cx, |s| s.active.clone());
    let color = thread_color(cx, active.as_ref().map(ThreadId::as_str));
    let agent = select::<ScreenStates, Option<String>, _>(cx, |s| s.chat.facts.agent_label.clone());
    let (mut spans, off) = surfaces(cx, |context, drawn, _| {
        let facts = &drawn.status;
        let items = context.items_for(facts);
        let spans = status_spans(items, facts.colors, &tokens, color, |id| {
            context.link_for(id)
        });
        (spans, facts.items.as_ref().is_some_and(Vec::is_empty))
    });
    if let Some(name) = agent.filter(|_| !off) {
        if !spans.is_empty() {
            spans.push(Span::styled(SEPARATOR, tokens.dim()));
        }
        spans.push(Span::styled(name, tokens.dim()));
    }
    spans
}

leaf!(PageTitle,);

/// The terminal's title: its spinner turns while the turn runs; a title that names the credits
/// or the cost wants them.
impl StatelessWidget for PageTitle {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let action_required = select::<RequestQueue, bool, _>(cx, |q| !q.entries.is_empty());
        let (title, waiting, facts) = surfaces(cx, |context, drawn, run| {
            let facts = drawn.status.clone();
            let busy = run.running() || run.compacting();
            let required = action_required.then_some(context.strings.chat.action_required);
            let inputs = TitleInputs {
                spinner: facts.animations && facts.progress_effect && busy,
                action_required: required,
            };
            (context.title(&facts, inputs), run.wait_only(), facts)
        });
        let shown: AnyWidget = if title.has_spinner() && !waiting {
            window_title::WindowTitle { title }.into()
        } else {
            let steady = SpinnerFrames::DOTS.frames.first().filter(|_| waiting);
            let text = title.text(steady.map(AsRef::as_ref));
            let named = facts
                .terminal_title
                .as_ref()
                .is_some_and(|items| !items.is_empty());
            if text.is_empty() && !named {
                return SizedBox::shrink().into();
            }
            TerminalTitle::new(text, window_title::empty()).into()
        };
        match status_surfaces::title_interests(&facts) {
            wanted if wanted.is_empty() => shown,
            wanted => raise(wanted, shown),
        }
    }
}

/// The pet over the page: what the thread does, hidden behind the overlays and the editor.
#[derive(Clone)]
pub(super) struct AmbientPet {
    ui: Rc<ThreadUi>,
    presentation: Presentation,
    child: AnyWidget,
}

impl PartialEq for AmbientPet {
    fn eq(&self, other: &AmbientPet) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.presentation == other.presentation
            && self.child == other.child
    }
}

impl_widget!(stateless eq AmbientPet);

impl StatelessWidget for AmbientPet {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (ui, presentation, child) = (self.ui.clone(), self.presentation, self.child.clone());
        let listen = ui.stand_listenable(cx);
        ListenableBuilder::new(listen, move |cx, _| {
            let (thread, running, thread_failed) = select::<ThreadModel, _, _>(cx, |t| {
                (t.id().clone(), t.is_running(), t.last_error().is_some() || t.screen_slots().chat.error.is_some())
            });
            let asking = composer_slot::asking(cx, &thread);
            let session_failed = select::<SessionSlice, bool, _>(cx, |s| matches!(s.status, Session::Failed(_)));
            let motion = match () {
                () if asking > 0 => Motion::Waiting,
                () if running => Motion::Running,
                () if session_failed || thread_failed => Motion::Failed,
                () => Motion::Idle,
            };
            let hidden = OverlayController::of(cx).value() != Overlay::None
                || !presentation.focused()
                || ui.composer.history.searching()
                || composer_slot::editing(&ui, asking);
            let pet = ambient::Pet {
                thread,
                motion,
                hidden,
                ui: ui.clone(),
            };
            ambient::cover(pet, child.clone())
        })
        .into()
    }
}
