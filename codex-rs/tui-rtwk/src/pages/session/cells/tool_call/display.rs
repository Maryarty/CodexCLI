//! The scrollback spelling of a standard MCP call (oracle `mcp.rs`
//! `render_hyperlink_lines`, display mode): `Called` and the whole invocation
//! on one row when it fits the room, else `Called` alone and the invocation
//! wrapped under `└ ` with a four-column hanging indent; under it the result's
//! bounded preview (three rows, then the count of the lines behind them and
//! the transcript hint). A code-mode call keeps its compact title
//! (`tool_call.rs` `inline_preview`). The inline viewport draws every call
//! this way, the owned transcript the compact preview.
//!
//! One [`Plan`] holds the rows; the cell paints it with the theme (`rows`)
//! and the text contract reads it without one (`texts`).

use rtwk::AnyWidget;
use rtwk::style::{Attrs, Span};
use rtwk::text::TextWrap;
use rtwk::widgets::Text;

use codex_tui_core::threads::{McpCall, McpResultKind};

use crate::app::theme::Tokens;
use crate::pages::session::strings::INLINE_GAP;

use super::super::strings::{INVOCATION_CLOSE, INVOCATION_DOT, INVOCATION_OPEN, Strings};
use super::super::text::{Part, Room};
use super::super::tool_rows::{BRANCH, BULLET, Rows, glyph_row, result_row};
use super::{environment_suffix, expanded_verb, inline_preview, invocation_inline, result_parts};

/// The hanging indent of a wrapped invocation after `└ ` (four cells past the branch).
const HANGING_INDENT: u16 = 4;

/// Whether a call draws as the display form: any standard call of the inline viewport.
pub(in crate::pages::session) fn applies(call: &McpCall, inline: bool) -> bool {
    inline && call.result_kind() == McpResultKind::Standard
}

pub(super) struct Plan {
    verb: &'static str,
    /// `server.tool(arguments)`.
    invocation: String,
    /// The invocation shares the verb's row.
    beside: bool,
    /// The bounded preview of the result, one string per row.
    result: Vec<String>,
}

/// The rows of `call` in `room` (the room inside the bullet's column).
pub(super) fn plan(call: &McpCall, strings: &Strings, room: Room) -> Plan {
    let verb = expanded_verb(call, strings);
    let args = call.arguments.to_string();
    let env = environment_suffix(call, strings);
    let invocation = format!(
        "{}{INVOCATION_DOT}{}{INVOCATION_OPEN}{args}{INVOCATION_CLOSE}{}",
        call.server,
        call.tool,
        env.as_deref().unwrap_or_default(),
    );
    let beside = invocation_inline(call, &args, env.as_deref(), verb, room);
    Plan {
        verb,
        invocation,
        beside,
        result: inline_preview(call, strings, room.after(BRANCH)).rows,
    }
}

/// The invocation, painted: the server and the tool in the accent, the arguments and environment dim.
fn invocation_spans(call: &McpCall, strings: &Strings, tokens: &Tokens) -> Vec<Span> {
    let dim = tokens.dim().attrs(Attrs::DIM);
    let mut spans = vec![
        Span::styled(call.server.clone(), tokens.accent()),
        Span::new(INVOCATION_DOT),
        Span::styled(call.tool.clone(), tokens.accent()),
        Span::new(INVOCATION_OPEN),
        Span::styled(call.arguments.to_string(), dim.clone()),
        Span::new(INVOCATION_CLOSE),
    ];
    if let Some(env) = environment_suffix(call, strings) {
        spans.push(Span::styled(env, dim));
    }
    spans
}

/// The cell's rows, painted; no control (the inline viewport has none).
pub(super) fn rows(call: &McpCall, plan: &Plan, strings: &Strings, tokens: &Tokens) -> Rows {
    let dim = tokens.dim().attrs(Attrs::DIM);
    let spans = invocation_spans(call, strings, tokens);
    let mut body: Vec<AnyWidget> = Vec::new();
    let header: AnyWidget = if plan.beside {
        let mut header = vec![
            Span::styled(plan.verb, tokens.bold()),
            Span::new(INLINE_GAP),
        ];
        header.extend(spans);
        Text::rich(header).into()
    } else {
        body.push(glyph_row(
            BRANCH,
            Text::rich(spans)
                .wrap(TextWrap::Word)
                .continuation_indent(HANGING_INDENT)
                .into(),
            dim,
        ));
        Text::line(plan.verb).style(tokens.bold()).into()
    };
    let first = usize::from(!plan.beside);
    for (index, text) in plan.result.iter().enumerate() {
        body.push(result_row(index + first, text.clone(), tokens));
    }
    Rows {
        mark: super::mcp_mark(call, tokens),
        header,
        body,
        disclosure: None,
    }
}

/// The parts of the cell as [`rows`] mounts them, in tree order (`text_contract`).
pub(super) fn texts(plan: &Plan, room: Room) -> Vec<Part> {
    let mut parts = vec![Part::gutter(BULLET)];
    if plan.beside {
        parts.push(Part::text(format!(
            "{}{INLINE_GAP}{}",
            plan.verb, plan.invocation
        )));
    } else {
        parts.push(Part::text(plan.verb));
        parts.push(Part::gutter(BRANCH));
        parts.push(Part::text(plan.invocation.clone()));
    }
    let first = usize::from(!plan.beside);
    for (index, text) in plan.result.iter().enumerate() {
        result_parts(index + first, text.clone(), Some(room), &mut parts);
    }
    parts
}
