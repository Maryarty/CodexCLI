//! The footer under the composer (oracle `bottom_pane/footer.rs`,
//! `chat_composer/passive_hints.rs`): the passive hints (`← for agents`,
//! `? for shortcuts`, `tab to queue message`, the context meter, the warning
//! notice), or one transient line (the quit reminder, the Esc hint, the close
//! hint of the shortcut overlay).
//!
//! The passive row is a composition of self-selecting indicator widgets (`indicators.rs`) in an
//! `AdaptiveRow` (`widgets/adaptive_row.rs`): each indicator selects what it says (`select` with
//! `eq`), listens to the composer controller directly, and names how it gives way; the row asks
//! their widths and takes the oracle's steps in layout. A usage change rebuilds `Context` alone.
//! Clicks on `Queue`, `Warnings`, and `Close` use `GestureDetector` → `Actions::maybe_invoke`.
//!
//! In the Session Page, [`FooterSlot`] (`slot.rs`) owns the whole slot under the composer
//! (`ListenableBuilder(find) → FindBar | Footer`) with zero footer props passed from the page.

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

use rtwk::focus::Intent;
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
    AgentName, Agents, AgentsHost, Context, DraftEmpty, FooterTap, Goal, Ide, Plan, Queue, Shell,
    Shortcuts, Side, Vim, Voice, Warnings, line, tappable,
};
use slot::DraftStamp;

/// Intent invoked when clicking the `tab to queue` footer indicator (`GestureDetector`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueDraftIntent;
impl Intent for QueueDraftIntent {}

/// Intent invoked when clicking the `⚠ N warnings · f2 to view` footer indicator (`GestureDetector`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenWarningsIntent;
impl Intent for OpenWarningsIntent {}

/// Intent invoked when clicking the `? / esc close` shortcut overlay hint (`GestureDetector`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseShortcutsIntent;
impl Intent for CloseShortcutsIntent {}

/// What the footer row says (`FooterMode`, bar the history search that owns
/// the footer in the page).
///
/// The oracle compiles the double-press quit shortcut out
/// (`DOUBLE_PRESS_QUIT_SHORTCUT_ENABLED = false`, `bottom_pane/mod.rs`): the
/// first Ctrl+C interrupts or quits, so `Quit` is a line the footer can draw
/// (its snapshots do) and the page never shows. `EscIdle` is the composer's own
/// answer to an Esc the backtrack did not take; the page's Esc always primes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// The passive hints: navigation, actions, indicators.
    Passive,
    /// `⌃c again to quit`.
    Quit,
    /// `esc esc to edit previous message`.
    EscIdle,
    /// `esc again to edit previous message`: backtrack is primed.
    EscPrimed,
    /// The shortcut overlay is open: how to close it (`close_hint`).
    Close,
}

/// Cells the footer starts in (`FOOTER_INDENT_COLS`).
const INDENT: i32 = 2;
/// The clear cell at the right edge (`hint_area`).
const RIGHT_CLEAR: i32 = 1;

/// Shared renderer for both the Session Page's prop-free [`FooterSlot`] and the standalone
/// [`Footer`] compatibility wrapper used by `composer/{alone,plain}.rs`.
#[derive(Clone, PartialEq)]
struct FooterBody {
    line: Line,
    agents: AgentsHost,
    draft: DraftEmpty,
    shell: bool,
    vim: Option<VimMode>,
    hint_override: Option<Vec<(String, String)>>,
    flash: Option<Flash>,
    /// Optional legacy handlers for standalone harnesses without an `Actions` layer.
    on_queue: Option<Handler<()>>,
    on_warnings: Option<Handler<()>>,
    on_close: Option<Handler<()>>,
}

impl FooterBody {
    /// Builds the Session Page's footer body directly from `ui` and its draft stamp: no footer
    /// props or tap handlers are passed from `session/slot.rs`.
    fn session(
        ui: &ThreadUi,
        stamp: DraftStamp,
        line: Line,
        hint_override: Option<Vec<(String, String)>>,
    ) -> FooterBody {
        FooterBody {
            line,
            agents: AgentsHost::Session {
                composer: ui.composer.clone(),
                draft: ui.draft.clone(),
                shell: stamp.shell,
                vim_agents_key: (stamp.vim_normal, stamp.vim_operator),
            },
            draft: DraftEmpty::Live {
                composer: ui.composer.clone(),
                shell: stamp.shell,
            },
            shell: stamp.shell,
            vim: stamp.vim,
            hint_override,
            flash: None,
            on_queue: None,
            on_warnings: None,
            on_close: None,
        }
    }

    fn from_legacy(footer: &Footer) -> FooterBody {
        FooterBody {
            line: footer.line,
            agents: AgentsHost::Fixed(footer.agents && footer.draft_empty),
            draft: DraftEmpty::Fixed(footer.draft_empty),
            shell: footer.shell,
            vim: footer.vim,
            hint_override: footer.hint_override.clone(),
            flash: footer.flash.clone(),
            on_queue: footer.on_queue.clone(),
            on_warnings: footer.on_warnings.clone(),
            on_close: footer.on_close.clone(),
        }
    }

    /// The indicators of the right side, in reading order.
    fn modes(&self) -> Vec<AnyWidget> {
        vec![
            AgentName.into(),
            Shell(self.shell).into(),
            Vim(self.vim).into(),
            Plan.into(),
            Goal.into(),
            Ide.into(),
            Voice.into(),
            Context(self.shell).into(),
        ]
    }

    /// The passive hints in the oracle's order of `passive_hints`: navigation and actions at the
    /// left, the indicators at the right.
    fn hints(&self) -> Vec<AnyWidget> {
        let queue = Queue {
            draft: self.draft.clone(),
            shell: self.shell,
            on_tap: self.on_queue.clone(),
        };
        let warnings = Warnings {
            draft: self.draft.clone(),
            on_tap: self.on_warnings.clone(),
        };
        let mut hints: Vec<AnyWidget> = vec![
            Agents(self.agents.clone()).into(),
            Shortcuts(self.draft.clone()).into(),
            queue.into(),
            Side.into(),
        ];
        hints.extend(self.modes());
        hints.push(warnings.into());
        hints
    }

    /// How to close the shortcut overlay (`close_hint`): the toggle's key from the keymap, ` / `,
    /// `esc`, ` close`; just `esc close` while the toggle is unbound or the whole does not fit.
    fn close(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let (tokens, own) = (Tokens::of(cx), strings::of(cx));
        let key = crate::keymap::label(&crate::keymap::keymap(cx), COMPOSER_TOGGLE_SHORTCUTS);
        let dim = |text: &'static str| Span::styled(text, tokens.dim());
        let esc_close = [dim(own.esc_key), dim(own.close_rest)];
        // a tap on the hint closes the overlay via GestureDetector → CloseShortcutsIntent (ADR-011)
        let spelling = |spans: Vec<Span>| tappable(spans, FooterTap::Close, self.on_close.clone());
        let long = key.map(|key| {
            let toggle = [Span::styled(key, tokens.dim()), dim(own.close_between)];
            spelling(toggle.into_iter().chain(esc_close.clone()).collect())
        });
        Adaptive::new(long.into_iter().chain([spelling(esc_close.to_vec())]))
            .cut()
            .into()
    }
}

impl_widget!(stateless eq FooterBody);

impl StatelessWidget for FooterBody {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let own = strings::of(cx);
        let separator = Text::line(SEPARATOR).style(tokens.dim());
        // the rows the host leaves the footer; it takes two only when its width calls for them
        let rows = Provider::<FooterRows>::maybe_of(cx, true).map_or(UNBOUNDED, |rows| rows.0);
        let indented = |row: AnyWidget| -> AnyWidget {
            let room = BoxConstraints::new(0, UNBOUNDED, 0, rows);
            Padding::new(
                EdgeInsets::only(INDENT, 0, RIGHT_CLEAR, 0),
                ConstrainedBox::new(room, row),
            )
            .into()
        };
        // the flash wins over the hint override, both over the line
        let lead = match (&self.flash, &self.hint_override) {
            (Some(flash), _) => Some(vec![match flash.tone {
                Tone::Plain => Span::new(flash.text.clone()),
                Tone::Error => Span::styled(flash.text.clone(), tokens.error()),
            }]),
            (None, Some(items)) => Some(
                items
                    .iter()
                    .enumerate()
                    .flat_map(|(index, (key, label))| {
                        let between = (index > 0).then(|| Span::styled(SEPARATOR, tokens.dim()));
                        let what = [own.key_gap, label.as_str()].concat();
                        let item = [
                            Span::styled(key.clone(), tokens.bold()),
                            Span::styled(what, tokens.dim()),
                        ];
                        between.into_iter().chain(item)
                    })
                    .collect(),
            ),
            (None, None) => None,
        };
        if let Some(lead) = lead {
            // the lead takes the left side and is cut at the edge; the indicators of the right
            // side stay beside it whole, or not at all (`can_show_left_with_context`)
            let text = (!lead.is_empty()).then(|| Adaptive::new([line(lead)]).keep(2).cut().into());
            let right = (self.line == Line::Passive).then(|| {
                let modes = AdaptiveRow::new(separator.clone(), self.modes());
                Adaptive::new([modes.into()]).end().keep(1).into()
            });
            let row = AdaptiveRow::new(separator, text.into_iter().chain(right));
            return indented(row.into());
        }
        let transient = |spans: Vec<Span>| -> AnyWidget {
            indented(
                Text::rich_line(spans)
                    .max_lines(Some(1))
                    .overflow(TextOverflow::Clip)
                    .into(),
            )
        };
        let (key, dim) = (tokens.bold(), tokens.dim());
        match self.line {
            Line::Passive => {
                let row = AdaptiveRow::new(separator, self.hints());
                indented(row.into())
            }
            Line::Close => indented(self.close(cx)),
            Line::Quit => transient(vec![
                Span::styled(own.key_ctrl_c, key),
                Span::styled(own.quit_again, dim),
            ]),
            Line::EscIdle => transient(vec![
                Span::styled(own.esc_key, key.clone()),
                Span::styled(own.esc_between, dim.clone()),
                Span::styled(own.esc_key, key),
                Span::styled(own.esc_idle_rest, dim),
            ]),
            Line::EscPrimed => transient(vec![
                Span::styled(own.esc_key, key),
                Span::styled(own.esc_primed_rest, dim),
            ]),
        }
    }
}

/// Standalone footer compatibility wrapper for `composer/{alone,plain}.rs` (owned by
/// `sp-composer`) and debug entries. SessionPage uses [`FooterSlot`] directly with no footer props.
#[derive(Clone)]
pub struct Footer {
    pub line: Line,
    /// The agents page is reachable: the first hint is its key.
    pub agents: bool,
    /// The draft is empty (shell mode's `!` counts as content).
    pub draft_empty: bool,
    /// The composer is in shell mode.
    pub shell: bool,
    /// The draft's Vim mode, none with Vim off.
    pub vim: Option<VimMode>,
    /// `set_footer_hint_override`: `(key, label)` items that take the left
    /// side from the passive hints.
    pub hint_override: Option<Vec<(String, String)>>,
    /// `show_footer_flash`: a line over the hint override; `Timed` ends it.
    pub flash: Option<Flash>,
    /// A tap on the queue hint.
    pub on_queue: Option<Handler<()>>,
    /// A tap on the warning notice.
    pub on_warnings: Option<Handler<()>>,
    /// A tap on the close hint of the shortcut overlay.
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

impl StatelessWidget for Footer {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        FooterBody::from_legacy(self).into()
    }
}
