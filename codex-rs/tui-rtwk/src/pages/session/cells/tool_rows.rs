// cell: Item::Tool(_)
//! What the tool cells share: the parts a call contributes to its row, the row itself
//! ([`ToolRow`]: the bullet, the shared disclosure and the expanded flag, Flutter's
//! `ExpansionTile` state) and the dim `└` rows (oracle `exec_cell/render.rs` `prefix_lines`,
//! `mcp.rs`).

use std::sync::Arc;

use rtwk::gestures::ExcludeSelection;
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, Row};
use rtwk::provider::Provider;
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{DefaultTextStyle, TextOverflow, segmenter_of};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_rich::highlight::SyntaxTheme;

use crate::app::theme::Tokens;
use crate::pages::session::strings::{LINE_BREAK, MORE};
use crate::widgets::dots::dots_end;

use super::disclosure::{self, disclosing};
use super::dispatch::{CellEnv, Place, below};
use super::strings::Strings;
use super::text::Room;
use super::{computer_activity, exec, tool_call};
use codex_tui_core::threads::{Item, McpCall, ToolActivity, ToolKind};

/// What a cell draws with: the tables, the theme, and whether the rows are
/// the expanded ones (the transcript's detailed mode or a tap).
pub struct Env<'a> {
    pub strings: &'static Strings,
    pub tokens: &'a Tokens,
    pub detailed: bool,
    pub expanded: bool,
    pub inline: bool,
}

/// A call as the row draws it.
pub enum Parts {
    /// A cell with its own layout (no bullet of the row's), with the label
    /// of the control under it, if any.
    Plain(AnyWidget, Option<String>),
    Rows(Rows),
}

pub struct Rows {
    /// The bullet's style.
    pub mark: Style,
    pub header: AnyWidget,
    /// The preview rows, or the details when expanded.
    pub body: Vec<AnyWidget>,
    /// The control's label; `None` draws no control.
    pub disclosure: Option<String>,
}

/// The cells of the bullet and the blank after it (the row's gutter).
pub const BULLET_COLUMNS: i32 = 2;

/// The mark of a tool row (`ToolRow`'s first column).
pub const BULLET: &str = "\u{2022}";

/// The first row under a header (`branch_row`).
pub const BRANCH: &str = "\u{2514} ";

/// A row under a header: `└ ` first, a blank after (oracle `"  └ "` and
/// `"    "`, two cells of them are the bullet's column).
pub fn branch_row(index: usize, body: AnyWidget, marker: Style) -> AnyWidget {
    glyph_row(if index == 0 { BRANCH } else { "  " }, body, marker)
}

/// A row after `glyph` (`├ `, `└ ` or blanks).
pub fn glyph_row(glyph: &'static str, body: AnyWidget, marker: Style) -> AnyWidget {
    Row::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(ExcludeSelection::new(Text::line(glyph).style(marker)))
        .child(Expanded::new(1, body))
        .into()
}

/// One dim row of plain text, cut by `…` at the room's end (oracle
/// `clipped_line` over `detail.dim()`; the cut keeps the blanks before its
/// `…`, `dots_end`).
pub fn result_row(index: usize, text: impl Into<String>, tokens: &Tokens) -> AnyWidget {
    let dim = tokens.dim().attrs(Attrs::DIM);
    branch_row(index, dots_end(text.into(), dim.clone()), dim)
}

/// A wrapped dim row of plain text (the expanded forms).
pub fn detail_row(index: usize, text: impl Into<String>, tokens: &Tokens) -> AnyWidget {
    let dim = tokens.dim().attrs(Attrs::DIM);
    let body: AnyWidget = Text::rich(vec![Span::styled(text.into(), dim.clone())])
        .continuation_indent(4)
        .into();
    branch_row(index, body, dim)
}

/// The text of a row with its own SGR colours, every span dimmed (oracle
/// `dimmed_output_line`): `wrap` lets it take more rows, else one clipped.
pub fn ansi_row(index: usize, line: &str, tokens: &Tokens, wrap: bool, clip: usize) -> AnyWidget {
    let dim = tokens.dim().attrs(Attrs::DIM);
    let line = if wrap {
        std::borrow::Cow::Borrowed(line)
    } else {
        compact_output(line, clip)
    };
    let spans = ansi_spans(&line);
    let body = Text::rich(spans);
    branch_row(
        index,
        if wrap {
            body.into()
        } else {
            body.max_lines(Some(1))
                .overflow(TextOverflow::Ellipsis)
                .into()
        },
        dim,
    )
}

pub(super) fn compact_output(line: &str, clip: usize) -> std::borrow::Cow<'_, str> {
    if line.len() > clip {
        let prefix = &line[..line.floor_char_boundary(clip)];
        std::borrow::Cow::Owned(format!("{prefix}{MORE}"))
    } else {
        std::borrow::Cow::Borrowed(line)
    }
}

/// The spans `line` shows with its own SGR colours, every span dimmed (oracle
/// `dimmed_output_line`): the lines [`parse_ansi`](rtwk::ansi::parse_ansi) reads (it ends one at
/// `\n`, `\x0b` and `\x0c`) one `LINE_BREAK` apart, the text [`plain_text`] is.
pub fn ansi_spans(line: &str) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for (index, parsed) in rtwk::ansi::parse_ansi(line).into_iter().enumerate() {
        if index != 0 {
            spans.push(Span::new(LINE_BREAK));
        }
        spans.extend(parsed.into_iter().map(|mut span| {
            span.style.attrs |= Attrs::DIM;
            span
        }));
    }
    spans
}

/// What [`ansi_row`] shows of `line`, wrapped: its lines with the colour codes taken out. The
/// byte ranges cut from it are ranges of [`ansi_spans`]' text.
pub fn plain_text(line: &str) -> String {
    ansi_spans(line)
        .iter()
        .map(|span| span.text.as_str())
        .collect()
}

/// The lines of a source text (oracle `raw_lines_from_source`): split at
/// `\n`, a final newline does not start another line.
pub fn source_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        parts.pop();
    }
    parts
}

/// A tool call: the rows of the run it starts (an exploration, a computer call row shares its run).
/// The cell of `item` when it is this file's (`cell_list!`).
pub fn view(item: &Item, env: &CellEnv<'_>, place: &Place) -> AnyWidget {
    let Item::Tool(tool) = item else {
        return AnyWidget::default();
    };
    below(
        place.separator,
        ToolRow {
            first: tool.clone(),
            rest: place.rest.clone(),
            output_lines: place.streamed_shell_output_lines,
            detailed: env.detailed,
            inline_room: place.inline_room,
        }
        .measured(),
    )
}

/// The tool row of the transcript: the shell of the tool cells (`exec.rs`, `tool_call.rs`,
/// `computer_activity.rs`), which say what their header, body and control are.
#[derive(Clone, PartialEq)]
pub struct ToolRow {
    pub first: Arc<ToolActivity>,
    pub rest: Vec<Arc<ToolActivity>>,
    pub output_lines: Option<usize>,
    pub detailed: bool,
    pub inline_room: Option<Room>,
}

impl ToolRow {
    /// A compact shell reads the actual layout width before building its disclosure. The inline
    /// viewport already provides it (`inline_room`, from the row): there the row needs no
    /// `LayoutBuilder`, whose height the terminal history cannot measure before its first layout
    /// (a committed command lost its last rows).
    pub fn measured(self) -> AnyWidget {
        if self.detailed
            || self.inline_room.is_some()
            || !matches!(self.first.kind, ToolKind::Shell { .. })
        {
            return self.into();
        }
        let tool: AnyWidget = self.into();
        LayoutBuilder::new(move |cx, bounds| {
            Provider::value(Room {
                width: bounds.max_width,
                segmenter: segmenter_of(cx),
            })
            .child(tool.clone())
            .into()
        })
        .into()
    }

    fn calls(&self) -> impl Iterator<Item = &ToolActivity> {
        std::iter::once(self.first.as_ref()).chain(self.rest.iter().map(Arc::as_ref))
    }
}

struct ShellHighlightCache {
    first: Arc<ToolActivity>,
    rest: Vec<Arc<ToolActivity>>,
    syntax: SyntaxTheme,
    /// Highlighted spans per line for each call in `[first, rest...]`.
    calls: Vec<Vec<Vec<Span>>>,
}

impl ShellHighlightCache {
    fn matches(&self, widget: &ToolRow, syntax: &SyntaxTheme) -> bool {
        self.syntax == *syntax
            && (Arc::ptr_eq(&self.first, &widget.first) || self.first == widget.first)
            && self.rest.len() == widget.rest.len()
            && self
                .rest
                .iter()
                .zip(&widget.rest)
                .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
    }
}

#[derive(Default)]
pub struct ToolRowState {
    expanded: bool,
    shell_cache: Option<ShellHighlightCache>,
}

impl ToolRowState {
    fn sync_shell(&mut self, widget: &ToolRow, syntax: SyntaxTheme) {
        if !matches!(widget.first.kind, ToolKind::Shell { .. }) {
            self.shell_cache = None;
            return;
        }
        if self
            .shell_cache
            .as_ref()
            .is_some_and(|cache| cache.matches(widget, &syntax))
        {
            return;
        }
        let calls = exec::highlight_calls(widget.calls(), &syntax);
        self.shell_cache = Some(ShellHighlightCache {
            first: widget.first.clone(),
            rest: widget.rest.clone(),
            syntax,
            calls,
        });
    }
}

impl StatefulWidget for ToolRow {
    type State = ToolRowState;

    fn create_state(&self) -> ToolRowState {
        ToolRowState::default()
    }
}

impl State for ToolRowState {
    type Widget = ToolRow;
    type Msg = bool;

    fn did_change_dependencies(&mut self, widget: &ToolRow, cx: &mut Cx<'_, Self>) {
        if matches!(widget.first.kind, ToolKind::Shell { .. }) {
            let syntax = SyntaxTheme::of(cx);
            self.sync_shell(widget, syntax);
        } else {
            self.shell_cache = None;
        }
    }

    fn did_update_widget(&mut self, old: &ToolRow, widget: &ToolRow, cx: &mut Cx<'_, Self>) {
        if !matches!(widget.first.kind, ToolKind::Shell { .. }) {
            self.shell_cache = None;
            return;
        }
        let same_calls = (Arc::ptr_eq(&old.first, &widget.first) || old.first == widget.first)
            && old.rest.len() == widget.rest.len()
            && old
                .rest
                .iter()
                .zip(&widget.rest)
                .all(|(a, b)| Arc::ptr_eq(a, b) || a == b);
        if !same_calls || self.shell_cache.is_none() {
            let syntax = self
                .shell_cache
                .as_ref()
                .map_or_else(|| SyntaxTheme::of(cx), |c| c.syntax.clone());
            self.sync_shell(widget, syntax);
        }
    }

    fn update(&mut self, expanded: bool, _: &ToolRow, _: &mut Cx<'_, Self>) -> Rebuild {
        self.expanded = expanded;
        Rebuild::Yes
    }

    fn build(&self, widget: &ToolRow, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let strings = super::strings::of(cx);
        let expanded = widget.detailed || disclosure::expanded(cx, self.expanded);
        let env = Env {
            strings,
            tokens: &tokens,
            detailed: widget.detailed,
            expanded,
            inline: widget.inline_room.is_some(),
        };
        let calls: Vec<&ToolActivity> = widget.calls().collect();
        let parts = match &calls[0].kind {
            ToolKind::Shell { .. } => {
                let room =
                    Provider::<Room>::maybe_of(cx, true).map_or_else(Room::default, |room| *room);
                let highlighted = self
                    .shell_cache
                    .as_ref()
                    .map(|c| c.calls.as_slice())
                    .unwrap_or(&[]);
                exec::parts(&calls, &env, widget.output_lines, room, highlighted)
            }
            ToolKind::Mcp(_) if calls[0].is_computer_activity() => {
                let group: Vec<&McpCall> = calls
                    .iter()
                    .filter_map(|call| match &call.kind {
                        ToolKind::Mcp(call) if call.is_computer_activity() => Some(call),
                        _ => None,
                    })
                    .collect();
                computer_activity::parts(&group, &env)
            }
            ToolKind::Mcp(call) => tool_call::mcp(call, &env, widget.inline_room),
            ToolKind::Dynamic(call) => tool_call::dynamic(call, &env),
        };
        let control = tokens.dim().attrs(Attrs::DIM);
        match parts {
            Parts::Plain(content, label) => match label.filter(|_| !widget.detailed) {
                Some(label) => disclosing(cx, content, label, control, expanded),
                None => content,
            },
            Parts::Rows(rows) => {
                // the cell the reader has the focus on (F4) has its first row underlined (oracle
                // `render_disclosure`)
                let header = if disclosure::focused(cx) && !widget.detailed {
                    DefaultTextStyle::new(Style::new().attrs(Attrs::UNDERLINE), rows.header).into()
                } else {
                    rows.header
                };
                let mut content = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .child(header);
                for row in rows.body {
                    content = content.child(row);
                }
                // The control hangs off the cell's left edge, the bullet's column included.
                let cell: AnyWidget = Row::new()
                    .spacing(1)
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .child(ExcludeSelection::new(Text::line(BULLET).style(rows.mark)))
                    .child(Expanded::new(1, content))
                    .into();
                match rows.disclosure.filter(|_| !widget.detailed) {
                    Some(label) => disclosing(cx, cell, label, control, expanded),
                    // A narrower window can reveal the control while a range is selected.
                    // Keep the cell first in the same column so its selectable rows stay mounted.
                    None => Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .child(cell)
                        .into(),
                }
            }
        }
    }
}

impl_widget!(stateful eq ToolRow);
