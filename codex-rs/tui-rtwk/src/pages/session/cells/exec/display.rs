//! The scrollback spelling of a shell call (oracle `exec_cell/render.rs`
//! `command_display_lines`): the command wrapped under `  │ `, its output
//! under `  └ `. An agent's call shows the first three output rows and the
//! count of the lines behind them; a call the user ran shows up to fifty rows
//! of its output (the head and the tail, the middle cut by whole screen rows).
//! The inline viewport draws every command this way, the chat only the
//! user's own (the oracle's `compact_hyperlink_lines` is `display_lines` for
//! them).
//!
//! One [`Plan`] holds the entries; the cell paints it with rtwk widgets
//! (`Border::left` + `Text::rich(..).wrap(TextWrap::Word)`) and the text
//! contract reads it without a theme (`texts`).

use std::borrow::Cow;

use rtwk::AnyWidget;
use rtwk::layout::{
    Border, BorderType, BoxWidget, Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, SizedBox,
};
use rtwk::render::break_lines;
use rtwk::style::{Attrs, Span};
use rtwk::text::{LineBreaks, TextOverflow, TextWrap};
use rtwk::widgets::Text;

use codex_tui_core::threads::{ToolActivity, ToolKind, ToolStatus};

use crate::app::theme::Tokens;
use crate::pages::session::strings::INLINE_GAP;
use crate::widgets::measure;

use super::super::strings::Strings;
use super::super::text::{Part, Room};
use super::super::tool_call::text_room;
use super::super::tool_rows::{BRANCH, BULLET, Rows, ansi_spans, glyph_row, plain_text};
use super::{Headline, PREVIEW_LINE_BYTES, PREVIEW_LINES, retained_line};

/// Lines of the command under its header (oracle `command_continuation_max_lines`).
const CONTINUATION_LINES: usize = 2;
/// Output rows of a call the user ran (oracle `USER_SHELL_TOOL_CALL_MAX_LINES`).
const USER_SHELL_LINES: usize = 50;
const BLANK: &str = "  ";
/// The cells of a body row's glyph and the bullet's column before it.
pub(super) const GUTTER: i32 = 4;

/// Whether a shell call draws as `command_display_lines`.
pub(super) fn applies(head: &Headline<'_>, tool: &ToolActivity, inline: bool) -> bool {
    !head.exploring && (inline || user_shell(tool))
}

fn user_shell(tool: &ToolActivity) -> bool {
    matches!(
        tool.kind,
        ToolKind::Shell {
            user_shell: true,
            ..
        }
    )
}

/// One continuation entry under the `│ ` gutter.
pub(super) enum Continuation {
    /// Remainder of the first command line, wrapped at `first_width`.
    FirstTail {
        byte_start: usize,
        text: String,
        max_lines: usize,
    },
    /// A subsequent command line (`index >= 1`), wrapped at the continuation width.
    Line {
        index: usize,
        text: String,
        max_lines: usize,
    },
    /// Count of omitted command continuation rows (`… +N lines`).
    Note(String),
}

/// One output entry under the `└ ` / `  ` gutter.
pub(super) enum OutputEntry {
    /// A line of output (colour codes in), wrapped by `Text::rich(..).wrap(Word)`.
    Line {
        raw: String,
        plain: String,
        /// Byte offset into `plain` / `ansi_spans(raw)` where rendering starts (tail truncation).
        byte_start: usize,
        max_lines: Option<usize>,
    },
    /// A hint or `(no output)` notice.
    Note { text: String, wrap: bool },
}

pub(super) struct Plan {
    pub title: &'static str,
    pub first_width: i32,
    pub header_bytes: usize,
    pub header_text: String,
    pub continuation: Vec<Continuation>,
    pub output: Vec<OutputEntry>,
    /// Something is cut: the command's lines or the output's.
    pub hidden: bool,
}

/// How many wrapped visual rows `text` takes at `width` cells (blank line = 1).
fn row_count(room: Room, text: &str, width: i32) -> usize {
    measure::wrapped_lines(
        room.segmenter,
        text,
        usize::try_from(width.max(1)).unwrap_or(1),
        LineBreaks::TWK,
        0,
    )
}

/// Visual row byte ranges of `text` at `width` cells (used only to locate a byte split offset
/// for native `Text::rich(..).wrap(TextWrap::Word)`).
fn line_ranges(room: Room, text: &str, width: i32) -> Vec<(usize, usize)> {
    break_lines(&room.segmenter, text, width.max(1), TextWrap::Word)
}

/// `… +N lines` with the transcript hint after it (oracle `output_ellipsis_text`).
fn omitted_hint(strings: &Strings, omitted: usize) -> String {
    let count = if omitted == 1 {
        strings.omitted_output_line.to_owned()
    } else {
        strings.label(strings.omitted_output_lines, &omitted.to_string())
    };
    strings.label(strings.inline_repl_hidden, &count)
}

/// `+N lines` with the transcript hint after it (oracle `ToolOutputPreview::finish`).
fn preview_hint(strings: &Strings, omitted: usize) -> String {
    let count = if omitted == 1 {
        strings.repl_hidden_line.to_owned()
    } else {
        strings.label(strings.repl_hidden_lines, &omitted.to_string())
    };
    strings.label(strings.inline_repl_hidden, &count)
}

/// The retained lines of the call's output (oracle `CommandOutput::lines`).
fn lines<'a>(
    tool: &'a ToolActivity,
    strings: &Strings,
) -> Box<dyn DoubleEndedIterator<Item = Cow<'a, str>> + 'a> {
    if let Some(retained) = tool.retained_output() {
        // collected: the labels borrow `strings`, which does not live as long as the tool
        #[allow(clippy::needless_collect)]
        let labelled: Vec<Cow<'a, str>> = retained
            .lines()
            .map(|line| Cow::Owned(retained_line(line, strings)))
            .collect();
        return Box::new(labelled.into_iter());
    }
    Box::new(
        tool.output
            .as_deref()
            .unwrap_or_default()
            .lines()
            .map(Cow::Borrowed),
    )
}

/// `(total, retained)` lines of the call's output (oracle `CommandOutput::line_counts`).
fn counts(tool: &ToolActivity) -> (usize, usize) {
    match tool.retained_output() {
        Some(retained) => (
            retained.retained_lines() + retained.omitted_lines(),
            retained.retained_lines(),
        ),
        None => {
            let total = tool.output.as_deref().unwrap_or_default().lines().count();
            (total, total)
        }
    }
}

/// Whether the call reports an output at all: a finished call always does.
fn has_output(tool: &ToolActivity) -> bool {
    tool.status != ToolStatus::Running || tool.output.is_some() || tool.retained_output().is_some()
}

pub(super) fn plan(
    tool: &ToolActivity,
    head: &Headline<'_>,
    strings: &Strings,
    room: Room,
) -> Plan {
    let width = room.width.max(1);
    let title = if head.status == ToolStatus::Running {
        strings.running_command
    } else if user_shell(tool) {
        strings.user_ran_command
    } else {
        strings.ran_command
    };
    let command: Vec<&str> = head.command.lines().collect();
    let prefix = 2 + i32::try_from(room.segmenter.width(title)).unwrap_or(0) + 1;
    let first_width = (width - prefix).max(1);
    let body_width = (width - GUTTER).max(1);
    let first = command.first().copied().unwrap_or_default();
    let first_rows = row_count(room, first, first_width);

    let mut continuation = Vec::new();
    let mut used = 0usize;
    let mut cut = 0usize;

    let (header_bytes, header_text) = if first_rows <= 1 {
        (first.len(), first.to_owned())
    } else {
        let first_ranges = line_ranges(room, first, first_width);
        let head_len = first_ranges.first().map_or(first.len(), |&(_, end)| end);
        let rest_start = first_ranges
            .get(1)
            .map_or(first.len(), |&(start, _)| start);
        let extra = first_ranges.len().saturating_sub(1);
        let kept = extra.min(CONTINUATION_LINES);
        if kept > 0 {
            continuation.push(Continuation::FirstTail {
                byte_start: rest_start,
                text: first[rest_start..].to_owned(),
                max_lines: kept,
            });
            used += kept;
        }
        cut += extra - kept;
        (head_len, first[..head_len].to_owned())
    };

    for (index, line) in command.iter().enumerate().skip(1) {
        let rows = row_count(room, line, body_width);
        let remaining = CONTINUATION_LINES.saturating_sub(used);
        let kept = rows.min(remaining);
        if kept > 0 {
            continuation.push(Continuation::Line {
                index,
                text: (*line).to_owned(),
                max_lines: kept,
            });
            used += kept;
        }
        cut += rows - kept;
    }

    let hidden = cut > 0;
    if hidden {
        continuation.push(Continuation::Note(if cut == 1 {
            strings.omitted_output_line.to_owned()
        } else {
            strings.label(strings.omitted_output_lines, &cut.to_string())
        }));
    }

    let mut plan = Plan {
        title,
        first_width,
        header_bytes,
        header_text,
        continuation,
        output: Vec::new(),
        hidden,
    };
    if !has_output(tool) {
        return plan;
    }
    let has_lines = if user_shell(tool) {
        user_output(tool, strings, room, &mut plan)
    } else {
        preview_output(tool, strings, room, &mut plan)
    };
    // the hint row is the only note beside "(no output)", which has no lines behind it
    let cut_output = has_lines
        && plan
            .output
            .iter()
            .any(|entry| matches!(entry, OutputEntry::Note { .. }));
    plan.hidden = hidden || cut_output;
    plan
}

/// An agent's output: three screen rows and what is left (oracle `tool_output_hyperlink_preview`).
/// Returns whether any output line was kept.
fn preview_output(tool: &ToolActivity, strings: &Strings, room: Room, plan: &mut Plan) -> bool {
    let width = room.width - GUTTER;
    let (total, _) = counts(tool);
    let mut used = 0usize;
    let mut omitted = 0usize;
    let mut consumed = 0usize;
    let mut full = false;
    let mut has_lines = false;
    for line in lines(tool, strings).take(PREVIEW_LINES) {
        consumed += 1;
        let remaining = PREVIEW_LINES.saturating_sub(used);
        if full || remaining == 0 {
            omitted += 1;
            continue;
        }
        let bounded = &line[..line.floor_char_boundary(PREVIEW_LINE_BYTES)];
        let plain = plain_text(bounded);
        let rows = row_count(room, &plain, width);
        if bounded.len() < line.len() || rows > remaining {
            omitted += 1;
            full = true;
        }
        has_lines = true;
        plan.output.push(OutputEntry::Line {
            raw: bounded.to_owned(),
            plain,
            byte_start: 0,
            max_lines: (rows > remaining).then_some(remaining),
        });
        used += rows.min(remaining);
    }
    omitted += total.saturating_sub(consumed);
    if omitted > 0 {
        plan.output.push(OutputEntry::Note {
            text: preview_hint(strings, omitted),
            wrap: false,
        });
    } else if plan.output.is_empty() {
        plan.output.push(OutputEntry::Note {
            text: strings.tool_no_output.to_owned(),
            wrap: false,
        });
    }
    has_lines
}

/// A measured output line (or omitted marker) before middle-truncation.
enum Measured {
    Line {
        raw: String,
        plain: String,
        rows: usize,
    },
    Omitted {
        text: String,
        rows: usize,
    },
}

impl Measured {
    fn rows(&self) -> usize {
        match self {
            Measured::Line { rows, .. } | Measured::Omitted { rows, .. } => *rows,
        }
    }
}

/// A user's output: the head and the tail of up to fifty lines each, wrapped, the middle cut
/// by screen rows (oracle `output_lines` and `truncate_lines_middle`).
fn user_output(tool: &ToolActivity, strings: &Strings, room: Room, plan: &mut Plan) -> bool {
    let width = room.width - GUTTER;
    let (total, retained) = counts(tool);
    if total == 0 {
        plan.output.push(OutputEntry::Note {
            text: strings.tool_no_output.to_owned(),
            wrap: false,
        });
        return false;
    }
    let head_end = total.min(USER_SHELL_LINES).min(retained);
    let tail_len = total
        .saturating_sub(head_end)
        .min(USER_SHELL_LINES)
        .min(retained.saturating_sub(head_end));
    let omitted = total.saturating_sub(head_end + tail_len);
    let omitted = (omitted > 0).then_some(omitted);
    let mut tail: Vec<Cow<'_, str>> = lines(tool, strings).rev().take(tail_len).collect();
    tail.reverse();

    let mut entries: Vec<Measured> = Vec::new();
    let measure_line = |line: &str| -> Measured {
        let plain = plain_text(line);
        let rows = row_count(room, &plain, width);
        Measured::Line {
            raw: line.to_owned(),
            plain,
            rows,
        }
    };
    for line in lines(tool, strings).take(head_end) {
        entries.push(measure_line(&line));
    }
    if let Some(count) = omitted {
        let text = omitted_hint(strings, count);
        let rows = row_count(room, &text, width);
        entries.push(Measured::Omitted { text, rows });
    }
    for line in &tail {
        entries.push(measure_line(line));
    }

    let total_rows: usize = entries.iter().map(Measured::rows).sum();
    if total_rows <= USER_SHELL_LINES {
        for entry in entries {
            match entry {
                Measured::Line { raw, plain, .. } => plan.output.push(OutputEntry::Line {
                    raw,
                    plain,
                    byte_start: 0,
                    max_lines: None,
                }),
                Measured::Omitted { text, .. } => plan.output.push(OutputEntry::Note {
                    text,
                    wrap: true,
                }),
            }
        }
        return true;
    }

    let had = usize::from(omitted.is_some());
    let estimated = omitted.unwrap_or(0) + total_rows.saturating_sub(had);
    let cost = row_count(room, &omitted_hint(strings, estimated), width);
    if cost >= USER_SHELL_LINES {
        plan.output.push(OutputEntry::Note {
            text: omitted_hint(strings, estimated),
            wrap: true,
        });
        return true;
    }

    let available = USER_SHELL_LINES - cost;
    let head_budget = available / 2;
    let tail_budget = available - head_budget;

    let mut head_taken = 0usize;
    for entry in &entries {
        if head_taken >= head_budget {
            break;
        }
        let rem = head_budget - head_taken;
        match entry {
            Measured::Line { raw, plain, rows } => {
                let take = (*rows).min(rem);
                plan.output.push(OutputEntry::Line {
                    raw: raw.clone(),
                    plain: plain.clone(),
                    byte_start: 0,
                    max_lines: (*rows > rem).then_some(rem),
                });
                head_taken += take;
            }
            Measured::Omitted { text, rows } => {
                let take = (*rows).min(rem);
                plan.output.push(OutputEntry::Note {
                    text: text.clone(),
                    wrap: true,
                });
                head_taken += take;
            }
        }
    }

    let mut tail_out = Vec::new();
    let mut tail_taken = 0usize;
    for entry in entries.iter().rev() {
        if tail_taken >= tail_budget {
            break;
        }
        let rem = tail_budget - tail_taken;
        match entry {
            Measured::Line { raw, plain, rows } => {
                if *rows <= rem {
                    tail_out.push(OutputEntry::Line {
                        raw: raw.clone(),
                        plain: plain.clone(),
                        byte_start: 0,
                        max_lines: None,
                    });
                    tail_taken += *rows;
                } else {
                    // Single over-long tail line: slice from the byte offset of its last `rem`
                    // visual rows so `Text::rich(..).wrap(Word)` wraps natively and keeps ANSI.
                    let ranges = line_ranges(room, plain, width);
                    let byte_start = ranges
                        .get(ranges.len().saturating_sub(rem))
                        .map_or(0, |&(start, _)| start);
                    tail_out.push(OutputEntry::Line {
                        raw: raw.clone(),
                        plain: plain[byte_start..].to_owned(),
                        byte_start,
                        max_lines: None,
                    });
                    tail_taken += rem;
                }
            }
            Measured::Omitted { text, rows } => {
                let take = (*rows).min(rem);
                tail_out.push(OutputEntry::Note {
                    text: text.clone(),
                    wrap: true,
                });
                tail_taken += take;
            }
        }
    }
    tail_out.reverse();

    let additional = total_rows
        .saturating_sub(head_taken + tail_taken)
        .saturating_sub(had);
    plan.output.push(OutputEntry::Note {
        text: omitted_hint(strings, omitted.unwrap_or(0) + additional),
        wrap: true,
    });
    plan.output.extend(tail_out);
    true
}

/// Splits `spans` at byte offset `at` into `(before, from)` when line 0 wraps onto continuation.
fn split_spans(spans: &[Span], at: usize) -> (Vec<Span>, Vec<Span>) {
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut pos = 0;
    for span in spans {
        let end = pos + span.text.len();
        if end <= at {
            before.push(span.clone());
        } else if pos >= at {
            after.push(span.clone());
        } else {
            let cut = at - pos;
            before.push(Span::styled(span.text[..cut].to_owned(), span.style.clone()));
            after.push(Span::styled(span.text[cut..].to_owned(), span.style.clone()));
        }
        pos = end;
    }
    (before, after)
}

/// Drops leading bytes up to `from` from `spans` (trims leading whitespace after line 0's break).
fn drop_spans_before(spans: &[Span], from: usize) -> Vec<Span> {
    split_spans(spans, from).1
}

/// The cell's rows, painted.
pub(super) fn rows(
    plan: &Plan,
    head: &Headline<'_>,
    tool: &ToolActivity,
    tokens: &Tokens,
    highlighted: &[Vec<Span>],
    disclosure: Option<String>,
) -> Rows {
    let command_spans = |index: usize| -> Vec<Span> {
        highlighted.get(index).cloned().unwrap_or_default()
    };
    let dim = tokens.dim().attrs(Attrs::DIM);
    let first_spans = command_spans(0);
    let (header_cmd, _) = split_spans(&first_spans, plan.header_bytes);

    let mut header = vec![
        Span::styled(plan.title.to_owned(), tokens.bold()),
        Span::new(INLINE_GAP),
    ];
    header.extend(header_cmd);

    let mut body: Vec<AnyWidget> = Vec::new();
    if !plan.continuation.is_empty() {
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        for item in &plan.continuation {
            let child: AnyWidget = match item {
                Continuation::FirstTail {
                    byte_start,
                    max_lines,
                    ..
                } => {
                    let tail = Text::rich(drop_spans_before(&first_spans, *byte_start))
                        .wrap(TextWrap::Word)
                        .max_lines(Some(*max_lines))
                        .overflow(TextOverflow::Clip);
                    SizedBox::new(Some(plan.first_width), None, Some(tail.into())).into()
                }
                Continuation::Line {
                    index, max_lines, ..
                } => Text::rich(command_spans(*index))
                    .wrap(TextWrap::Word)
                    .max_lines(Some(*max_lines))
                    .overflow(TextOverflow::Clip)
                    .into(),
                Continuation::Note(text) => Text::line(text.clone())
                    .style(dim.clone())
                    .overflow(TextOverflow::Ellipsis)
                    .into(),
            };
            column = column.child(child);
        }
        body.push(
            BoxWidget::new()
                .border(Border::new().left(dim.clone()).kind(BorderType::Single))
                .padding(EdgeInsets::only(1, 0, 0, 0))
                .child(column)
                .into(),
        );
    }

    for (index, entry) in plan.output.iter().enumerate() {
        let glyph = if index == 0 { BRANCH } else { BLANK };
        let row: AnyWidget = match entry {
            OutputEntry::Line {
                raw,
                byte_start,
                max_lines,
                ..
            } => {
                let spans = if *byte_start == 0 {
                    ansi_spans(raw)
                } else {
                    drop_spans_before(&ansi_spans(raw), *byte_start)
                };
                Text::rich(spans)
                    .wrap(TextWrap::Word)
                    .max_lines(*max_lines)
                    .overflow(TextOverflow::Clip)
                    .into()
            }
            OutputEntry::Note { text, wrap: true } => Text::new(text.clone())
                .style(dim.clone())
                .wrap(TextWrap::Word)
                .into(),
            OutputEntry::Note { text, wrap: false } => {
                crate::widgets::dots::dots_end(text.clone(), dim.clone())
            }
        };
        body.push(glyph_row(glyph, row, dim.clone()));
    }

    let mark = match head.status {
        ToolStatus::Running => tokens.accent().attrs(Attrs::BOLD),
        _ if head.failed.is_some() || tool_failed(tool) => tokens.error().attrs(Attrs::BOLD),
        ToolStatus::Completed => tokens.success().attrs(Attrs::BOLD),
        ToolStatus::Failed | ToolStatus::Declined => tokens.error().attrs(Attrs::BOLD),
    };
    Rows {
        mark,
        header: Text::rich(header)
            .max_lines(Some(1))
            .overflow(TextOverflow::Ellipsis)
            .into(),
        body,
        disclosure,
    }
}

fn tool_failed(tool: &ToolActivity) -> bool {
    matches!(tool.status, ToolStatus::Failed | ToolStatus::Declined)
}

/// The parts of the cell as [`rows`] mounts them, in tree order (`text_contract`).
pub(super) fn texts(plan: &Plan, room: Room, disclosure: Option<String>) -> Vec<Part> {
    let mut parts = vec![
        Part::gutter(BULLET),
        Part::text(format!("{}{INLINE_GAP}{}", plan.title, plan.header_text)),
    ];
    for item in &plan.continuation {
        match item {
            Continuation::FirstTail { text, .. }
            | Continuation::Line { text, .. }
            | Continuation::Note(text) => parts.push(Part::text(text.clone())),
        }
    }
    let room = text_room(room);
    for (index, entry) in plan.output.iter().enumerate() {
        let glyph = if index == 0 { BRANCH } else { BLANK };
        parts.push(Part::gutter(glyph));
        match entry {
            OutputEntry::Line { plain, .. } => parts.push(Part::text(plain.clone())),
            OutputEntry::Note { text, wrap } => {
                parts.push(Part::text(text.clone()));
                if !wrap && room.after(glyph).cuts(text) {
                    parts.push(Part::gutter("\u{2026}"));
                }
            }
        }
    }
    if let Some(label) = disclosure {
        parts.extend(super::disclosure::parts(&label));
    }
    parts
}
