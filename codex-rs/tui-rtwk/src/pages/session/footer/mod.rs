//! The footer under the composer (oracle `bottom_pane/footer.rs`,
//! `chat_composer/passive_hints.rs`): an `AdaptiveRow` of self-selecting indicator leaves
//! (`indicators.rs`) wrapped in one live timed `Lead` (`flash.rs`), composed inside [`FooterSlot`]
//! (`slot.rs`). Clicks on key hints press their advertised key (`KeyHintsBar::pressable(true)`).

mod compat;
pub use compat::{Footer, FooterActions, Line, Timed};
mod effort;
mod effort_frames;
pub use effort::{Aura, Effort, Prompt};
pub mod entries;
mod flash;
pub use flash::{Flash, Tone};
mod indicators;
mod slot;
pub use slot::FooterSlot;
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
use rtwk::{AnyWidget, Cx};

use codex_tui_core::keymap::actions::COMPOSER_TOGGLE_SHORTCUTS;

use crate::app::theme::Tokens;
use crate::widgets::adaptive_row::{Adaptive, AdaptiveRow, Give};
use crate::widgets::status_line::SEPARATOR;
use crate::widgets::thread_ui::ThreadUi;

use indicators::{
    AgentName, Agents, Context, Goal, Ide, Plan, Queue, Shell, Shortcuts, Side, Vim, Voice,
    Warnings,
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
        Adaptive::new(
            long.into_iter().chain([short]),
            Give {
                cut: true,
                ..Give::default()
            },
        )
        .into(),
    )
}

/// `esc again to edit previous message` (`Line::EscPrimed`).
pub(super) fn esc_primed_line<S>(cx: &mut Cx<'_, S>) -> AnyWidget {
    let (tokens, own) = (Tokens::of(cx), strings::of(cx));
    indented(
        cx,
        Text::rich_line(vec![
            Span::styled(own.esc_key, tokens.bold()),
            Span::styled(own.esc_primed_rest, tokens.dim()),
        ])
        .max_lines(Some(1))
        .overflow(TextOverflow::Clip)
        .into(),
    )
}
