//! Status surface projections shared by the bottom status line and terminal title.

use std::rc::Rc;

use rtwk::Cx;
use rtwk::provider::select;
use rtwk::style::Span;

use codex_protocol::account::PlanType;
use codex_tui_core::app::{ConnectionState, Session, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{BackendId, ThreadId};
use codex_tui_core::screens::select::models::Catalog;
use codex_tui_core::screens::status::{Account, Figure};
use codex_tui_core::screens::{ScreenStates, chat};
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::l10n::strings as l10n;
use crate::pages::session::activity::Run;
use crate::pages::session::status_surfaces::StatusContext;
use crate::widgets::status_line::{SEPARATOR, status_spans, thread_color};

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
        self.id == o.id
            && self.name == o.name
            && self.daybreak == o.daybreak
            && self.run.surface_eq(&o.run)
            && self.usage_pending == o.usage_pending
            && self.usage == o.usage
            && a.model == b.model
            && a.effort == b.effort
            && a.thread_reasoning() == b.thread_reasoning()
            && a.service_tier == b.service_tier
            && a.provider == b.provider
            && a.cwd == b.cwd
            && a.progress == b.progress
    }
}

/// Narrow `ScreenStates` projection for [`surfaces`]: skips unrelated dialog warnings, backend
/// cycle offers, and service tier lists.
#[derive(Clone, PartialEq)]
struct SurfaceScreen {
    owner: BackendId,
    status: Rc<chat::StatusFacts>,
    side_conversation_active: bool,
    catalog: Catalog,
    facts: chat::Facts,
    raw_output: bool,
    plan: Option<PlanType>,
}

/// What the status line and the title draw from: the thread, the session and the slices of the
/// screens, each taken here; `f` gets them as the status surfaces read them.
pub(super) fn surfaces<S: 'static, R>(
    cx: &mut Cx<'_, S>,
    f: impl FnOnce(&StatusContext<'_>, &chat::StatusFacts, &Run) -> R,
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
    let id_for_screen = thread.id.clone();
    let screen = select::<ScreenStates, SurfaceScreen, _>(cx, move |s| SurfaceScreen {
        owner: s.agents.owner_of(id_for_screen.as_str()),
        status: s.chat.status.clone(),
        side_conversation_active: s.chat.flags.side_conversation_active,
        catalog: s.select.catalog.clone(),
        facts: s.chat.facts.clone(),
        raw_output: s.chat.raw_output,
        plan: match s.status.account {
            Some(Account::ChatGpt { plan, .. }) => plan,
            Some(Account::ApiKey) | None => None,
        },
    });
    let owner = screen.owner;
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
    let strings = l10n::of(cx);
    let context = StatusContext {
        thread_id: (!thread.id.as_str().is_empty()).then_some(&thread.id),
        thread: Some(&thread.chat),
        name: thread.name.as_deref(),
        daybreak_enabled: !screen.side_conversation_active && thread.daybreak,
        usage: Some(&thread.usage),
        rate_limits: rate_limits.as_ref(),
        run_state: Some(thread.run.word_with(session_failed, reconnecting)),
        strings,
        catalog: &screen.catalog,
        chat: &screen.facts,
        raw_output: screen.raw_output,
        usage_pending: thread.usage_pending,
        cost: cost.as_ref(),
        plan: screen.plan,
    };
    f(&context, &screen.status, &thread.run)
}

/// The spans of the status line, with the viewed agent's name at its end.
pub(super) fn status_line<S: 'static>(cx: &mut Cx<'_, S>) -> Vec<Span> {
    let tokens = Tokens::of(cx);
    let active = select::<SessionSlice, Option<ThreadId>, _>(cx, |s| s.active.clone());
    let color = thread_color(cx, active.as_ref().map(ThreadId::as_str));
    let agent = select::<ScreenStates, Option<String>, _>(cx, |s| s.chat.facts.agent_label.clone());
    let (mut spans, off) = surfaces(cx, |context, facts, _| {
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
