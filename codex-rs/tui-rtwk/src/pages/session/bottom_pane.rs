//! The page's view parts (tree §1, §4): what one build reads (`Frame`), the bottom pane under
//! the transcript (`bottom_pane_renderable`: status, banners, the backend control, the composer's
//! place and the footer, or the Luna Reserve selector), the terminal title, the page's column with
//! the blank sheet of a window too small to draw, and the pet. Plain functions of what the page
//! hands them: none keeps state.

use std::rc::Rc;

use rtwk::animation::SpinnerFrames;
use rtwk::binding::{AppBinding, ScreenMode, TerminalTitle};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::IgnorePointer;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, Flexible, MainAxisSize, Row,
    SizedBox, Stack, StackFit,
};
use rtwk::provider::{read, select, watch};
use rtwk::style::{Span, Style};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_protocol::account::PlanType;
use codex_tui_core::app::{ConnectionState, RequestQueue, Session, SessionSlice};
use codex_tui_core::commands::{CommandFlags, ServiceTierCommand};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::kit::history::SearchStatus;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat;
use codex_tui_core::screens::pets::Motion;
use codex_tui_core::screens::startup::Action;
use codex_tui_core::screens::status::{Account, Figure};
use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::daybreak::Row as DaybreakRow;
use codex_tui_core::threads::hooks::RunningHook;

use crate::app::theme::Tokens;
use crate::l10n::strings::{self as l10n, Shared};
use crate::pages::session::activity::{Run, StatusSlot};
use crate::pages::session::backtrack::EditWatch;
use crate::pages::session::banners::{
    BackendBanners, BannerGate, NoticeLine, ReserveSelector, reserve_of,
};
use crate::pages::session::composer::box_widget::ComposerBox;
use crate::pages::session::composer::chord_guide::ChordReveal;
use crate::pages::session::composer::images;
use crate::pages::session::footer::StatusRows;
use crate::pages::session::live::{limits, provider_error};
use crate::pages::session::popup;
use crate::pages::session::slice::{self, Drawn};
use crate::pages::session::status::QuestionSummary;
use crate::pages::session::status_surfaces::{
    self, StatusContext, TitleInputs, line_interests, raise,
};
use crate::pages::session::strings::{self as chat_strings, Strings};
use crate::pages::session::transcript;
use crate::pages::session::window_title;
use crate::sheets::approvals::PendingThreadsBanner;
use crate::sheets::dialogs::{Panel, shortcut_panel};
use crate::sheets::pets::ambient;
use crate::sheets::select::hud;
use crate::widgets::status_line::{SEPARATOR, status_spans, thread_color};
use crate::widgets::thread_ui::ThreadUi;

use super::Presentation;
use super::composer_slot;
use crate::widgets::thread_ui::Overlay;
use rtwk::provider::Provider;

/// The values of one build: what the sections draw from.
pub(super) struct Frame {
    pub tokens: Tokens,
    pub thread: Rc<ThreadModel>,
    pub session: Rc<SessionSlice>,
    pub strings: &'static Shared,
    pub chat_strings: &'static Strings,
    pub drawn: Drawn,
    /// Reverse history search (Ctrl+R): its query and where it stands.
    pub searching: Option<(String, SearchStatus)>,
    pub run: Run,
    pub reconnecting: bool,
    /// The server refused the chat for its model provider: a notice stands where the composer
    /// was, and the keys are the notice's.
    pub provider: Option<provider_error::Lock>,
    /// What the backend estimates the thread cost (`estimated_thread_usage`).
    pub cost: Option<Figure>,
    /// The plan of the account the server is signed in to.
    pub plan: Option<PlanType>,
    /// What the `/daybreak` entry offers the thread (none: no entry), for the sparkle.
    pub daybreak: Option<DaybreakRow>,
}

impl Frame {
    pub(super) fn of<S: 'static>(ui: &ThreadUi, presentation: Presentation, cx: &mut Cx<'_, S>) -> Frame {
        let hook = None;
        let tokens = Tokens::of(cx);
        let thread = read::<ThreadModel, _>(cx);
        let session = watch::<SessionSlice, _>(cx);
        let strings = l10n::of(cx);
        // what the page's shape follows (each build selects anew)
        thread_shape(cx);
        let mut drawn = slice::drawn(cx, thread.id());
        if !presentation.focused() {
            let id = thread.id().clone();
            drawn.flags.side_conversation_active =
                select::<FeatureStates, _, _>(cx, move |features| features.side.is_side(&id));
            drawn.facts.side = None;
        }
        let searching = ui.draft.search_state();
        let run = Run::of(&thread)
            .asking(super::composer_slot::asking(cx, thread.id()))
            .hooked(hook);
        let reconnecting =
            session.connections.get(&drawn.owner) == Some(&ConnectionState::Reconnecting);
        let chat_strings = chat_strings::of(cx);
        let provider = thread
            .provider_error()
            .and_then(|error| provider_error::Lock::of(&serde_json::to_value(error).ok()?));
        let id = thread.id().clone();
        let cost = select::<FeatureStates, Option<Figure>, _>(cx, move |features| {
            features.thread_usage.figure_of(&id)
        });
        let plan =
            select::<ScreenStates, Option<PlanType>, _>(cx, |states| match states.status.account {
                Some(Account::ChatGpt { plan, .. }) => plan,
                Some(Account::ApiKey) | None => None,
            });
        let daybreak = popup::daybreak_row(cx, &thread);
        Frame {
            tokens,
            thread,
            session,
            strings,
            chat_strings,
            drawn,
            searching,
            run,
            reconnecting,
            provider,
            cost,
            plan,
            daybreak,
        }
    }

    /// The status line's and the terminal title's inputs.
    pub(super) fn context(&self) -> StatusContext<'_> {
        let slots = self.thread.screen_slots();
        StatusContext {
            thread_id: (!self.thread.id().as_str().is_empty()).then(|| self.thread.id()),
            thread: Some(&slots.chat),
            name: self.thread.name(),
            daybreak_enabled: !self.drawn.flags.side_conversation_active
                && codex_tui_core::features::daybreak_of(self.thread.view()).unwrap_or(false),
            usage: Some(&slots.status),
            rate_limits: self.session.rate_limits.get(&self.drawn.owner),
            run_state: Some(self.run.word(&self.session, self.reconnecting)),
            strings: self.strings,
            catalog: &self.drawn.catalog,
            chat: &self.drawn.facts,
            raw_output: self.drawn.raw_output,
            usage_pending: chat::facts::usage_pending(slots),
            cost: self.cost.as_ref(),
            plan: self.plan,
        }
    }
}

impl Frame {
    /// What the sparkle needs to tell a command being typed from a message: the gates of the
    /// slash commands and the tiers the model adds. The page hands them to the widget; the
    /// widget's `State` tells its controller when they change.
    pub(super) fn commands(&self) -> (CommandFlags, Vec<ServiceTierCommand>) {
        let drawn = &self.drawn;
        let tiers = chat::facts::tier_commands(
            &drawn.status,
            self.thread.screen_slots().chat.model.as_deref(),
            &drawn.catalog,
            &drawn.tiers,
        );
        let mut flags = drawn.flags;
        flags.service_tier_commands_enabled = !tiers.is_empty();
        flags.daybreak_command_description = self.daybreak.map(crate::features::daybreak_row);
        (flags, tiers)
    }
}

/// The parts of the thread the page's shape follows: a change of one rebuilds it.
fn thread_shape<S: 'static>(cx: &mut Cx<'_, S>) {
    select::<ThreadModel, _, _>(cx, |thread| {
        (
            (thread.id().clone(), thread.name().map(str::to_owned)),
            thread.turn().clone(),
            thread.can_interrupt(),
            codex_tui_core::threads::composer::composer_state(thread, false),
            thread.transcript().is_empty(),
            thread.queue().len(),
            thread.pending_steers().len(),
            thread.rejected_steers().len(),
            thread.last_error().cloned(),
            thread.screen_slots().chat.clone(),
            thread.screen_slots().status.clone(),
            codex_tui_core::features::daybreak_of(thread.view()),
        )
    });
}

/// The hook runs under way (the page follows them, not the rest of the thread).
pub(super) fn running_hooks<S: 'static>(cx: &mut Cx<'_, S>) -> Vec<RunningHook> {
    select::<ThreadModel, Vec<RunningHook>, _>(cx, |thread| thread.running_hooks().to_vec())
}

fn body<S: 'static>(p: &BottomPane, cx: &mut Cx<'_, S>, frame: &Frame) -> Column {
    let overlay = p.ui.overlay.value();
    let (shortcuts, menu_open) = (overlay == Overlay::Shortcuts, overlay == Overlay::Presets);
    let gate = Provider::<BannerGate>::maybe_of(cx, false).map(|g| (*g).clone()).unwrap_or_else(BannerGate::new);
    let slot = composer_slot::Slot::of(cx, &p.ui, p.presentation, &frame.thread, &frame.drawn);
    let (tokens, thread, session) = (&frame.tokens, &frame.thread, &frame.session);
    let (run, facts, searching) = (&frame.run, &frame.drawn.status, &frame.searching);
    let running = run.running();
    let startup = super::transcript_header::startup_draft(session);
    // the empty prompt's `←` opens the agents page: the overlay names it as the footer does
    let agents = !startup
        && crate::pages::session::composer::vim::agents_key_available(
            &p.ui.draft,
            &crate::keymap::keymap(cx),
        );
    // `set_esc_backtrack_hint`: the primed backtrack with a prompt to edit; `queue_submissions`:
    // the startup draft is queued until the session is configured
    let esc_primed = p.ui.modes.primed()
        && codex_tui_core::screens::backtrack::Targets::of(
            thread.transcript(),
            thread.can_load_history(),
        )
        .count
            > 0;
    let overlay = Panel {
        running,
        agents,
        queue: startup,
        esc_primed,
        // the terminal's keyboard protocol is not a fact a widget can read yet: Shift+Enter is
        // never named here
        enhanced: false,
        modes: false,
        voice: false,
    }
    .with_flags(cx);
    let (panel, _) = shortcut_panel(cx, overlay);
    let chat_strings = frame.chat_strings;
    let composer_slot::Slot {
        composer,
        footer,
        placeholder,
        editing,
    } = slot;
    if !p.presentation.focused() {
        return Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Min)
            .child(StatusRow)
            .child(
                BoxWidget::new()
                    .padding(EdgeInsets::only(0, 1, 1, 1))
                    .child(composer),
            )
            .child(SizedBox::new(None, Some(1), None));
    }
    // Whether `StatusSlot` shows a row: the reader's gap then sets itself
    // apart from it with a blank row.
    let status_above = !run.read_only
        && (run.word(session, frame.reconnecting) != "Ready"
            || run.has_activity_rows()
            || (matches!(session.status, Session::Starting) && !startup));
    // The reader's gap above the composer is a flexible row, the first thing a short window clips.
    // The menu of `/presets` stands over the whole pane (`above_composer`); where it is closed a
    // blank child keeps the others' places, so their state is not lost.
    let menu = menu_open;
    let mut body = Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .main_axis_size(MainAxisSize::Min)
        .overflow_intended(true)
        .child(if menu {
            hud::view(cx)
        } else {
            SizedBox::shrink().into()
        })
        .child(StatusRow)
        // `  ? N questions`: the questions that wait while the editor is closed
        .child(if run.asking > 0 && !editing {
            AnyWidget::from(QuestionSummary {
                count: run.asking,
                countdown: super::composer_slot::countdown(cx, thread.id()),
            })
        } else {
            SizedBox::shrink().into()
        })
        .child(NoticeLine)
        .child(EditWatch);
    if shortcuts && searching.is_none() {
        body = body.child(panel);
    }
    let context = frame.context();
    let thread_color = thread_color(
        cx,
        session
            .active
            .as_ref()
            .map(codex_tui_core::ids::ThreadId::as_str),
    );
    let mut line = status_spans(
        context.items_for(facts),
        facts.colors,
        tokens,
        thread_color,
        |id| context.link_for(id),
    );
    // the viewed agent joins the status line (`passive_footer_status_line`); with the line
    // off, the footer's hints carry it (`Kind::AgentName`)
    if facts.items.as_ref().is_none_or(|items| !items.is_empty())
        && let Some(label) = select::<ScreenStates, Option<String>, _>(cx, |states| {
            states.chat.facts.agent_label.clone()
        })
    {
        if !line.is_empty() {
            line.push(Span::styled(SEPARATOR, tokens.dim()));
        }
        line.push(Span::styled(label, tokens.dim()));
    }
    // The backend control above the composer (`rendering.rs`,
    // `visible_new_backend_control`): the displayed backend, and the key.
    let control = session
        .cycle_label(thread, frame.drawn.offer)
        .filter(|_| searching.is_none() && !shortcuts && !menu);
    if let Some(label) = control {
        body = body.child(
            Row::new()
                .child(SizedBox::new(Some(2), None, None))
                .child(Text::new(chat_strings.backend(label)))
                .child(SizedBox::new(Some(2), None, None))
                .child(Text::new(chat_strings.backend_key))
                .child(Text::new(chat_strings.backend_cycle).style(tokens.dim())),
        );
    }
    // the threads that wait for an approval, right above the composer (`bottom_pane`)
    let body = body.child(PendingThreadsBanner);
    let banners = BackendBanners {
        gate: gate.clone(),
        dismissed: gate.dismissed.get(),
    };
    let mut body = if thread.read_only() || frame.provider.is_some() {
        body.child(Flexible::new(1, banners)).child(composer)
    } else {
        // the row the reader's control takes (`composer_gap`); a popup
        // above the draft takes the rows before it does
        let gap = {
            // the usage notice takes the row while the reader is at the end (`composer_hint`)
            let model = thread.screen_slots().chat.model.as_deref().or(frame
                .drawn
                .status
                .model
                .as_deref());
            let notice = limits::notice_of(session, frame.drawn.owner, model).map(AnyWidget::from);
            let gap = match (startup, session.launching) {
                // the named session opening: its line stands in the reader's gap
                (true, Some(action)) => Text::new(match action {
                    Action::Resume => chat_strings.resuming_session,
                    Action::Fork => chat_strings.forking_session,
                })
                .style(tokens.dim())
                .into(),
                _ => transcript::follow::gap(
                    cx,
                    p.ui.follow.clone(),
                    p.ui.selection.clone(),
                    status_above,
                    notice,
                ),
            };
            let mentions = p.ui.draft.mentions();
            let slash = p.ui.draft.slash();
            let listenable = Rc::new(<dyn Listenable>::merge([
                Some(mentions.listenable() as Rc<dyn Listenable>),
                Some(slash.listenable() as Rc<dyn Listenable>),
            ]));
            ListenableBuilder::new(listenable, move |_, _| {
                // the editor's own surface leaves the blank row (`menu_surface_inset`)
                if editing || mentions.is_open() || slash.is_open() {
                    SizedBox::shrink().into()
                } else {
                    gap.clone()
                }
            })
        };
        // The composer keeps its rows. The banner uses whatever the reader's
        // one- or two-row control has left, without splitting it in fixed shares.
        let upper = body.child(Flexible::new(
            1,
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .overflow_intended(true)
                .child(Flexible::new(1, banners))
                .child(gap),
        ));
        let body = if editing || menu || shortcuts {
            // The question editor and the panels own the bottom pane's layout.
            upper
        } else {
            // While the chat is accepting input, status and notices yield to the draft and footer.
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .overflow_intended(true)
                .child(Flexible::new(1, upper))
        };
        // the editor of the model's questions stands in the composer's place
        if editing {
            body.child(composer)
        } else {
            let (flags, tiers) = frame.commands();
            body.child(
                ComposerBox {
                    ui: p.ui.clone(),
                    focus: p.ui.composer_node.clone(),
                    flags,
                    tiers,
                    shell: p.ui.draft.shell(),
                    eligible: thread.screen_slots().chat.sparkle_eligible(facts),
                    // the footer's overlay and search row, and a turn that runs,
                    // take the stage (`render_sparkle_at`)
                    hidden: shortcuts || running || searching.is_some(),
                    placeholder,
                    passive: !p.presentation.focused(),
                    composer,
                }
                .slot(),
            )
        }
    };
    // a status line that names the credits or the cost wants them, whether or not it shows them
    // yet (`thread_usage_selected`): without a figure the line is empty
    let wanted = line_interests(facts);
    let pane = if !startup && !thread.read_only() && frame.provider.is_none() && !editing {
        AnyWidget::from(StatusRows {
            spans: line,
            composer: p.ui.composer.clone(),
            footer: Some(footer),
        })
    } else {
        footer
    };
    body = if wanted.is_empty() {
        body.child(pane)
    } else {
        body.child(raise(wanted, pane))
    };
    Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(super::footer::safety::slot(&p.ui, p.ui.composer_node.clone(), body.into()))
}

/// The terminal title keeps being told while the selector takes the bottom pane; the Luna
/// Reserve selector owns the pane (`show_selection_view`): no composer, no footer, the draft
/// waits in `UiApp.ui`.
fn with_titles(frame: &Frame, body: Column, titles: Vec<AnyWidget>) -> Column {
    let model = frame.drawn.status.model.as_deref();
    let mut body = if reserve_of(&frame.session, frame.drawn.owner, model, &frame.thread).is_some()
    {
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Min)
            .child(ReserveSelector)
    } else {
        body
    };
    for title in titles {
        body = body.child(title);
    }
    body
}

fn titles<S: 'static>(cx: &mut Cx<'_, S>, frame: &Frame) -> Vec<AnyWidget> {
    let facts = &frame.drawn.status;
    let mut titles: Vec<AnyWidget> = Vec::new();
    let action_required = select::<RequestQueue, bool, _>(cx, |queue| !queue.entries.is_empty());
    let running = frame.run.running();
    let compacting = frame.run.compacting();
    let title = frame.context().title(
        facts,
        TitleInputs {
            spinner: facts.animations && facts.progress_effect && (running || compacting),
            action_required: action_required.then_some(frame.strings.chat.action_required),
        },
    );
    let waiting = frame.run.wait_only();
    if title.has_spinner() && !waiting {
        titles.push(window_title::WindowTitle { title }.into());
    } else {
        let steady_frame = SpinnerFrames::DOTS.frames.first().filter(|_| waiting);
        let text = title.text(steady_frame.map(AsRef::as_ref));
        if !text.is_empty()
            || facts
                .terminal_title
                .as_ref()
                .is_some_and(|items| !items.is_empty())
        {
            titles.push(TerminalTitle::new(text, window_title::empty()).into());
        }
    }
    // a title that names the credits or the cost wants them, whether or not it shows them yet
    let wanted = status_surfaces::title_interests(facts);
    if wanted.is_empty() {
        return titles;
    }
    let spare = || -> AnyWidget { SizedBox::new(Some(0), Some(0), None).into() };
    let child = titles.pop().unwrap_or_else(spare);
    titles.push(status_surfaces::raise(wanted, child));
    titles
}

/// The window height under which the chat draws nothing.
const HIDDEN_BELOW_ROWS: i32 = 4;

/// The transcript above the bottom pane, the guide of a held chord at the bottom right, and the
/// blank sheet over all. The live inline region fits its rows after settled output leaves it.
pub(super) fn page(
    transcript: Stack,
    body: AnyWidget,
    inline_draft: bool,
    pet: ambient::Pet,
) -> Stack {
    let page = ChatColumn {
        transcript: ambient::reserve(transcript),
        body: Bottom { child: body },
        inline_draft,
    };
    let blank = LayoutBuilder::new(|_, constraints| {
        if constraints.max_height < HIDDEN_BELOW_ROWS {
            BoxWidget::new().style(Style::new()).into()
        } else {
            SizedBox::shrink().into()
        }
    });
    Stack::new().fit(StackFit::Expand).child(ambient::cover(
        pet,
        Stack::new()
            .fit(StackFit::Expand)
            .child(images::page_room(page.into()))
            .child(ChordReveal)
            .child(blank)
            .into(),
    ))
}

#[derive(Clone, PartialEq)]
struct ChatColumn {
    transcript: AnyWidget,
    body: Bottom,
    inline_draft: bool,
}

impl_widget!(stateless eq ChatColumn);

impl StatelessWidget for ChatColumn {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let inline =
            AppBinding::maybe_of(cx).is_some_and(|binding| binding.mode() == ScreenMode::Inline);
        let transcript = self.transcript.clone();
        let transcript = if self.inline_draft {
            transcript
        } else if inline {
            Flexible::new(1, transcript).into()
        } else {
            Expanded::new(1, transcript).into()
        };
        let main_axis = if inline {
            MainAxisSize::Min
        } else {
            MainAxisSize::Max
        };
        Column::new()
            .main_axis_size(main_axis)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .overflow_intended(true)
            .child(transcript)
            .child(self.body.clone())
            .into()
    }
}

fn pet(p: &BottomPane, frame: &Frame) -> ambient::Pet {
    let overlay = p.ui.overlay.value();
    let motion = match () {
        () if frame.run.asking > 0 => Motion::Waiting,
        () if frame.run.running() => Motion::Running,
        () if frame.run.failure(&frame.session).is_some() => Motion::Failed,
        () => Motion::Idle,
    };
    ambient::Pet {
        thread: frame.thread.id().clone(),
        motion,
        hidden: overlay != Overlay::None
            || !p.presentation.focused()
            || frame.searching.is_some()
            || super::composer_slot::editing(&p.ui, frame.run.asking),
        ui: p.ui.clone(),
    }
}

/// Patch and plan prompts leave the transcript's pointer input available. The composer
/// beneath the prompt keeps its widgets and draft while its pointer input is off.
#[derive(Clone, PartialEq)]
struct Bottom {
    child: AnyWidget,
}

impl_widget!(stateless eq Bottom);

impl StatelessWidget for Bottom {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        IgnorePointer::new()
            .ignoring(
                crate::sheets::approvals::patch_route_active(cx)
                    || crate::sheets::select::plan_route_thread(cx).is_some(),
            )
            .child(self.child.clone())
            .into()
    }
}

/// The bottom pane under the transcript (`bottom_pane_renderable`): it reads what it shows itself.
#[derive(Clone)]
pub(super) struct BottomPane {
    pub ui: Rc<ThreadUi>,
    pub presentation: Presentation,
}

impl PartialEq for BottomPane {
    fn eq(&self, other: &BottomPane) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.presentation == other.presentation
    }
}

impl_widget!(stateless eq BottomPane);

impl StatelessWidget for BottomPane {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let frame = Frame::of(&self.ui, self.presentation, cx);
        let body = body(self, cx, &frame);
        let titles = if self.presentation.focused() {
            titles(cx, &frame)
        } else {
            Vec::new()
        };
        // the one owner of the effort ignition: the status line, the composer's aura and its
        // prompt are played by its clock
        crate::pages::session::footer::Effort::over(cx, with_titles(&frame, body, titles).into())
            .into()
    }
}

/// The pet over the page: what the thread does, hidden behind the overlays and the editor.
pub(super) fn page_pet<S: 'static>(cx: &mut Cx<'_, S>, pane: &BottomPane) -> ambient::Pet {
    let frame = Frame::of(&pane.ui, pane.presentation, cx);
    pet(pane, &frame)
}

/// The status row (`StatusSlot`): it holds a hook run back until it has run 300 ms.
#[derive(Clone, PartialEq)]
pub(super) struct StatusRow;

impl_widget!(stateful eq StatusRow);

impl rtwk::StatefulWidget for StatusRow {
    type State = StatusRowState;
    fn create_state(&self) -> StatusRowState {
        StatusRowState(super::hook_reveal::Reveal::default())
    }
}

pub(super) struct StatusRowState(super::hook_reveal::Reveal);

impl rtwk::State for StatusRowState {
    type Widget = StatusRow;
    type Msg = ();

    fn dispose(&mut self) {
        self.0.dispose();
    }

    fn update(&mut self, (): (), _: &StatusRow, _: &mut Cx<'_, Self>) -> rtwk::Rebuild {
        rtwk::Rebuild::Yes
    }

    fn build(&self, _: &StatusRow, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let runs = running_hooks(cx);
        let hook = self.0.shown(&runs, cx, ());
        StatusSlot { hook }.into()
    }
}
