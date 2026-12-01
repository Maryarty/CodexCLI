//! What the user sent while a turn runs and has not gone out yet, above the
//! composer (the oracle's `bottom_pane/pending_input_preview.rs`): the steers
//! the server has not echoed, the steers it refused, then the queued messages,
//! each section a `• ` header over `↳` rows (at most three rows of a message,
//! then a row with `…`), and the edit hint with the bound key under the queue.
//! The thread model owns all three lists; the widget keeps nothing.
//!
//! Flutter: a `Column` of sections; a section is a `Row` of a hanging prefix
//! and an `Expanded` `Text`; the rows a message takes are measured under a
//! `LayoutBuilder` (`TextPainter.computeLineMetrics`).

use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, Row, SizedBox};
use rtwk::provider::select;
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{LineBreaks, Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use codex_tui_core::keymap::actions::{CHAT_EDIT_QUEUED_MESSAGE, CHAT_INTERRUPT_TURN};
use codex_tui_core::question_reply as reply;
use codex_tui_core::threads::ThreadModel;

use crate::pages::session::banners::web_spans;
use crate::widgets::measure;

use super::strings::{self, Strings};

/// The rows of one message the preview shows; more end in a row with `…`.
const PREVIEW_LINE_LIMIT: usize = 3;

/// The lines of one message the preview reads (`take(PREVIEW_LINE_LIMIT + 1)`).
const SOURCE_LINES: usize = PREVIEW_LINE_LIMIT + 1;

/// The three lists of the preview, as texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::pages::session) struct Pending {
    steers: Vec<String>,
    rejected: Vec<String>,
    queued: Vec<String>,
}

impl Pending {
    pub(in crate::pages::session) fn of(thread: &ThreadModel) -> Pending {
        Pending {
            steers: thread
                .pending_steers()
                .iter()
                .map(|steer| shown(&steer.message().text))
                .collect(),
            rejected: thread
                .rejected_steers()
                .iter()
                .map(|message| shown(&message.text))
                .collect(),
            queued: thread
                .queue()
                .iter()
                .map(|queued| shown(queued.shown()))
                .collect(),
        }
    }

    pub(in crate::pages::session) fn is_empty(&self) -> bool {
        self.steers.is_empty() && self.rejected.is_empty() && self.queued.is_empty()
    }
}

/// What the preview shows of a message: an answer to an async question as the question quoted
/// over the answer.
fn shown(text: &str) -> String {
    reply::display_text(text).unwrap_or_else(|| text.to_owned())
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::pages::session) struct PendingInput {
    /// Questions wait: the queue's header stays on show, and the edit hint gives way to theirs.
    pub questions: bool,
}

impl_widget!(stateless eq PendingInput);

impl StatelessWidget for PendingInput {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let pending = select::<ThreadModel, Pending, _>(cx, Pending::of);
        if pending.is_empty() && !self.questions {
            return SizedBox::shrink().into();
        }
        let questions = self.questions;
        let strings = strings::of(cx);
        let keymap = crate::keymap::keymap(cx);
        let interrupt = crate::keymap::label(&keymap, CHAT_INTERRUPT_TURN);
        let edit = crate::keymap::primary_label(&keymap, CHAT_EDIT_QUEUED_MESSAGE);
        LayoutBuilder::new(move |cx, constraints| {
            // the oracle draws nothing under four columns
            if constraints.max_width < 4 {
                return SizedBox::shrink().into();
            }
            let seg = segmenter_of(cx);
            let width = usize::try_from(constraints.max_width).unwrap_or(0);
            // the rows the pane leaves are all it shows: the oracle cuts the preview at the room
            let mut column = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .overflow_intended(true);
            let dim = super::dim();
            let mut first = true;
            let mut section = |column: Column, header: Vec<Span>, rows: Vec<AnyWidget>| {
                let mut column = column;
                if !first {
                    column = column.child(SizedBox::new(None, Some(1), None));
                }
                first = false;
                column = column.child(header_row(strings, &dim, header));
                for row in rows {
                    column = column.child(row);
                }
                column
            };
            if !pending.steers.is_empty() {
                let mut header = vec![Span::styled(strings.steers_header, Style::new())];
                if let Some(key) = &interrupt {
                    header.push(Span::styled(strings.steers_press, dim.clone()));
                    header.push(Span::styled(key.clone(), super::bold()));
                    header.push(Span::styled(strings.steers_interrupt, dim.clone()));
                }
                let rows = pending
                    .steers
                    .iter()
                    .map(|text| message_rows(seg, width, strings, text, dim.clone(), dim.clone()))
                    .collect();
                column = section(column, header, rows);
            }
            if !pending.rejected.is_empty() {
                let header = vec![Span::styled(strings.rejected_header, Style::new())];
                let rows = pending
                    .rejected
                    .iter()
                    .map(|text| message_rows(seg, width, strings, text, dim.clone(), dim.clone()))
                    .collect();
                column = section(column, header, rows);
            }
            if !pending.queued.is_empty() || questions {
                let header = vec![Span::styled(strings.queued_header, Style::new())];
                let italic = dim.clone().attrs(Attrs::ITALIC);
                let rows = pending
                    .queued
                    .iter()
                    .map(|text| {
                        message_rows(seg, width, strings, text, dim.clone(), italic.clone())
                    })
                    .collect();
                column = section(column, header, rows);
                if let Some(key) = edit.as_ref().filter(|_| !questions) {
                    column = column.child(Row::new().child(Text::rich_line(vec![
                        Span::styled(strings.item_hang, Style::new()),
                        Span::styled(key.clone(), super::bold()),
                        Span::styled(strings.edit_rest, dim.clone()),
                    ])));
                }
            }
            column.into()
        })
        .into()
    }
}

/// `• ` and the header, which wraps under a two-column indent (the oracle's
/// `subsequent_indent`).
fn header_row(strings: &Strings, dim: &Style, header: Vec<Span>) -> AnyWidget {
    Row::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(Text::line(strings.bullet.trim_end()).style(dim.clone()))
        .child(SizedBox::new(Some(1), None, None))
        .child(Expanded::new(1, Text::rich(header).wrap(TextWrap::Word)))
        .into()
}

/// One message: `  ↳ ` and its first lines, wrapped under a four-column indent,
/// at most three rows, then `    …` when more were cut. Oversized URL-like tokens
/// stay intact on a single clipped row (oracle `wrap_preview_lines`).
fn message_rows(
    seg: measure::Measure,
    width: usize,
    strings: &Strings,
    text: &str,
    prefix: Style,
    style: Style,
) -> AnyWidget {
    let hang = strings.item_hang.len();
    let room = width.saturating_sub(hang).max(1);
    let mut widgets: Vec<AnyWidget> = Vec::new();
    let mut rows = 0usize;
    for line in text.lines().take(SOURCE_LINES) {
        for segment in preview_segments(seg, line, room) {
            let seg_rows = match segment {
                PreviewSegment::ClippedUrl(_) => 1,
                PreviewSegment::Wrapped(part) => {
                    if part.trim().is_empty() {
                        1
                    } else {
                        measure::wrapped_lines(seg, part, room, LineBreaks::empty(), 0)
                    }
                }
            };
            if rows < PREVIEW_LINE_LIMIT {
                let remaining = PREVIEW_LINE_LIMIT - rows;
                let widget: AnyWidget = match segment {
                    PreviewSegment::ClippedUrl(url) => Text::rich_line(web_spans(url, style.clone()))
                        .overflow(TextOverflow::Clip)
                        .into(),
                    PreviewSegment::Wrapped(part) => Text::rich(web_spans(part, style.clone()))
                        .wrap(TextWrap::Word)
                        .line_breaks(LineBreaks::empty())
                        .max_lines(Some(remaining))
                        .overflow(TextOverflow::Clip)
                        .into(),
                };
                widgets.push(widget);
            }
            rows = rows.saturating_add(seg_rows);
        }
    }
    if widgets.is_empty() {
        widgets.push(Text::line("").style(style.clone()).into());
    }
    let body = widgets.into_iter().fold(
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch),
        Column::child,
    );
    // the mark sits on the first row only; the rows under it are indent
    let mark = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .child(Text::line(strings.item_prefix.trim_end()).style(prefix));
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(
            Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(
                    Some(i32::try_from(hang).unwrap_or(4)),
                    None,
                    Some(mark.into()),
                ))
                .child(Expanded::new(1, body)),
        );
    if rows > PREVIEW_LINE_LIMIT {
        column = column
            .child(Text::line(format!("{}{}", strings.item_hang, strings.ellipsis)).style(style));
    }
    column.into()
}

enum PreviewSegment<'a> {
    Wrapped(&'a str),
    ClippedUrl(&'a str),
}

/// Splits `line` around any oversized URL-like token (`width > room`) so each such token renders
/// intact on its own clipped row while surrounding prose wraps normally with `LineBreaks::empty()`.
fn preview_segments<'a>(
    seg: measure::Measure,
    line: &'a str,
    room: usize,
) -> Vec<PreviewSegment<'a>> {
    let mut out = Vec::new();
    let base = line.as_ptr() as usize;
    let mut prose_start = 0usize;
    for token in line.split_ascii_whitespace() {
        if !is_url_like_token(token) || seg.width(token) <= room {
            continue;
        }
        let start = token.as_ptr() as usize - base;
        let end = start + token.len();
        let before = line[prose_start..start].trim_end();
        if !before.is_empty() {
            out.push(PreviewSegment::Wrapped(before));
        }
        out.push(PreviewSegment::ClippedUrl(token));
        prose_start = line[end..]
            .find(|c: char| !c.is_ascii_whitespace())
            .map_or(line.len(), |offset| end + offset);
    }
    if prose_start < line.len() || out.is_empty() {
        out.push(PreviewSegment::Wrapped(&line[prose_start..]));
    }
    out
}

/// Matches the oracle's `wrapping::is_url_like_token` heuristic (`http://`, `https://`, `www.`,
/// or bare `host.tld/path`).
fn is_url_like_token(token: &str) -> bool {
    let trimmed = token.trim_matches(|ch: char| {
        matches!(
            ch,
            '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | '.' | ';' | '!' | '\'' | '"'
        )
    });
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.") {
        return true;
    }
    let Some(idx) = trimmed.find(['/', '?', '#']) else {
        return false;
    };
    let host_port = &trimmed[..idx];
    let host = host_port
        .rsplit_once(':')
        .filter(|(h, p)| !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        .map_or(host_port, |(h, _)| h);
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let Some((prefix, tld)) = host.rsplit_once('.') else {
        return false;
    };
    !prefix.is_empty()
        && (2..=63).contains(&tld.len())
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && prefix.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}
