// COMPAT(sp-composer): deleted whole when composer/alone.rs, plain.rs move to FooterSlot

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rtwk::binding::{AppBinding, Timer};
use rtwk::controls::KeyHintsBar;
use rtwk::focus::FocusNode;
use rtwk::foundation::Listenable;
use rtwk::layout::{MainAxisSize, Row, SizedBox};
use rtwk::provider::{Provider, select};
use rtwk::style::Span;
use rtwk::text::TextOverflow;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::format::format_tokens_compact;
use codex_tui_core::kit::vim::{VimMode, VimPending};
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat::facts as chat_facts;
use codex_tui_core::threads::ThreadModel;

use crate::app::theme::Tokens;
use crate::l10n::strings as l10n;
use crate::pages::session::composer::strings as composer_strings;
use crate::widgets::adaptive_row::{Adaptive, AdaptiveRow, Give};
use crate::widgets::composer_draft::ComposerDraft;
use crate::widgets::status_line::SEPARATOR;
use crate::widgets::thread_ui::ThreadUi;

use super::flash::{Flash, Tone, override_spans};
use super::indicators::{AgentName, Goal, Ide, Plan, Side, Voice, key_hint};
use super::slot::FooterSlot;
use super::{close_hint, esc_primed_line, indented, strings};

// SHIM(sp-composer): draft listenable
// Replace `compat::draft_listenable(cx, &ui)` with `ui.draft.listenable()` once `sp-composer`
// adds a `ValueNotifier` on `ComposerDraft` for shell / vim / search_rev changes.

#[derive(Clone, Copy, PartialEq, Eq)]
struct DraftTick(u64);

fn draft_rev(draft: &ComposerDraft) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    draft.shell().hash(&mut h);
    draft.search_rev().hash(&mut h);
    draft.with_vim(|v| {
        let on = v.is_enabled();
        on.hash(&mut h);
        if on {
            std::mem::discriminant(&v.mode()).hash(&mut h);
            matches!(v.pending(), VimPending::Operator(_)).hash(&mut h);
        }
    });
    h.finish()
}

pub(super) fn draft_listenable<S>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
) -> Rc<impl Listenable + 'static> {
    let _ = Provider::<DraftTick>::maybe_of(cx, true);
    ui.composer.listenable()
}

// COMPAT(sp-slot): FooterSlot::composer props & FooterActions pass-through until `sp-slot`
// drops footer props from `session/session/slot.rs`.

#[derive(Clone, PartialEq)]
struct CompatSlot {
    composer_node: FocusNode,
    on_search_changed: Handler<Rc<str>>,
    shortcuts: bool,
    hint_override: Option<Vec<(String, String)>>,
}

pub struct ComposerSlot(AnyWidget);

impl From<ComposerSlot> for AnyWidget {
    fn from(slot: ComposerSlot) -> AnyWidget {
        slot.0
    }
}

pub(super) fn composer_slot(
    ui: Rc<ThreadUi>,
    composer_node: FocusNode,
    on_search_changed: Handler<Rc<str>>,
    shortcuts: bool,
    hint_override: Option<Vec<(String, String)>>,
) -> ComposerSlot {
    let tick = DraftTick(draft_rev(&ui.draft));
    let ctx = CompatSlot {
        composer_node,
        on_search_changed,
        shortcuts,
        hint_override,
    };
    ComposerSlot(
        Provider::value(ctx)
            .update_should_notify(|old, new| old != new)
            .child(
                Provider::value(tick)
                    .update_should_notify(|old, new| old != new)
                    .child(FooterSlot::new(ui)),
            )
            .into(),
    )
}

pub(super) fn search_hooks<S>(cx: &mut Cx<'_, S>) -> Option<(FocusNode, Handler<Rc<str>>)> {
    Provider::<CompatSlot>::maybe_of(cx, true)
        .map(|s| (s.composer_node.clone(), s.on_search_changed.clone()))
}

pub(super) fn shortcuts<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<CompatSlot>::maybe_of(cx, true).is_some_and(|s| s.shortcuts)
}

pub(super) fn hint_override<S>(cx: &mut Cx<'_, S>) -> Option<Vec<(String, String)>> {
    Provider::<CompatSlot>::maybe_of(cx, true).and_then(|s| s.hint_override.clone())
}

/// Deprecated pass-through retained only until `sp-slot` deletes its call in `session/slot.rs`.
#[derive(Clone, PartialEq)]
pub struct FooterActions {
    pub on_queue: Handler<()>,
    pub on_warnings: Handler<()>,
    pub on_close: Handler<()>,
    pub child: AnyWidget,
}

impl_widget!(stateless eq FooterActions);

impl StatelessWidget for FooterActions {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        self.child.clone()
    }
}

// COMPAT(sp-composer): standalone `Footer`, `Line`, `Compat*`, and `Timed` for
// `composer/{alone,plain}.rs` and `footer/entries.rs`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Passive,
    Quit,
    EscIdle,
    EscPrimed,
    Close,
}

#[derive(Clone)]
pub struct Footer {
    pub line: Line,
    pub agents: bool,
    pub draft_empty: bool,
    pub shell: bool,
    pub vim: Option<VimMode>,
    pub hint_override: Option<Vec<(String, String)>>,
    pub flash: Option<Flash>,
    pub on_queue: Option<Handler<()>>,
    pub on_warnings: Option<Handler<()>>,
    pub on_close: Option<Handler<()>>,
}

impl PartialEq for Footer {
    fn eq(&self, other: &Footer) -> bool {
        self.line == other.line
            && self.agents == other.agents
            && self.draft_empty == other.draft_empty
            && self.shell == other.shell
            && self.vim == other.vim
            && self.hint_override == other.hint_override
            && self.flash == other.flash
            && self.on_queue == other.on_queue
            && self.on_warnings == other.on_warnings
            && self.on_close == other.on_close
    }
}

impl_widget!(stateless eq Footer);

fn none() -> AnyWidget {
    SizedBox::shrink().into()
}

fn running(cx: &mut Cx<'_>) -> bool {
    select::<ThreadModel, bool, _>(cx, |thread| thread.is_running())
}

#[derive(Clone, PartialEq)]
struct CompatAgents(bool);
impl_widget!(stateless eq CompatAgents);
impl StatelessWidget for CompatAgents {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.0 || !select::<ScreenStates, bool, _>(cx, |s| s.chat.facts.agents_navigation) {
            return none();
        }
        let pages = l10n::of(cx).pages;
        Adaptive::new(
            [key_hint(
                (pages.key_agents, pages.hint_agents),
                &Tokens::of(cx),
            )],
            Give {
                keep: 20,
                steps: &[8],
                ..Give::default()
            },
        )
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct CompatShortcuts(bool);
impl_widget!(stateless eq CompatShortcuts);
impl StatelessWidget for CompatShortcuts {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.0 {
            return none();
        }
        let pages = l10n::of(cx).pages;
        Adaptive::new(
            [key_hint(
                (pages.key_shortcuts, pages.hint_shortcuts),
                &Tokens::of(cx),
            )],
            Give {
                keep: 10,
                steps: &[1],
                ..Give::default()
            },
        )
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct CompatQueue(bool);
impl_widget!(stateless eq CompatQueue);
impl StatelessWidget for CompatQueue {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.0 || !running(cx) {
            return none();
        }
        let (tokens, own) = (Tokens::of(cx), strings::of(cx));
        Adaptive::new(
            [
                key_hint((own.queue_key, own.queue_long.trim_start()), &tokens),
                key_hint((own.queue_key, own.queue_short.trim_start()), &tokens),
            ],
            Give {
                keep: 130,
                steps: &[6],
                line: 1,
                essential: true,
                ..Give::default()
            },
        )
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct CompatShell(bool);
impl_widget!(stateless eq CompatShell);
impl StatelessWidget for CompatShell {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if !self.0 {
            return none();
        }
        Adaptive::new(
            [Text::rich_line(vec![Span::styled(
                composer_strings::of(cx).shell_mode,
                Tokens::of(cx).shell(),
            )])
            .into()],
            Give {
                end: true,
                keep: 110,
                essential: true,
                ..Give::default()
            },
        )
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct CompatVim(Option<VimMode>);
impl_widget!(stateless eq CompatVim);
impl StatelessWidget for CompatVim {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some(mode) = self.0 else { return none() };
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let (text, style) = match mode {
            VimMode::Normal => (own.vim_normal, tokens.accent()),
            VimMode::Insert => (own.vim_insert, tokens.success()),
            VimMode::Replace => (own.vim_replace, tokens.info()),
        };
        Adaptive::new(
            [Text::rich_line(vec![Span::styled(text, style)]).into()],
            Give {
                end: true,
                keep: 100,
                essential: true,
                ..Give::default()
            },
        )
        .into()
    }
}

#[derive(Clone, PartialEq)]
enum Meter {
    Left(i64),
    Used(i64),
    Unknown,
}

#[derive(Clone, PartialEq)]
struct CompatContext(bool);
impl_widget!(stateless eq CompatContext);
impl StatelessWidget for CompatContext {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let free = !self.0
            && select::<ScreenStates, bool, _>(cx, |s| {
                s.chat.status.items.as_ref().is_some_and(Vec::is_empty)
                    && s.chat.facts.side_label.is_none()
                    && s.chat.facts.side.is_none()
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
        Adaptive::new(
            [Text::rich_line(vec![Span::styled(text, Tokens::of(cx).dim())]).into()],
            Give {
                end: true,
                keep: 50,
                line: 1,
                inset: 1,
                ..Give::default()
            },
        )
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct CompatWarnings(bool);
impl_widget!(stateless eq CompatWarnings);
impl StatelessWidget for CompatWarnings {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let count = select::<ScreenStates, usize, _>(cx, |states| states.dialogs.retained.len());
        if count == 0 || !(self.0 || !running(cx)) {
            return none();
        }
        let (own, tokens) = (strings::of(cx), Tokens::of(cx));
        let (dim, accent) = (tokens.dim(), tokens.warning());
        let badge = own.warning_badge.trim_end();
        let f2_label = own.warning_key;
        let bare: AnyWidget = KeyHintsBar::from_pairs([("f2", count.to_string())])
            .key_label(move |_| badge.to_owned())
            .key_style(dim.clone())
            .hint_style(accent.clone())
            .pressable(true)
            .into();
        let full: AnyWidget = Row::new()
            .main_axis_size(MainAxisSize::Min)
            .child(
                KeyHintsBar::from_pairs([("f2", own.warnings(count))])
                    .key_label(move |_| badge.to_owned())
                    .key_style(dim.clone())
                    .hint_style(accent)
                    .pressable(true),
            )
            .child(Text::rich_line(vec![Span::styled(SEPARATOR, dim.clone())]))
            .child(key_hint(
                (own.warning_key, own.warning_view.trim_start()),
                &tokens,
            ))
            .into();
        let compact: AnyWidget = Row::new()
            .main_axis_size(MainAxisSize::Min)
            .child(bare.clone())
            .child(Text::rich_line(vec![Span::styled(SEPARATOR, dim)]))
            .child(
                KeyHintsBar::from_pairs([("f2", "")])
                    .show_unhinted(true)
                    .key_label(move |_| f2_label.to_owned())
                    .key_style(tokens.bold())
                    .pressable(true),
            )
            .into();
        Adaptive::new(
            [full, compact, bare],
            Give {
                end: true,
                keep: 60,
                steps: &[3, 7],
                line: 1,
                ..Give::default()
            },
        )
        .into()
    }
}

fn compat_modes(footer: &Footer) -> Vec<AnyWidget> {
    vec![
        AgentName.into(),
        CompatShell(footer.shell).into(),
        CompatVim(footer.vim).into(),
        Plan.into(),
        Goal.into(),
        Ide.into(),
        Voice.into(),
        CompatContext(footer.shell).into(),
    ]
}

fn flash_row<S>(
    cx: &mut Cx<'_, S>,
    flash: Option<&Flash>,
    hint_override: Option<&[(String, String)]>,
    modes: Vec<AnyWidget>,
    fallback: AnyWidget,
) -> AnyWidget {
    let tokens = Tokens::of(cx);
    let spans = match (flash, hint_override) {
        (Some(flash), _) => vec![match flash.tone {
            Tone::Plain => Span::new(flash.text.clone()),
            Tone::Error => Span::styled(flash.text.clone(), tokens.error()),
        }],
        (None, Some(items)) => override_spans(cx, items),
        (None, None) => return fallback,
    };
    let lead = (!spans.is_empty()).then(|| {
        Adaptive::new(
            [Text::rich_line(spans).into()],
            Give {
                keep: 200,
                cut: true,
                ..Give::default()
            },
        )
        .into()
    });
    let row = AdaptiveRow::new(
        Text::line(SEPARATOR).style(tokens.dim()),
        lead.into_iter().chain(modes),
    );
    indented(cx, row.into())
}

fn transient<S>(cx: &mut Cx<'_, S>, spans: Vec<Span>) -> AnyWidget {
    indented(
        cx,
        Text::rich_line(spans)
            .max_lines(Some(1))
            .overflow(TextOverflow::Clip)
            .into(),
    )
}

fn body_of<S: 'static>(cx: &mut Cx<'_, S>, footer: &Footer) -> AnyWidget {
    let (tokens, own) = (Tokens::of(cx), strings::of(cx));
    match footer.line {
        Line::Passive => {
            let mut children: Vec<AnyWidget> = vec![
                CompatAgents(footer.agents && footer.draft_empty).into(),
                CompatShortcuts(footer.draft_empty).into(),
                CompatQueue(!footer.draft_empty && !footer.shell).into(),
                Side.into(),
            ];
            children.extend(compat_modes(footer));
            children.push(CompatWarnings(footer.draft_empty).into());
            indented(
                cx,
                AdaptiveRow::new(Text::line(SEPARATOR).style(tokens.dim()), children).into(),
            )
        }
        Line::Close => close_hint(cx),
        Line::Quit => transient(
            cx,
            vec![
                Span::styled(own.key_ctrl_c, tokens.bold()),
                Span::styled(own.quit_again, tokens.dim()),
            ],
        ),
        Line::EscIdle => transient(
            cx,
            vec![
                Span::styled(own.esc_key, tokens.bold()),
                Span::styled(own.esc_between, tokens.dim()),
                Span::styled(own.esc_key, tokens.bold()),
                Span::styled(own.esc_idle_rest, tokens.dim()),
            ],
        ),
        Line::EscPrimed => esc_primed_line(cx),
    }
}

impl StatelessWidget for Footer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let body = body_of(cx, self);
        let modes = if self.line == Line::Passive {
            compat_modes(self)
        } else {
            Vec::new()
        };
        flash_row(
            cx,
            self.flash.as_ref(),
            self.hint_override.as_deref(),
            modes,
            body,
        )
    }
}

#[derive(Clone, PartialEq)]
pub struct Timed {
    pub footer: Footer,
}

impl_widget!(stateful eq Timed);

pub struct TimedState {
    live: Option<u64>,
    spent: Option<u64>,
    timer: Option<Timer>,
}

impl StatefulWidget for Timed {
    type State = TimedState;
    fn create_state(&self) -> TimedState {
        TimedState {
            live: None,
            spent: None,
            timer: None,
        }
    }
}

impl TimedState {
    fn arm(&mut self, w: &Timed, cx: &mut Cx<'_, Self>) {
        let Some(flash) = &w.footer.flash else {
            return;
        };
        let epoch = flash.epoch;
        if self.live == Some(epoch) || self.spent == Some(epoch) {
            return;
        }
        if let Some(old) = self.timer.take() {
            old.cancel();
        }
        self.live = Some(epoch);
        if let Some(binding) = AppBinding::maybe_of(cx) {
            self.timer = Some(binding.start_timer(flash.lasts, cx.map(move |()| epoch)));
        }
    }
}

impl State for TimedState {
    type Widget = Timed;
    type Msg = u64;

    fn init_state(&mut self, w: &Timed, cx: &mut Cx<'_, Self>) {
        self.arm(w, cx);
    }

    fn did_update_widget(&mut self, _: &Timed, w: &Timed, cx: &mut Cx<'_, Self>) {
        self.arm(w, cx);
    }

    fn dispose(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, epoch: u64, _: &Timed, _: &mut Cx<'_, Self>) -> Rebuild {
        if self.live == Some(epoch) {
            self.live = None;
            self.spent = Some(epoch);
            self.timer = None;
            return Rebuild::Yes;
        }
        Rebuild::No
    }

    fn build(&self, w: &Timed, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let active = w
            .footer
            .flash
            .as_ref()
            .filter(|f| Some(f.epoch) == self.live);
        let body = body_of(cx, &w.footer);
        let modes = if w.footer.line == Line::Passive {
            compat_modes(&w.footer)
        } else {
            Vec::new()
        };
        flash_row(cx, active, w.footer.hint_override.as_deref(), modes, body)
    }
}
