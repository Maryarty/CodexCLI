//! The footer under the composer (oracle `bottom_pane/footer.rs`,
//! `chat_composer/passive_hints.rs`): an `AdaptiveRow` of self-selecting indicator leaves
//! (`indicators.rs`) wrapped in one timed `Lead` (`flash.rs`), composed inside [`FooterSlot`]
//! (`slot.rs`). Clicks on key hints press their advertised key (`KeyHintsBar::pressable(true)` /
//! `GestureDetector` pressing `f2`).

mod effort;
mod effort_frames;
pub use effort::{Aura, Effort, Prompt};
pub mod entries;
mod flash;
pub use flash::{Flash, Timed, Tone};
mod indicators;
mod slot;
pub use slot::{FooterActions, FooterSlot};
mod sparkle;
pub use sparkle::Sparkle;
mod status_rows;
use status_rows::FooterRows;
pub use status_rows::StatusRows;
pub(crate) mod strings;

use std::rc::Rc;

use rtwk::controls::KeyHintsBar;
use rtwk::layout::{BoxConstraints, ConstrainedBox, EdgeInsets, Padding, UNBOUNDED};
use rtwk::provider::Provider;
use rtwk::style::Span;
use rtwk::text::TextOverflow;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, StatelessWidget, impl_widget};

use codex_tui_core::keymap::actions::COMPOSER_TOGGLE_SHORTCUTS;
use codex_tui_core::kit::vim::VimMode;

use crate::app::theme::Tokens;
use crate::widgets::adaptive_row::{Adaptive, AdaptiveRow};
use crate::widgets::status_line::SEPARATOR;
use crate::widgets::thread_ui::ThreadUi;

use indicators::{
    AgentName, Agents, Context, Goal, Ide, Plan, Queue, Shell, Shortcuts, Side, Vim, Voice,
    Warnings, agents_view, context_view, queue_view, shell_view, shortcuts_view, vim_view,
    warnings_view,
};

/// Cells the footer starts in (`FOOTER_INDENT_COLS`).
const INDENT: i32 = 2;
/// The clear cell at the right edge (`hint_area`).
const RIGHT_CLEAR: i32 = 1;

/// Indents `row` within the vertical budget provided by `StatusRows`.
pub(super) fn indented<S>(cx: &mut Cx<'_, S>, row: AnyWidget) -> AnyWidget {
    let rows = Provider::<FooterRows>::maybe_of(cx, true).map_or(UNBOUNDED, |rows| rows.0);
    Padding::new(
        EdgeInsets::only(INDENT, 0, RIGHT_CLEAR, 0),
        ConstrainedBox::new(BoxConstraints::new(0, UNBOUNDED, 0, rows), row),
    )
    .into()
}

/// The right-side mode indicators for `ui`, in reading order.
pub(super) fn live_modes(ui: &Rc<ThreadUi>) -> Vec<AnyWidget> {
    vec![
        AgentName.into(),
        Shell(ui.clone()).into(),
        Vim(ui.clone()).into(),
        Plan.into(),
        Goal.into(),
        Ide.into(),
        Voice.into(),
        Context(ui.clone()).into(),
    ]
}

/// The passive footer row for `ui`: `AdaptiveRow` over self-selecting leaves.
pub(super) fn passive_row<S>(cx: &mut Cx<'_, S>, ui: &Rc<ThreadUi>) -> AnyWidget {
    let sep = Text::line(SEPARATOR).style(Tokens::of(cx).dim());
    let mut children: Vec<AnyWidget> = vec![
        Agents(ui.clone()).into(),
        Shortcuts(ui.clone()).into(),
        Queue(ui.clone()).into(),
        Side.into(),
    ];
    children.extend(live_modes(ui));
    children.push(Warnings(ui.clone()).into());
    indented(cx, AdaptiveRow::new(sep, children).into())
}

/// How to close the shortcut overlay (`close_hint`): `? / esc close`, collapsing to `esc close`.
/// Clicking presses `escape` (`KeyHintsBar::pressable(true)`, ADR-011).
pub(super) fn close_hint<S: 'static>(cx: &mut Cx<'_, S>) -> AnyWidget {
    let (tokens, own) = (Tokens::of(cx), strings::of(cx));
    let key = crate::keymap::label(&crate::keymap::keymap(cx), COMPOSER_TOGGLE_SHORTCUTS);
    let hint = own.close_rest.trim_start();
    let form = |label: String| -> AnyWidget {
        KeyHintsBar::from_pairs([("escape", hint)])
            .key_label(move |_| label.clone())
            .key_style(tokens.dim())
            .hint_style(tokens.dim())
            .pressable(true)
            .into()
    };
    let long = key.map(|k| form(format!("{k}{}{}", own.close_between, own.esc_key)));
    let short = form(own.esc_key.to_owned());
    indented(
        cx,
        Adaptive::new(long.into_iter().chain([short])).cut().into(),
    )
}

/// `esc again to edit previous message` (`Line::EscPrimed`).
pub(super) fn esc_primed_line<S>(cx: &mut Cx<'_, S>) -> AnyWidget {
    let (tokens, own) = (Tokens::of(cx), strings::of(cx));
    transient(
        cx,
        vec![
            Span::styled(own.esc_key, tokens.bold()),
            Span::styled(own.esc_primed_rest, tokens.dim()),
        ],
    )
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

// ---- standalone compatibility for composer/{alone,plain}.rs & entries.rs ----
// Retained until `sp-composer` lands and migrates `composer/{alone,plain}.rs` (orchestrator decision).

/// Footer line modes for standalone harnesses (`composer/alone.rs`, `entries.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Passive,
    Quit,
    EscIdle,
    EscPrimed,
    Close,
}

/// Standalone compatibility `Footer` for `composer/{alone,plain}.rs` and `entries.rs`.
/// SessionPage uses [`FooterSlot`] directly with self-selecting leaves.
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

/// Tiny fixed-flag leaf adapters for the standalone compatibility `Footer`.
#[derive(Clone, PartialEq)]
struct CompatAgents(bool);
impl_widget!(stateless eq CompatAgents);
impl StatelessWidget for CompatAgents {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        agents_view(cx, self.0)
    }
}

#[derive(Clone, PartialEq)]
struct CompatShortcuts(bool);
impl_widget!(stateless eq CompatShortcuts);
impl StatelessWidget for CompatShortcuts {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        shortcuts_view(cx, self.0)
    }
}

#[derive(Clone, PartialEq)]
struct CompatQueue(bool);
impl_widget!(stateless eq CompatQueue);
impl StatelessWidget for CompatQueue {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        queue_view(cx, self.0)
    }
}

#[derive(Clone, PartialEq)]
struct CompatShell(bool);
impl_widget!(stateless eq CompatShell);
impl StatelessWidget for CompatShell {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        shell_view(cx, self.0)
    }
}

#[derive(Clone, PartialEq)]
struct CompatVim(Option<VimMode>);
impl_widget!(stateless eq CompatVim);
impl StatelessWidget for CompatVim {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        vim_view(cx, self.0)
    }
}

#[derive(Clone, PartialEq)]
struct CompatContext(bool);
impl_widget!(stateless eq CompatContext);
impl StatelessWidget for CompatContext {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        context_view(cx, self.0)
    }
}

#[derive(Clone, PartialEq)]
struct CompatWarnings(bool);
impl_widget!(stateless eq CompatWarnings);
impl StatelessWidget for CompatWarnings {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        warnings_view(cx, self.0)
    }
}

impl Footer {
    pub(super) fn compat_modes(&self) -> Vec<AnyWidget> {
        vec![
            AgentName.into(),
            CompatShell(self.shell).into(),
            CompatVim(self.vim).into(),
            Plan.into(),
            Goal.into(),
            Ide.into(),
            Voice.into(),
            CompatContext(self.shell).into(),
        ]
    }
}

impl StatelessWidget for Footer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (tokens, own) = (Tokens::of(cx), strings::of(cx));
        let body: AnyWidget = match self.line {
            Line::Passive => {
                let mut children: Vec<AnyWidget> = vec![
                    CompatAgents(self.agents && self.draft_empty).into(),
                    CompatShortcuts(self.draft_empty).into(),
                    CompatQueue(!self.draft_empty && !self.shell).into(),
                    Side.into(),
                ];
                children.extend(self.compat_modes());
                children.push(CompatWarnings(self.draft_empty).into());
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
        };
        if self.flash.is_some() || self.hint_override.is_some() {
            return flash::Lead {
                hint_override: self.hint_override.clone(),
                explicit_flash: self.flash.clone(),
                live: false,
                modes: if self.line == Line::Passive {
                    self.compat_modes()
                } else {
                    Vec::new()
                },
                child: body,
            }
            .into();
        }
        body
    }
}
