//! The card at one width: every choice the width makes, taken once (the
//! indent, the rows as a label track and a value track or as paragraphs, a
//! window's bar or its share alone, its reset beside or under), as a list of
//! lines of spans. The widgets, the texts a selection over the transcript
//! keeps for an item that is not mounted, and the text the copy picker
//! exports are three readers of it; none of them measures.
//!
//! Flutter: one `TextSpan` tree drawn by `Text.rich` and copied by
//! `InlineSpan.toPlainText()`; here one plan of `Span` lines.

use rtwk::AnyWidget;
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, Grid, GridPlacement, GridTrack, MainAxisSize, Padding,
    SizedBox,
};
use rtwk::render::grapheme_boundaries;
use rtwk::style::{Attrs, Span};
use rtwk::widgets::Text;

use codex_tui_core::format::{TextLine, text_progress_bar, text_table};
use codex_tui_core::screens::status::{Figure, StatusSnapshot};

use super::super::text::Part;
use super::cell::{Entry, Look, Value, entries};
use crate::widgets::measure::Measure;

/// The cells before a card's text, and between a label and its value.
const INDENT: i32 = 2;
const GAP: i32 = 2;
/// The cells of a limit's bar between its brackets (oracle `render_limit_progress_bar`).
const BAR_CELLS: i32 = 20;

/// What a plan is made of: the card's facts and the words and the measure it reads them with.
pub(super) struct Facts<'a> {
    pub(super) snapshot: &'a StatusSnapshot,
    pub(super) refreshing: bool,
    pub(super) held: Option<Option<&'a Figure>>,
    pub(super) look: &'a Look,
    pub(super) seg: Measure,
}

/// A line of the card under the title.
pub(super) enum Line {
    Blank,
    /// A text of its own (the usage link).
    Text(Vec<Span>),
    /// A label, and the lines of its value in the value track.
    Row {
        label: Span,
        value: Vec<Vec<Span>>,
    },
    /// A row as one paragraph over both tracks: no room is left for its value beside the label,
    /// or `Text` lays the value wider than the track (a glyph of two cells in a track of one).
    Paragraph(Vec<Span>),
}

pub(super) struct Plan {
    command: Vec<Span>,
    title: Vec<Span>,
    indent: i32,
    lines: Vec<Line>,
    /// The labels the column is made wide enough for with no row of their own (the oracle's
    /// `push_label` of what a figure will show).
    reserved: Vec<String>,
}

fn text_of(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_ref()).collect()
}

/// The card laid out for `width` columns.
pub(super) fn plan(width: i32, facts: &Facts<'_>) -> Plan {
    let Facts {
        snapshot,
        refreshing,
        held,
        look,
        seg,
    } = *facts;
    let s = look.s;
    let w = |text: &str| i32::try_from(seg.width(text)).unwrap_or(i32::MAX);
    let entries = entries(snapshot, refreshing, held, look);
    // Room for the two-cell title mark even in a tiny terminal.
    let indent = if width >= INDENT + 2 { INDENT } else { 0 };
    let label_width = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Row { label, .. } | Entry::Reserve(label) => Some(w(label)),
            Entry::Blank => None,
        })
        .max()
        .unwrap_or(0);
    let room = width.saturating_sub(indent + label_width + GAP);
    let mut lines = vec![Line::Blank];
    if snapshot.usage_link {
        let accent = look.accent.clone();
        lines.extend([
            Line::Text(vec![
                Span::styled(s.usage_visit, accent.clone()),
                Span::styled(s.usage_url, accent.clone().attrs(Attrs::UNDERLINE)).link(s.usage_url),
                Span::styled(s.usage_for, accent.clone()),
            ]),
            Line::Text(vec![Span::styled(s.usage_info, accent)]),
            Line::Blank,
        ]);
    }
    let mut reserved = Vec::new();
    for entry in entries {
        lines.push(match entry {
            Entry::Blank => Line::Blank,
            Entry::Reserve(label) => {
                reserved.push(label);
                continue;
            }
            Entry::Row { label, value } if room <= 0 || overflows(&value, seg, room) => {
                Line::Paragraph(paragraph(label, value, look))
            }
            Entry::Row { label, value } => Line::Row {
                label: Span::styled(label, look.faint.clone()),
                value: match value {
                    Value::Spans(spans) => vec![spans],
                    Value::Window {
                        percent_left,
                        reset,
                        details,
                    } => window(
                        percent_left,
                        reset.as_deref(),
                        details.as_deref(),
                        look,
                        w,
                        room,
                    ),
                },
            },
        });
    }
    Plan {
        command: vec![Span::styled(s.command, look.accent.clone())],
        title: vec![
            Span::styled(s.title_mark, look.accent.clone()),
            Span::styled(s.title_name, look.bold.clone()),
            Span::styled(
                s.title_version(&snapshot.version).to_string(),
                look.faint.clone(),
            ),
        ],
        indent,
        lines,
        reserved,
    }
}

/// Whether `Text` lays the value out wider than `room` cells (a single grapheme wider than the track).
fn overflows(value: &Value, seg: Measure, room: i32) -> bool {
    let Value::Spans(spans) = value else {
        return false;
    };
    let room = usize::try_from(room).unwrap_or(0);
    spans.iter().any(|span| {
        grapheme_boundaries(&span.text).any(|(start, end)| seg.width(&span.text[start..end]) > room)
    })
}

/// One row as a paragraph: the label, a gap, the value.
fn paragraph(label: String, value: Value, look: &Look) -> Vec<Span> {
    let mut spans = vec![
        Span::styled(label, look.faint.clone()),
        Span::new(look.s.gap),
    ];
    match value {
        Value::Spans(value) => spans.extend(value),
        Value::Window {
            percent_left,
            reset,
            details,
        } => {
            spans.push(Span::new(look.s.percent_left(percent_left).to_string()));
            for text in reset.into_iter().chain(details) {
                spans.push(Span::new(look.s.gap));
                spans.push(Span::styled(text, look.faint.clone()));
            }
        }
    }
    spans
}

/// A usage window: the bar and the share left on one line, the reset after them when it fits and
/// under them when it does not, then the details. On a narrow value track the bar gives way to
/// the share (oracle `rate_limit_row_lines`). The bar is a span of text, as the oracle's is.
fn window(
    percent_left: i32,
    reset: Option<&str>,
    details: Option<&str>,
    look: &Look,
    w: impl Fn(&str) -> i32,
    room: i32,
) -> Vec<Vec<Span>> {
    let summary = look.s.percent_left(percent_left).to_string();
    let with_bar = BAR_CELLS + 2 + 1 + w(&summary) <= room;
    let first = w(&summary) + if with_bar { BAR_CELLS + 2 + 1 } else { 0 };
    let inline = reset.filter(|reset| first + 1 + w(reset) <= room);
    let mut line = Vec::new();
    if with_bar {
        let filled = (i64::from(percent_left.clamp(0, 100)) * i64::from(BAR_CELLS)) as f64 / 100.0;
        line.push(Span::new(text_progress_bar(
            filled.round() as usize,
            BAR_CELLS as usize,
        )));
        line.push(Span::new(look.s.space));
    }
    line.push(Span::new(summary));
    if let Some(reset) = inline {
        line.push(Span::styled(look.s.space, look.faint.clone()));
        line.push(Span::styled(reset.to_owned(), look.faint.clone()));
    }
    let mut lines = vec![line];
    for text in reset
        .filter(|_| inline.is_none())
        .into_iter()
        .chain(details)
    {
        lines.push(vec![Span::styled(text.to_owned(), look.faint.clone())]);
    }
    lines
}

impl Plan {
    /// The widgets: the typed command, then under the indent the title and a `Grid` of a label
    /// track sized to its content and a value track, `GAP` cells apart.
    pub(super) fn widget(&self) -> AnyWidget {
        let mut grid = Grid::new()
            .columns([GridTrack::content(), GridTrack::fr(1)])
            .column_gap(GAP);
        for line in &self.lines {
            grid = match line {
                Line::Blank => grid
                    .child(SizedBox::fixed(0, 1))
                    .child(SizedBox::fixed(0, 1)),
                Line::Row { label, value } => grid.child(Text::rich(vec![label.clone()])).child(
                    Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .children(value.iter().map(|line| Text::rich(line.clone()).into())),
                ),
                Line::Text(spans) | Line::Paragraph(spans) => {
                    grid.child(GridPlacement::new(Text::rich(spans.clone())).span(1, 2))
                }
            };
        }
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Text::rich(self.command.clone()))
            .child(SizedBox::new(None, Some(1), None))
            .child(Padding::new(
                EdgeInsets::only(self.indent, 0, 0, 0),
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .child(Text::rich(self.title.clone()))
                    .child(grid),
            ))
            .into()
    }

    /// The strings of the plan's `Text`s in the order of the tree.
    pub(super) fn texts(&self) -> Vec<Part> {
        let mut parts = vec![
            Part::text(text_of(&self.command)),
            Part::text(text_of(&self.title)),
        ];
        for line in &self.lines {
            match line {
                Line::Blank => {}
                Line::Row { label, value } => {
                    parts.push(Part::text(label.text.as_ref()));
                    parts.extend(value.iter().map(|line| Part::text(text_of(line))));
                }
                Line::Text(spans) | Line::Paragraph(spans) => {
                    parts.push(Part::text(text_of(spans)))
                }
            }
        }
        parts
    }

    /// The card as the copy picker exports it (oracle `copy_text`): the plan of an unbounded
    /// width as a table of plain text.
    pub(super) fn copy_text(&self, seg: Measure) -> String {
        let mut lines = vec![TextLine::Heading(text_of(&self.title))];
        lines.extend(self.reserved.iter().cloned().map(TextLine::Reserve));
        lines.extend(self.lines.iter().map(|line| match line {
            Line::Blank => TextLine::Blank,
            Line::Text(spans) | Line::Paragraph(spans) => TextLine::Paragraph(text_of(spans)),
            Line::Row { label, value } => TextLine::Row {
                label: label.text.to_string(),
                values: value.iter().map(|line| text_of(line)).collect(),
            },
        }));
        text_table(lines, INDENT as usize, GAP as usize, |label| {
            seg.width(label)
        })
    }
}
