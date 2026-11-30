//! The indicators of the footer row (oracle `chat_composer/passive_hints.rs`,
//! `bottom_pane/footer.rs`): each is a widget of its own that selects what it says (`select`
//! with `eq`), listens to the composer directly for draft emptiness, names its forms widest
//! first, and names how it gives way (`steps`: the collapse order of the oracle, `keep`: the
//! refill order) to the row it stands in. None knows its neighbours: a usage change rebuilds
//! `Context` alone, and the row is laid out again.
//!
//! Clickable indicators (`Queue`, `Warnings`, and the shortcut overlay's `Close` hint) wrap
//! their shown form in a `GestureDetector` that invokes the page's intent through
//! `Actions::maybe_invoke` (`QueueDraftIntent`, `OpenWarningsIntent`, `CloseShortcutsIntent`).
//!
//! The collapse order: 1 `? for shortcuts` leaves, 2 Plan short, 3 warnings compact, 4 IDE
//! short, 5 voice short, 6 queue short, 7 warnings count, 8 `← for agents` leaves. The refill
//! order (`keep`, highest first): queue, side, shell, Vim, Plan, goal, voice, IDE, warnings,
//! context, side navigation, agent name, agents, shortcuts. `essential` ones (the actions and
//! the input modes) open the second line; `lower` ones go to it, the rest stay above.

use rtwk::editing::TextEditingController;
use rtwk::focus::{Actions, AnyIntent};
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::SizedBox;
use rtwk::provider::{Provider, select};
use rtwk::style::{Attrs, Span, Style};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_protocol::config_types::ModeKind;
use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::format::format_tokens_compact;
use codex_tui_core::keymap::actions::VOICE_TOGGLE_VOICE_MUTE;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat::facts::{self as chat_facts, GoalIndicator};
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::l10n::strings as l10n;
use crate::pages::session::composer::strings as composer_strings;
use crate::pages::session::composer::vim as composer_vim;
use crate::widgets::adaptive_row::Adaptive;
use crate::widgets::composer_draft::ComposerDraft;
use crate::widgets::page_keys;
use crate::widgets::status_line::SEPARATOR;

use super::{CloseShortcutsIntent, OpenWarningsIntent, QueueDraftIntent, strings};

fn none() -> AnyWidget {
    SizedBox::shrink().into()
}

/// How an indicator observes whether the draft is empty (shell mode's `!` counts as content).
#[derive(Clone, PartialEq)]
pub(super) enum DraftEmpty {
    /// Reads the live composer controller directly (`ListenableBuilder` over `composer`).
    Live {
        composer: TextEditingController,
        shell: bool,
    },
    /// Fixed flag for standalone composer harnesses and debug snapshot entries.
    Fixed(bool),
}

/// How `Agents` checks whether the host permits `← for agents`.
#[derive(Clone, PartialEq)]
pub(super) enum AgentsHost {
    /// SessionPage: selects `!startup_draft` from `SessionSlice`, checks `keymap(cx)` and
    /// `draft` Vim state directly, and listens to `composer` for draft emptiness.
    Session {
        composer: TextEditingController,
        draft: ComposerDraft,
        shell: bool,
        /// Fingerprint of Vim state affecting `agents_key_available` (normal / operator pending).
        vim_agents_key: (bool, bool),
    },
    /// Fixed flag for standalone harnesses (`composer/alone.rs`, `plain.rs`, `entries.rs`).
    Fixed(bool),
}

/// Which page intent a footer indicator's `GestureDetector` invokes on tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FooterTap {
    Queue,
    Warnings,
    Close,
}

impl FooterTap {
    fn intent(self) -> AnyIntent {
        match self {
            FooterTap::Queue => AnyIntent::new(QueueDraftIntent),
            FooterTap::Warnings => AnyIntent::new(OpenWarningsIntent),
            FooterTap::Close => AnyIntent::new(CloseShortcutsIntent),
        }
    }
}

/// Wraps an indicator form in a `GestureDetector` that invokes `tap`'s intent via
/// `Actions::maybe_invoke` (or `fallback` in standalone harnesses without an `Actions` layer).
#[derive(Clone, PartialEq)]
struct TapIndicator {
    tap: FooterTap,
    fallback: Option<Handler<()>>,
    child: AnyWidget,
}

struct TapIndicatorState;

impl StatefulWidget for TapIndicator {
    type State = TapIndicatorState;

    fn create_state(&self) -> TapIndicatorState {
        TapIndicatorState
    }
}

impl_widget!(stateful eq TapIndicator);

impl State for TapIndicatorState {
    type Widget = TapIndicator;
    type Msg = ();

    fn update(&mut self, _: (), w: &TapIndicator, cx: &mut Cx<'_, Self>) -> Rebuild {
        if !Actions::maybe_invoke(cx, &w.tap.intent())
            && let Some(handler) = &w.fallback
        {
            cx.emit(handler, ());
        }
        Rebuild::No
    }

    fn build(&self, w: &TapIndicator, cx: &mut Cx<'_, Self>) -> AnyWidget {
        if w.fallback.is_some() || Actions::maybe_find(cx, &w.tap.intent()).is_some() {
            GestureDetector::new()
                .on_tap(cx.map(|_: PointerEvent| ()))
                .child(w.child.clone())
                .into()
        } else {
            w.child.clone()
        }
    }
}

/// One line of rich spans without tap handling.
pub(super) fn line(spans: Vec<Span>) -> AnyWidget {
    Text::rich_line(spans).into()
}

/// One line of rich spans wrapped in a `GestureDetector` for `tap` (invoking the matching intent).
pub(super) fn tappable(
    spans: Vec<Span>,
    tap: FooterTap,
    fallback: Option<Handler<()>>,
) -> AnyWidget {
    TapIndicator {
        tap,
        fallback,
        child: line(spans),
    }
    .into()
}

/// `text` in `style`, one spelling.
fn plain(text: impl Into<String>, style: Style) -> AnyWidget {
    line(vec![Span::styled(text.into(), style)])
}

/// A key and what it does, a click on it presses the key (ADR-011).
fn key_hint(hint: (&'static str, &'static str), tokens: &Tokens) -> AnyWidget {
    page_keys::footer_with([hint], tokens.bold(), tokens.dim(), SEPARATOR)
        .pressable(true)
        .into()
}

fn is_running(cx: &mut Cx<'_>) -> bool {
    select::<ThreadModel, bool, _>(cx, |thread| thread.is_running())
}

/// The status line is turned off (`status_line_enabled` is false): the footer says what it
/// would have said.
fn status_line_off(states: &ScreenStates) -> bool {
    states.chat.status.items.as_ref().is_some_and(Vec::is_empty)
}

/// The side conversation's label (`side_conversation_context_label`).
fn side_label(states: &ScreenStates) -> Option<String> {
    let facts = &states.chat.facts;
    facts
        .side_label
        .clone()
        .or_else(|| facts.side.as_ref().map(strings::side_footer))
}

/// The collaboration mode is Plan (`collaboration_mode_indicator`).
fn plan_mode(cx: &mut Cx<'_>) -> bool {
    select::<ScreenStates, bool, _>(cx, |states| states.chat.flags.collaboration_modes_enabled)
        && select::<ThreadModel, bool, _>(cx, |thread| {
            thread.screen_slots().chat.mode() == ModeKind::Plan
        })
}

/// `← for agents` while the draft is empty and the agents page is reachable.
#[derive(Clone, PartialEq)]
pub(super) struct Agents(pub AgentsHost);
impl_widget!(stateless eq Agents);

impl StatelessWidget for Agents {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        match &self.0 {
            AgentsHost::Session {
                composer,
                draft,
                shell,
                ..
            } => {
                if *shell {
                    return none();
                }
                let composer = composer.clone();
                let draft = draft.clone();
                let listened = composer.listenable();
                ListenableBuilder::new(listened, move |_, _| {
                    if !composer.text().is_empty() {
                        return none();
                    }
                    AgentsSession {
                        draft: draft.clone(),
                    }
                    .into()
                })
                .into()
            }
            AgentsHost::Fixed(on) => AgentsFixed(*on).into(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct AgentsSession {
    draft: ComposerDraft,
}
impl_widget!(stateless eq AgentsSession);

impl StatelessWidget for AgentsSession {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let startup = Provider::<SessionSlice>::maybe_of(cx, false).is_some()
            && select::<SessionSlice, bool, _>(cx, |session| session.status == Session::Starting);
        if startup {
            return none();
        }
        let navigable =
            select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.agents_navigation);
        if !navigable {
            return none();
        }
        let keymap = crate::keymap::keymap(cx);
        if !composer_vim::agents_key_available(&self.draft, &keymap) {
            return none();
        }
        let pages = l10n::of(cx).pages;
        let hint = (pages.key_agents, pages.hint_agents);
        Adaptive::new([key_hint(hint, &Tokens::of(cx))])
            .keep(20)
            .steps([8])
            .into()
    }
}

#[derive(Clone, PartialEq)]
struct AgentsFixed(bool);
impl_widget!(stateless eq AgentsFixed);

impl StatelessWidget for AgentsFixed {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let navigable = self.0
            && select::<ScreenStates, bool, _>(cx, |states| states.chat.facts.agents_navigation);
        if !navigable {
            return none();
        }
        let pages = l10n::of(cx).pages;
        let hint = (pages.key_agents, pages.hint_agents);
        Adaptive::new([key_hint(hint, &Tokens::of(cx))])
            .keep(20)
            .steps([8])
            .into()
    }
}

/// `? for shortcuts` while the draft is empty.
#[derive(Clone, PartialEq)]
pub(super) struct Shortcuts(pub DraftEmpty);
impl_widget!(stateless eq Shortcuts);

impl StatelessWidget for Shortcuts {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        match &self.0 {
            DraftEmpty::Live { composer, shell } => {
                if *shell {
                    return none();
                }
                let composer = composer.clone();
                let listened = composer.listenable();
                ListenableBuilder::new(listened, move |_, _| {
                    ShortcutsBody(composer.text().is_empty()).into()
                })
                .into()
            }
            DraftEmpty::Fixed(empty) => ShortcutsBody(*empty).into(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct ShortcutsBody(bool);
impl_widget!(stateless eq ShortcutsBody);

impl StatelessWidget for ShortcutsBody {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.0 {
            return none();
        }
        let pages = l10n::of(cx).pages;
        let hint = (pages.key_shortcuts, pages.hint_shortcuts);
        Adaptive::new([key_hint(hint, &Tokens::of(cx))])
            .keep(10)
            .steps([1])
            .into()
    }
}

/// `tab to queue message` while a turn runs and the draft holds something (not shell mode).
#[derive(Clone, PartialEq)]
pub(super) struct Queue {
    pub draft: DraftEmpty,
    pub shell: bool,
    pub on_tap: Option<Handler<()>>,
}
impl_widget!(stateless eq Queue);

impl StatelessWidget for Queue {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        if self.shell {
            return none();
        }
        match &self.draft {
            DraftEmpty::Live { composer, .. } => {
                let composer = composer.clone();
                let on_tap = self.on_tap.clone();
                let listened = composer.listenable();
                ListenableBuilder::new(listened, move |_, _| {
                    QueueBody {
                        has_draft: !composer.text().is_empty(),
                        on_tap: on_tap.clone(),
                    }
                    .into()
                })
                .into()
            }
            DraftEmpty::Fixed(empty) => QueueBody {
                has_draft: !*empty,
                on_tap: self.on_tap.clone(),
            }
            .into(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct QueueBody {
    has_draft: bool,
    on_tap: Option<Handler<()>>,
}
impl_widget!(stateless eq QueueBody);

impl StatelessWidget for QueueBody {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.has_draft || !is_running(cx) {
            return none();
        }
        let (tokens, own) = (Tokens::of(cx), strings::of(cx));
        let spelling = |rest: &'static str| {
            let spans = vec![
                Span::styled(own.queue_key, tokens.bold()),
                Span::styled(rest, tokens.dim()),
            ];
            tappable(spans, FooterTap::Queue, self.on_tap.clone())
        };
        Adaptive::new([spelling(own.queue_long), spelling(own.queue_short)])
            .keep(130)
            .steps([6])
            .lower()
            .essential()
            .into()
    }
}

/// The side conversation's label (`side_conversation_context_line`): the opening word bold in
/// the accent, the parts that end in a key hint with the key bold and the action secondary, the
/// rest in the accent. The one shown is an action (lower line), else navigation.
#[derive(Clone, PartialEq)]
pub(super) struct Side;
impl_widget!(stateless eq Side);

impl StatelessWidget for Side {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let label = select::<ScreenStates, Option<String>, _>(cx, side_label);
        let Some(label) = label else { return none() };
        let active = select::<ScreenStates, bool, _>(cx, |states| {
            states.chat.flags.side_conversation_active
        });
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let mut spans = Vec::new();
        let opening = format!("{} ", own.side_word);
        let rest = match label.strip_prefix(&opening) {
            Some(rest) => {
                spans.push(Span::styled(
                    own.side_word,
                    tokens.accent().attrs(Attrs::BOLD),
                ));
                spans.push(Span::new(opening[own.side_word.len()..].to_owned()));
                rest
            }
            None => &label,
        };
        for (index, part) in rest.split(own.side_join).enumerate() {
            if index > 0 {
                spans.push(Span::styled(own.side_join, Style::default()));
            }
            let hint = own
                .side_actions
                .iter()
                .find_map(|action| part.strip_suffix(action).map(|keys| (keys, *action)));
            match hint {
                Some((keys, action)) => {
                    spans.push(Span::styled(keys.to_owned(), tokens.bold()));
                    spans.push(Span::styled(action, Style::default()));
                }
                None => spans.push(Span::styled(part.to_owned(), tokens.accent())),
            }
        }
        let side = Adaptive::new([line(spans)]);
        if active {
            side.keep(120).lower().essential()
        } else {
            side.keep(40)
        }
        .into()
    }
}

/// The viewed agent's label, secondary, while the status line is off.
#[derive(Clone, PartialEq)]
pub(super) struct AgentName;
impl_widget!(stateless eq AgentName);

impl StatelessWidget for AgentName {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let label = select::<ScreenStates, Option<String>, _>(cx, |states| {
            status_line_off(states)
                .then(|| states.chat.facts.agent_label.clone())
                .flatten()
        });
        let Some(label) = label else { return none() };
        Adaptive::new([plain(label, Tokens::of(cx).dim())])
            .end()
            .keep(30)
            .lower()
            .into()
    }
}

/// `! for shell mode`: the composer's draft is a shell command.
#[derive(Clone, PartialEq)]
pub(super) struct Shell(pub bool);
impl_widget!(stateless eq Shell);

impl StatelessWidget for Shell {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.0 {
            return none();
        }
        let label = composer_strings::of(cx).shell_mode;
        Adaptive::new([plain(label, Tokens::of(cx).shell())])
            .end()
            .keep(110)
            .essential()
            .into()
    }
}

/// `Vim: Normal` (accent), `Vim: Insert` (success), `Vim: Replace` (info).
#[derive(Clone, PartialEq)]
pub(super) struct Vim(pub Option<VimMode>);
impl_widget!(stateless eq Vim);

impl StatelessWidget for Vim {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some(mode) = self.0 else { return none() };
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let (text, style) = match mode {
            VimMode::Normal => (own.vim_normal, tokens.accent()),
            VimMode::Insert => (own.vim_insert, tokens.success()),
            VimMode::Replace => (own.vim_replace, tokens.info()),
        };
        Adaptive::new([plain(text, style)])
            .end()
            .keep(100)
            .essential()
            .into()
    }
}

/// `Plan mode (⇧tab to cycle)` while the key works (the turn is idle), then `Plan mode`.
#[derive(Clone, PartialEq)]
pub(super) struct Plan;
impl_widget!(stateless eq Plan);

impl StatelessWidget for Plan {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !plan_mode(cx) {
            return none();
        }
        let cycle = !is_running(cx);
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let bare = || vec![Span::styled(own.plan_mode, tokens.accent())];
        let mut full = bare();
        if cycle {
            full.extend([
                Span::styled(own.plan_cycle_open, tokens.dim()),
                Span::styled(own.plan_cycle_key, tokens.bold()),
                Span::styled(own.plan_cycle_close, tokens.dim()),
            ]);
        }
        Adaptive::new([line(full), line(bare())])
            .end()
            .keep(90)
            .steps([2])
            .essential()
            .into()
    }
}

/// The goal's line, in the accent, where Plan is not the mode.
#[derive(Clone, PartialEq)]
pub(super) struct Goal;
impl_widget!(stateless eq Goal);

impl StatelessWidget for Goal {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        // the clock ticks for the goal's elapsed time only while there is a goal to say it
        if plan_mode(cx) || !select::<ThreadModel, bool, _>(cx, |thread| thread.goal().is_some()) {
            return none();
        }
        let now = select::<ScreenStates, i64, _>(cx, |states| states.agents.now);
        let goal = select::<ThreadModel, Option<GoalIndicator>, _>(cx, move |thread| {
            chat_facts::goal_indicator(thread, now)
        });
        let Some(goal) = goal else { return none() };
        let text = strings::of(cx).goal(&goal);
        Adaptive::new([plain(text, Tokens::of(cx).accent())])
            .end()
            .keep(80)
            .lower()
            .into()
    }
}

/// `IDE context` while `/ide` is on, then `IDE`, in the info colour.
#[derive(Clone, PartialEq)]
pub(super) struct Ide;
impl_widget!(stateless eq Ide);

impl StatelessWidget for Ide {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        // absent where the app's models are not provided
        let on = Provider::<FeatureStates>::maybe_of(cx, false).is_some()
            && select::<FeatureStates, bool, _>(cx, |features| features.small_cmds.ide.enabled);
        if !on {
            return none();
        }
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        Adaptive::new([
            plain(own.ide_context, tokens.info()),
            plain(own.ide_short, tokens.info()),
        ])
        .end()
        .keep(70)
        .steps([4])
        .lower()
        .into()
    }
}

/// The backend and the audio peer own the indicator; the key is resolved from the keymap.
#[derive(Clone, PartialEq)]
pub(super) struct Voice;
impl_widget!(stateless eq Voice);

impl StatelessWidget for Voice {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let display =
            select::<ThreadModel, _, _>(cx, |thread| thread.screen_slots().voice.display());
        let Some(display) = display else {
            return none();
        };
        let (own, tokens) = (crate::sheets::voice::strings::of(cx), Tokens::of(cx));
        let status = crate::sheets::voice::strip::status_spans(display, own, &tokens);
        let mut forms = vec![line(status.clone())];
        if !display.connecting {
            let mut controls = status;
            controls.push(Span::styled(own.control_gap, tokens.dim()));
            let key = crate::keymap::label(&crate::keymap::keymap(cx), VOICE_TOGGLE_VOICE_MUTE);
            match key {
                Some(key) => {
                    controls.push(Span::styled(key, tokens.bold()));
                    let action = if display.muted { own.unmute } else { own.mute };
                    controls.push(Span::styled(action, tokens.dim()));
                }
                None => controls.push(Span::styled(own.mute_command, tokens.dim())),
            }
            forms.insert(0, line(controls));
        }
        Adaptive::new(forms)
            .end()
            .keep(75)
            .steps([5])
            .lower()
            .into()
    }
}

/// What the context meter says (`context_window_line`).
#[derive(Clone, PartialEq)]
enum Meter {
    Left(i64),
    Used(i64),
    Unknown,
}

/// `N% context left`, or the tokens used when the window is unknown; none while the status line
/// says it, a side conversation is open, the draft is a shell command or a resumed thread has no
/// usage yet.
#[derive(Clone, PartialEq)]
pub(super) struct Context(pub bool);
impl_widget!(stateless eq Context);

impl StatelessWidget for Context {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let free = !self.0
            && select::<ScreenStates, bool, _>(cx, |states| {
                status_line_off(states) && side_label(states).is_none()
            });
        if !free {
            return none();
        }
        let meter = select::<ThreadModel, Option<Meter>, _>(cx, |thread| {
            let slots = thread.screen_slots();
            let usage = &slots.status;
            let used = usage.tokens.blended_total();
            (!chat_facts::usage_pending(slots)).then_some(match usage.context {
                Some(context) => Meter::Left(context.percent_left),
                None if usage.received && used > 0 => Meter::Used(used),
                None => Meter::Unknown,
            })
        });
        let Some(meter) = meter else { return none() };
        let own = strings::of(cx);
        let text = match meter {
            Meter::Left(percent) => own.left(percent),
            Meter::Used(used) => own.used(&format_tokens_compact(used)),
            Meter::Unknown => own.context_unknown.to_owned(),
        };
        // alone at the right with room to spare, it keeps one more cell off the edge
        Adaptive::new([plain(text, Tokens::of(cx).dim())])
            .end()
            .keep(50)
            .lower()
            .inset(1)
            .into()
    }
}

/// `⚠ 2 warnings · f2 to view`, then compact, then the count; a draft kept while a turn runs
/// gives the row to the queue hint (`shows_passive_line`).
#[derive(Clone, PartialEq)]
pub(super) struct Warnings {
    pub draft: DraftEmpty,
    pub on_tap: Option<Handler<()>>,
}
impl_widget!(stateless eq Warnings);

impl StatelessWidget for Warnings {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        match &self.draft {
            DraftEmpty::Live { composer, shell } => {
                let composer = composer.clone();
                let shell = *shell;
                let on_tap = self.on_tap.clone();
                let listened = composer.listenable();
                ListenableBuilder::new(listened, move |_, _| {
                    WarningsBody {
                        draft_empty: !shell && composer.text().is_empty(),
                        on_tap: on_tap.clone(),
                    }
                    .into()
                })
                .into()
            }
            DraftEmpty::Fixed(empty) => WarningsBody {
                draft_empty: *empty,
                on_tap: self.on_tap.clone(),
            }
            .into(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct WarningsBody {
    draft_empty: bool,
    on_tap: Option<Handler<()>>,
}
impl_widget!(stateless eq WarningsBody);

impl StatelessWidget for WarningsBody {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let count = select::<ScreenStates, usize, _>(cx, |states| states.dialogs.retained.len());
        if count == 0 || !(self.draft_empty || !is_running(cx)) {
            return none();
        }
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let (dim, accent) = (tokens.dim(), tokens.warning());
        let badge = || Span::styled(own.warning_badge, dim.clone());
        let join = || Span::styled(SEPARATOR, dim.clone());
        let key = || Span::styled(own.warning_key, tokens.bold());
        let number = || Span::styled(count.to_string(), accent.clone());
        let forms = [
            vec![
                badge(),
                Span::styled(own.warnings(count), accent.clone()),
                join(),
                key(),
                Span::styled(own.warning_view, dim.clone()),
            ],
            vec![badge(), number(), join(), key()],
            vec![badge(), number()],
        ];
        Adaptive::new(forms.map(|spans| tappable(spans, FooterTap::Warnings, self.on_tap.clone())))
            .end()
            .keep(60)
            .steps([3, 7])
            .lower()
            .into()
    }
}
