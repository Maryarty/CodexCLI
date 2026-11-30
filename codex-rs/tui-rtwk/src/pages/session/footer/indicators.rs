//! The self-selecting indicators of the footer row (oracle `chat_composer/passive_hints.rs`,
//! `bottom_pane/footer.rs`): each leaf listens to `ui.composer` / `DraftRev` directly, selects
//! its own provider slice (`select` + `eq`), and names its forms and collapse order (`steps`,
//! `keep`) to `AdaptiveRow`. A usage change rebuilds `Context` alone.
//!
//! Clicks press the advertised key (ADR-011): `Agents`, `Shortcuts`, `Queue`, and the key half
//! of `Warnings` use `KeyHintsBar::pressable(true)`; the `⚠ N` badge wraps a `GestureDetector`
//! that presses `f2`.

use std::rc::Rc;

use rtwk::binding::AppBinding;
use rtwk::controls::KeyHintsBar;
use rtwk::focus::KeyCombo;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{MainAxisSize, Row, SizedBox};
use rtwk::provider::{Provider, select};
use rtwk::style::{Attrs, Span, Style};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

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
use crate::widgets::page_keys;
use crate::widgets::status_line::SEPARATOR;
use crate::widgets::thread_ui::ThreadUi;

use super::slot::DraftRev;
use super::strings;

fn none() -> AnyWidget {
    SizedBox::shrink().into()
}

fn plain(text: impl Into<String>, style: Style) -> AnyWidget {
    Text::rich_line(vec![Span::styled(text.into(), style)]).into()
}

/// A key and what it does: a click presses the key (`KeyHintsBar::pressable`, ADR-011).
pub(super) fn key_hint(hint: (&'static str, &'static str), tokens: &Tokens) -> AnyWidget {
    page_keys::footer_with([hint], tokens.bold(), tokens.dim(), SEPARATOR)
        .pressable(true)
        .into()
}

/// Wraps a bare badge (`⚠ N`) in a `GestureDetector` that presses `f2` on tap (ADR-011).
#[derive(Clone, PartialEq)]
struct PressF2(AnyWidget);
struct PressF2State;

impl StatefulWidget for PressF2 {
    type State = PressF2State;
    fn create_state(&self) -> PressF2State {
        PressF2State
    }
}
impl_widget!(stateful eq PressF2);

impl State for PressF2State {
    type Widget = PressF2;
    type Msg = ();

    fn update(&mut self, _: (), _: &PressF2, cx: &mut Cx<'_, Self>) -> Rebuild {
        if let (Some(binding), Ok(combo)) = (AppBinding::maybe_of(cx), KeyCombo::parse("f2")) {
            binding.press_key(combo);
        }
        Rebuild::No
    }

    fn build(&self, w: &PressF2, cx: &mut Cx<'_, Self>) -> AnyWidget {
        GestureDetector::new()
            .on_tap(cx.map(|_: PointerEvent| ()))
            .child(w.0.clone())
            .into()
    }
}

fn is_running(cx: &mut Cx<'_>) -> bool {
    select::<ThreadModel, bool, _>(cx, |thread| thread.is_running())
}

fn status_line_off(states: &ScreenStates) -> bool {
    states.chat.status.items.as_ref().is_some_and(Vec::is_empty)
}

fn side_label(states: &ScreenStates) -> Option<String> {
    let facts = &states.chat.facts;
    facts
        .side_label
        .clone()
        .or_else(|| facts.side.as_ref().map(strings::side_footer))
}

fn plan_mode(cx: &mut Cx<'_>) -> bool {
    select::<ScreenStates, bool, _>(cx, |states| states.chat.flags.collaboration_modes_enabled)
        && select::<ThreadModel, bool, _>(cx, |thread| {
            thread.screen_slots().chat.mode() == ModeKind::Plan
        })
}

/// Subscribe to draft-mode changes (`shell`/`vim`/`search`) until `ComposerDraft` exposes its
/// own `Listenable` in `sp-composer`.
fn watch_draft(cx: &mut Cx<'_>) {
    let _ = Provider::<DraftRev>::maybe_of(cx, true);
}

// ---- shared form builders (used by both live leaves and standalone compat Footer) ----

pub(super) fn agents_view(cx: &mut Cx<'_>, allowed: bool) -> AnyWidget {
    if !allowed || !select::<ScreenStates, bool, _>(cx, |s| s.chat.facts.agents_navigation) {
        return none();
    }
    let pages = l10n::of(cx).pages;
    Adaptive::new([key_hint(
        (pages.key_agents, pages.hint_agents),
        &Tokens::of(cx),
    )])
    .keep(20)
    .steps([8])
    .into()
}

pub(super) fn shortcuts_view(cx: &mut Cx<'_>, empty: bool) -> AnyWidget {
    if !empty {
        return none();
    }
    let pages = l10n::of(cx).pages;
    Adaptive::new([key_hint(
        (pages.key_shortcuts, pages.hint_shortcuts),
        &Tokens::of(cx),
    )])
    .keep(10)
    .steps([1])
    .into()
}

pub(super) fn queue_view(cx: &mut Cx<'_>, has_draft: bool) -> AnyWidget {
    if !has_draft || !is_running(cx) {
        return none();
    }
    let (tokens, own) = (Tokens::of(cx), strings::of(cx));
    Adaptive::new([
        key_hint((own.queue_key, own.queue_long.trim_start()), &tokens),
        key_hint((own.queue_key, own.queue_short.trim_start()), &tokens),
    ])
    .keep(130)
    .steps([6])
    .lower()
    .essential()
    .into()
}

pub(super) fn shell_view(cx: &mut Cx<'_>, shell: bool) -> AnyWidget {
    if !shell {
        return none();
    }
    Adaptive::new([plain(
        composer_strings::of(cx).shell_mode,
        Tokens::of(cx).shell(),
    )])
    .end()
    .keep(110)
    .essential()
    .into()
}

pub(super) fn vim_view(cx: &mut Cx<'_>, mode: Option<VimMode>) -> AnyWidget {
    let Some(mode) = mode else { return none() };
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

#[derive(Clone, PartialEq)]
enum Meter {
    Left(i64),
    Used(i64),
    Unknown,
}

pub(super) fn context_view(cx: &mut Cx<'_>, shell: bool) -> AnyWidget {
    let free = !shell
        && select::<ScreenStates, bool, _>(cx, |s| status_line_off(s) && side_label(s).is_none());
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
    Adaptive::new([plain(text, Tokens::of(cx).dim())])
        .end()
        .keep(50)
        .lower()
        .inset(1)
        .into()
}

pub(super) fn warnings_view(cx: &mut Cx<'_>, draft_empty: bool) -> AnyWidget {
    let count = select::<ScreenStates, usize, _>(cx, |states| states.dialogs.retained.len());
    if count == 0 || !(draft_empty || !is_running(cx)) {
        return none();
    }
    let (own, tokens) = (strings::of(cx), Tokens::of(cx));
    let (dim, accent) = (tokens.dim(), tokens.warning());
    let badge = || Span::styled(own.warning_badge, dim.clone());
    let join = || Span::styled(SEPARATOR, dim.clone());
    let number = || Span::styled(count.to_string(), accent.clone());
    let full: AnyWidget = Row::new()
        .main_axis_size(MainAxisSize::Min)
        .child(PressF2(
            Text::rich_line(vec![
                badge(),
                Span::styled(own.warnings(count), accent.clone()),
                join(),
            ])
            .into(),
        ))
        .child(key_hint(
            (own.warning_key, own.warning_view.trim_start()),
            &tokens,
        ))
        .into();
    let f2_label = own.warning_key;
    let compact: AnyWidget = Row::new()
        .main_axis_size(MainAxisSize::Min)
        .child(PressF2(
            Text::rich_line(vec![badge(), number(), join()]).into(),
        ))
        .child(
            KeyHintsBar::from_pairs([("f2", "")])
                .show_unhinted(true)
                .key_label(move |_| f2_label.to_owned())
                .key_style(tokens.bold())
                .pressable(true),
        )
        .into();
    let bare: AnyWidget = PressF2(Text::rich_line(vec![badge(), number()]).into()).into();
    Adaptive::new([full, compact, bare])
        .end()
        .keep(60)
        .steps([3, 7])
        .lower()
        .into()
}

// ---- self-selecting leaf widgets (take only Rc<ThreadUi> or zero args) ----

macro_rules! ui_leaf {
    ($name:ident) => {
        #[derive(Clone)]
        pub(super) struct $name(pub Rc<ThreadUi>);
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }
        impl_widget!(stateless eq $name);
    };
}

ui_leaf!(Agents);
impl StatelessWidget for Agents {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        let ui = self.0.clone();
        ListenableBuilder::new(ui.composer.listenable(), move |cx, _| {
            let empty = !ui.draft.shell() && ui.composer.text().is_empty();
            let startup = Provider::<SessionSlice>::maybe_of(cx, false).is_some()
                && select::<SessionSlice, bool, _>(cx, |s| s.status == Session::Starting);
            let allowed = empty
                && !startup
                && composer_vim::agents_key_available(&ui.draft, &crate::keymap::keymap(cx));
            agents_view(cx, allowed)
        })
        .into()
    }
}

ui_leaf!(Shortcuts);
impl StatelessWidget for Shortcuts {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        let ui = self.0.clone();
        ListenableBuilder::new(ui.composer.listenable(), move |cx, _| {
            shortcuts_view(cx, !ui.draft.shell() && ui.composer.text().is_empty())
        })
        .into()
    }
}

ui_leaf!(Queue);
impl StatelessWidget for Queue {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        let ui = self.0.clone();
        ListenableBuilder::new(ui.composer.listenable(), move |cx, _| {
            queue_view(cx, !ui.draft.shell() && !ui.composer.text().is_empty())
        })
        .into()
    }
}

ui_leaf!(Shell);
impl StatelessWidget for Shell {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        shell_view(cx, self.0.draft.shell())
    }
}

ui_leaf!(Vim);
impl StatelessWidget for Vim {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        let mode = self
            .0
            .draft
            .with_vim(|vim| vim.is_enabled().then(|| vim.mode()));
        vim_view(cx, mode)
    }
}

ui_leaf!(Context);
impl StatelessWidget for Context {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        context_view(cx, self.0.draft.shell())
    }
}

ui_leaf!(Warnings);
impl StatelessWidget for Warnings {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        watch_draft(cx);
        let ui = self.0.clone();
        ListenableBuilder::new(ui.composer.listenable(), move |cx, _| {
            warnings_view(cx, !ui.draft.shell() && ui.composer.text().is_empty())
        })
        .into()
    }
}

/// The side conversation's label (`side_conversation_context_line`).
#[derive(Clone, PartialEq)]
pub(super) struct Side;
impl_widget!(stateless eq Side);

impl StatelessWidget for Side {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some(label) = select::<ScreenStates, Option<String>, _>(cx, side_label) else {
            return none();
        };
        let active = select::<ScreenStates, bool, _>(cx, |s| s.chat.flags.side_conversation_active);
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
            match own
                .side_actions
                .iter()
                .find_map(|action| part.strip_suffix(action).map(|keys| (keys, *action)))
            {
                Some((keys, action)) => {
                    spans.push(Span::styled(keys.to_owned(), tokens.bold()));
                    spans.push(Span::styled(action, Style::default()));
                }
                None => spans.push(Span::styled(part.to_owned(), tokens.accent())),
            }
        }
        let side = Adaptive::new([Text::rich_line(spans).into()]);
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

/// `Plan mode (⇧tab to cycle)` while idle, then `Plan mode`.
#[derive(Clone, PartialEq)]
pub(super) struct Plan;
impl_widget!(stateless eq Plan);

impl StatelessWidget for Plan {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !plan_mode(cx) {
            return none();
        }
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let bare = || vec![Span::styled(own.plan_mode, tokens.accent())];
        let mut full = bare();
        if !is_running(cx) {
            full.extend([
                Span::styled(own.plan_cycle_open, tokens.dim()),
                Span::styled(own.plan_cycle_key, tokens.bold()),
                Span::styled(own.plan_cycle_close, tokens.dim()),
            ]);
        }
        Adaptive::new([Text::rich_line(full).into(), Text::rich_line(bare()).into()])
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
        if plan_mode(cx) || !select::<ThreadModel, bool, _>(cx, |thread| thread.goal().is_some()) {
            return none();
        }
        let now = select::<ScreenStates, i64, _>(cx, |states| states.agents.now);
        let goal = select::<ThreadModel, Option<GoalIndicator>, _>(cx, move |thread| {
            chat_facts::goal_indicator(thread, now)
        });
        let Some(goal) = goal else { return none() };
        Adaptive::new([plain(strings::of(cx).goal(&goal), Tokens::of(cx).accent())])
            .end()
            .keep(80)
            .lower()
            .into()
    }
}

/// `IDE context` while `/ide` is on, then `IDE`.
#[derive(Clone, PartialEq)]
pub(super) struct Ide;
impl_widget!(stateless eq Ide);

impl StatelessWidget for Ide {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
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

/// Voice status + mute hint resolved from keymap.
#[derive(Clone, PartialEq)]
pub(super) struct Voice;
impl_widget!(stateless eq Voice);

impl StatelessWidget for Voice {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some(display) =
            select::<ThreadModel, _, _>(cx, |thread| thread.screen_slots().voice.display())
        else {
            return none();
        };
        let (own, tokens) = (crate::sheets::voice::strings::of(cx), Tokens::of(cx));
        let status = crate::sheets::voice::strip::status_spans(display, own, &tokens);
        let mut forms = vec![Text::rich_line(status.clone()).into()];
        if !display.connecting {
            let mut controls = status;
            controls.push(Span::styled(own.control_gap, tokens.dim()));
            match crate::keymap::label(&crate::keymap::keymap(cx), VOICE_TOGGLE_VOICE_MUTE) {
                Some(key) => {
                    controls.push(Span::styled(key, tokens.bold()));
                    controls.push(Span::styled(
                        if display.muted { own.unmute } else { own.mute },
                        tokens.dim(),
                    ));
                }
                None => controls.push(Span::styled(own.mute_command, tokens.dim())),
            }
            forms.insert(0, Text::rich_line(controls).into());
        }
        Adaptive::new(forms)
            .end()
            .keep(75)
            .steps([5])
            .lower()
            .into()
    }
}
