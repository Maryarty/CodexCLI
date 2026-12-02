//! The rows of the selection list, as Flutter writes a list with a cursor of
//! its own: a `ListView.builder` over every row, a `ListController` for the
//! scroll (the dialog asks it to show the cursor row) and a
//! `SelectionController` for the cursor, each row in a `ListenableBuilder` on
//! it. The label column is as wide as the widest label of the list (at most
//! 70% of the room, the oracle's `compute_desc_col`, `ColumnWidthMode::
//! AutoAllRows`), measured under a `LayoutBuilder` with the tree's segmenter; a
//! description column wraps beside it. The list is as tall as the `max_rows`
//! rows that take most lines (the oracle shows that many items at once).
//!
//! The oracle also measures the column over the rows in view only
//! (`AutoVisible`); rtwk has no hook for a list's window at layout time, so
//! that is gap G39b (`parity/select-dialog.md`), not a window of ours.

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use linkify::{LinkFinder, LinkKind};
use rtwk::controls::SelectionController;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{
    BoxConstraints, ConstrainedBox, CrossAxisAlignment, Expanded, Flexible, Row as Line, SizedBox,
};
use rtwk::scroll::{ListController, ListView};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{LineBreaks, Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Handler};
use rtwk_core::unicode::grapheme_boundaries;

use super::list::{Role, Row, Span as Run};

use crate::widgets::measure::{self, Measure};

const ELLIPSIS: &str = "\u{2026}";

/// Maximum line width of a possibly multi-line string.
fn max_line_width(seg: Measure, text: &str) -> usize {
    text.split('\n')
        .map(|line| seg.width(line))
        .max()
        .unwrap_or(0)
}

/// Byte ranges and destinations of `http://` / `https://` URLs in `text`.
fn web_url_ranges(text: &str) -> Vec<(Range<usize>, String)> {
    if !text.contains("http://") && !text.contains("https://") {
        return Vec::new();
    }
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
        .spans(text)
        .filter_map(|span| {
            span.kind()?;
            let raw = span.as_str();
            let parsed = url::Url::parse(raw).ok()?;
            (matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some())
                .then(|| (span.start()..span.end(), raw.to_owned()))
        })
        .collect()
}

/// Inserts zero-width break opportunities (`U+200B`, dropped when painted by rtwk) where URLs
/// break beyond `LineBreaks::all()`: after `://` and after `?`.
fn breakable_url(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i..].starts_with("://") {
            out.push_str("://");
            i += 3;
            if i < bytes.len() && bytes[i] != b'/' {
                out.push('\u{200B}');
            }
            continue;
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
        if ch == '?'
            && raw[i..]
                .chars()
                .next()
                .is_some_and(|next| !next.is_whitespace())
        {
            out.push('\u{200B}');
        }
    }
    out
}

/// Returns `text` with `breakable_url` applied to any web URLs inside it, for height measurement.
fn breakable_urls_text(text: &str) -> Cow<'_, str> {
    let urls = web_url_ranges(text);
    if urls.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + urls.len() * 4);
    let mut at = 0;
    for (range, _) in urls {
        out.push_str(&text[at..range.start]);
        out.push_str(&breakable_url(&text[range.clone()]));
        at = range.end;
    }
    out.push_str(&text[at..]);
    Cow::Owned(out)
}

/// Splits `text` into plain and linked `Span`s for `urls`; when `breakable` is true, inserts
/// zero-width break opportunities into URL display text while keeping link destinations complete.
fn linked_spans_from(
    text: &str,
    urls: &[(Range<usize>, String)],
    style: &Style,
    breakable: bool,
) -> Vec<Span> {
    if text.is_empty() {
        return Vec::new();
    }
    if urls.is_empty() {
        return vec![Span::styled(text.to_owned(), style.clone())];
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (range, dest) in urls {
        if range.start > at {
            out.push(Span::styled(text[at..range.start].to_owned(), style.clone()));
        }
        let raw = &text[range.clone()];
        let span = if breakable {
            Span::styled(breakable_url(raw), style.clone().link(dest.as_str())).copy_as(raw)
        } else {
            Span::styled(raw.to_owned(), style.clone().link(dest.as_str()))
        };
        out.push(span);
        at = range.end;
    }
    if at < text.len() {
        out.push(Span::styled(text[at..].to_owned(), style.clone()));
    }
    out
}

/// Renders wrapped text via rtwk's `Text` layout with `LineBreaks::all()` and optional hanging
/// indent, preserving complete URL destinations across wrapped lines.
fn rich_block(text: &str, style: Style, indent: usize) -> AnyWidget {
    let indent = u16::try_from(indent).unwrap_or(u16::MAX);
    let urls = web_url_ranges(text);
    if urls.is_empty() {
        Text::new(text.to_owned())
            .style(style)
            .wrap(TextWrap::Word)
            .line_breaks(LineBreaks::all())
            .continuation_indent(indent)
            .into()
    } else {
        let spans = linked_spans_from(text, &urls, &style, true);
        Text::rich(spans)
            .style(style)
            .wrap(TextWrap::Word)
            .line_breaks(LineBreaks::all())
            .continuation_indent(indent)
            .into()
    }
}

/// Truncates `spans` to `max_width` cells on one line, preserving full URL destinations on
/// visible characters while stripping the hyperlink from the trailing `…`.
fn single_line_linked_spans(
    seg: Measure,
    spans: Vec<Span>,
    max_width: usize,
    fallback_style: &Style,
) -> Vec<Span> {
    let total: usize = spans.iter().map(|s| seg.width(&s.text)).sum();
    if total <= max_width {
        return spans;
    }
    if max_width == 0 {
        return Vec::new();
    }
    let keep_width = max_width.saturating_sub(1);
    let mut used = 0usize;
    let mut out = Vec::new();
    let mut ellipsis_style = fallback_style.clone();
    ellipsis_style.link = None;
    for span in spans {
        let w = seg.width(&span.text);
        if used + w <= keep_width {
            used += w;
            out.push(span);
            continue;
        }
        let mut cut = 0usize;
        for (a, b) in grapheme_boundaries(&span.text) {
            let gw = seg.width(&span.text[a..b]);
            if used + gw > keep_width {
                break;
            }
            used += gw;
            cut = b;
        }
        ellipsis_style = span.style.clone();
        ellipsis_style.link = None;
        if cut > 0 {
            out.push(Span::styled(span.text[..cut].to_owned(), span.style));
        }
        break;
    }
    out.push(Span::styled(ELLIPSIS, ellipsis_style));
    out
}

/// Builds grapheme-preserving spans for `name` with `match_indices` (char offsets) bolded.
fn matched_name_spans(name: &str, match_indices: &[usize], base: &Style) -> Vec<Span> {
    let bold = base.clone().merge(&Style::new().attrs(Attrs::BOLD));
    let mut iter = match_indices.iter().copied().peekable();
    let mut char_idx = 0usize;
    let mut spans = Vec::new();
    for (a, b) in grapheme_boundaries(name) {
        let grapheme = &name[a..b];
        let mut matched = false;
        for _ in grapheme.chars() {
            while iter.peek().is_some_and(|&idx| idx < char_idx) {
                iter.next();
            }
            if iter.peek().is_some_and(|&idx| idx == char_idx) {
                matched = true;
                iter.next();
            }
            char_idx += 1;
        }
        let style = if matched { bold.clone() } else { base.clone() };
        spans.push(Span::styled(grapheme.to_owned(), style));
    }
    spans
}

/// The styles of the rows.
#[derive(Clone, Debug)]
pub struct RowStyles {
    pub cursor: Style,
    /// The description of the cursor row: its accent, not bold (the oracle's
    /// `apply_row_state_style` takes the bold off secondary spans).
    pub cursor_description: Style,
    pub label: Style,
    pub description: Style,
    pub disabled: Style,
    /// What the roles of a row's runs add to the row's own style (merged on
    /// it, so a selected row's bold and accent stay under them).
    pub key: Style,
    pub success: Style,
    pub good: Style,
    pub warning: Style,
    pub info: Style,
    pub danger: Style,
}

impl RowStyles {
    /// The styles of the theme (`Tokens`), each role's own.
    pub fn of_theme(tokens: &crate::app::theme::Tokens) -> RowStyles {
        RowStyles {
            cursor: tokens.accent().attrs(Attrs::BOLD),
            cursor_description: tokens.accent(),
            label: Style::new(),
            description: tokens.dim(),
            disabled: tokens.dim(),
            key: Style::new().attrs(Attrs::UNDERLINE),
            success: tokens.success().attrs(Attrs::ITALIC),
            good: tokens.success(),
            warning: tokens.warning().attrs(Attrs::ITALIC),
            info: tokens.info(),
            danger: tokens.error(),
        }
    }

    /// The style of a run: its role's, a link over it.
    pub fn of_span(&self, span: &Run) -> Style {
        let style = self.of(span.role);
        match &span.link {
            Some(destination) => style.link(destination.as_str()),
            None => style,
        }
    }

    /// The style a run of `role` adds.
    pub fn of(&self, role: Role) -> Style {
        match role {
            Role::Plain => Style::new(),
            Role::Key => self.key.clone(),
            Role::Success => self.success.clone(),
            Role::Good => self.good.clone(),
            Role::Warning => self.warning.clone(),
            Role::Dim => self.description.clone(),
            Role::Strong => Style::new().attrs(Attrs::BOLD),
            Role::Info => self.info.clone(),
            Role::Danger => self.danger.clone(),
        }
    }
}

/// The words a row adds to what the model holds (strings.rs).
#[derive(Clone, Copy, Debug)]
pub struct Words {
    pub current: &'static str,
    pub disabled: &'static str,
    pub reason_after: &'static str,
    pub reason_alone: &'static str,
    pub reason_close: &'static str,
    /// The cell before a row's prefix: the cursor's mark, or blank.
    pub mark_on: &'static str,
    pub mark_off: &'static str,
    /// The rule row under a row with a section break.
    pub section_break: &'static str,
}

impl Words {
    /// The name with its marks.
    fn name(&self, row: &Row) -> String {
        let mut name = self.stem(row);
        name.push_str(self.suffix(row));
        name
    }

    /// The name and the mark of the row in use: what a column cuts.
    fn stem(&self, row: &Row) -> String {
        let mut name = row.name.clone();
        if row.current {
            name.push_str(self.current);
        }
        name
    }

    /// The mark of a disabled row, which stays after a cut name.
    fn suffix(&self, row: &Row) -> &'static str {
        if row.reason.is_some() {
            self.disabled
        } else {
            ""
        }
    }

    /// The description, the reason of a disabled row in it; `selected`: the
    /// one the cursor row shows.
    fn description(&self, row: &Row, selected: bool) -> Option<String> {
        let shown = if selected {
            row.selected_description
                .as_ref()
                .or(row.description.as_ref())
        } else {
            row.description.as_ref()
        };
        let text = shown.map(String::as_str).filter(|text| !text.is_empty());
        match (text, row.reason.as_deref()) {
            (Some(text), Some(reason)) => {
                Some([text, self.reason_after, reason, self.reason_close].concat())
            }
            (None, Some(reason)) => Some([self.reason_alone, reason].concat()),
            (text, None) => text.map(str::to_string),
        }
    }
}

/// What the list is made of.
pub struct Rows {
    /// One row per visible item, in order (`Browse::rows`).
    pub rows: Rc<Vec<Row>>,
    /// The item each row stands for: what the cursor holds.
    pub items: Rc<Vec<usize>>,
    pub selection: SelectionController<usize>,
    pub list: ListController,
    /// The items the list shows at once (`List::max_rows`).
    pub max_rows: usize,
    pub styles: RowStyles,
    /// One line per row, cut with an ellipsis (`SelectionRowDisplay::SingleLine`).
    pub single_line: bool,
    /// The label column is at least this many cells (`name_column_width`).
    pub name_width: Option<usize>,
    /// The description column hides when it would be narrower (cells).
    pub hide_description_below: Option<usize>,
    /// The words around the rows' names and descriptions.
    pub words: Words,
    /// What a tap on each row sends (empty: rows do not react).
    pub taps: Rc<Vec<Handler<PointerEvent>>>,
}

/// Where the cells of the rows go, measured at one width.
pub struct Layout {
    /// The label column, none when no row has a description.
    label: Option<i32>,
    /// The total row width measured for.
    room: usize,
    /// The lines each row takes.
    heights: Vec<i32>,
}

impl Rows {
    /// Whether `row` splits its name and description independently in two columns
    /// (`selection_popup_common::should_wrap_name_in_column`).
    fn splits_two_columns(&self, row: &Row, has_description: bool) -> bool {
        !self.single_line
            && has_description
            && row.wrap_indent.is_some()
            && row.reason.is_none()
            && row.match_indices.is_none()
            && row.prefix.is_empty()
            && row.prefix_spans.is_empty()
    }

    /// Measures the rows at `room` cells with the tree's segmenter.
    pub fn measure(&self, seg: Measure, room: usize) -> Layout {
        self.layout(
            &|text| max_line_width(seg, text),
            &|text, width| {
                let breaks = if web_url_ranges(text).is_empty() {
                    LineBreaks::TWK
                } else {
                    LineBreaks::all()
                };
                let measured = breakable_urls_text(text);
                measure::wrapped_lines(seg, &measured, width.max(1), breaks, 0)
            },
            &|text, width, indent| {
                let measured = breakable_urls_text(text);
                measure::wrapped_lines(seg, &measured, width.max(1), LineBreaks::all(), indent)
            },
            room,
        )
    }

    /// The most lines the list wants: the `max_rows` consecutive rows that
    /// take most (the oracle shows that many items at once).
    pub fn wanted(&self, layout: &Layout) -> i32 {
        self.tallest(&layout.heights)
    }

    /// The list, bounded to `height` lines: a `ListView` (`shrink_wrap`) over
    /// every entry, which scrolls under the `ListController` when the room is
    /// less than it wants.
    pub fn list(self: &Rc<Self>, layout: &Layout, height: i32) -> AnyWidget {
        let rows = self.clone();
        let label = layout.label;
        let room = layout.room;
        // A rule is an entry of its own: it takes one of the list's rows.
        let entries = Rc::new(self.entries());
        let list = ListView::builder(entries.len(), move |index| {
            match entries.get(index).copied().flatten() {
                Some(row) => rows.row(row, label, room),
                None => rows.rule(),
            }
        })
        .shrink_wrap(true)
        .controller(self.list.clone())
        .can_request_focus(false);
        let max_height = height.max(0);
        let min_height = if max_height > self.wanted(layout) {
            max_height
        } else {
            0
        };
        ConstrainedBox::new(
            BoxConstraints::new(0, i32::MAX, min_height, max_height),
            list,
        )
        .into()
    }

    /// The label column and the height of each row at `room` cells.
    fn layout(
        &self,
        width: &dyn Fn(&str) -> usize,
        lines: &dyn Fn(&str, usize) -> usize,
        two_col_lines: &dyn Fn(&str, usize, usize) -> usize,
        room: usize,
    ) -> Layout {
        let described = self
            .rows
            .iter()
            .any(|row| self.words.description(row, false).is_some());
        let label = described.then(|| {
            // The label column keeps 30% of the room (less the gap) for the
            // descriptions: a longer label wraps inside it.
            let cap = (room * 70 / 100).saturating_sub(2).max(1);
            // The oracle's rule is a disabled row of its own (`SECTION_BREAK_ROW`
            // in multi_select_picker.rs): its width sizes the column too.
            let rule = self
                .rows
                .iter()
                .any(|row| row.section_break)
                .then(|| width(self.words.section_break));
            let widest = self
                .rows
                .iter()
                .map(|row| self.hang(row, width) + width(&self.words.name(row)))
                .chain(rule)
                .max()
                .unwrap_or(0);
            self.name_width
                .map_or(widest, |own| own.max(widest))
                .min(cap)
        });
        // A column left narrower than the oracle's minimum hides, and every
        // row has the whole room (`HideWhenNarrow`).
        let label = label.filter(|label| {
            self.hide_description_below
                .is_none_or(|least| room.saturating_sub(label + 2) >= least)
        });
        let heights = self
            .rows
            .iter()
            .flat_map(|row| {
                let rule = row.section_break.then_some(1);
                let height = if self.single_line {
                    1
                } else {
                    self.row_height(row, label, width, lines, two_col_lines, room)
                };
                [Some(height), rule].into_iter().flatten()
            })
            .collect();
        Layout {
            label: label.and_then(|label| i32::try_from(label).ok()),
            room,
            heights,
        }
    }

    /// The list's entries: a row, or `None` for the rule under it.
    fn entries(&self) -> Vec<Option<usize>> {
        let mut entries = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            entries.push(Some(index));
            if row.section_break {
                entries.push(None);
            }
        }
        entries
    }

    /// The cells before a row's name: the cursor's mark, the prefix, the runs.
    fn hang(&self, row: &Row, width: &dyn Fn(&str) -> usize) -> usize {
        width(self.words.mark_off)
            + width(&row.prefix)
            + row
                .prefix_spans
                .iter()
                .map(|span| width(&span.text))
                .sum::<usize>()
    }

    /// The rule row of a section break: dim, one line.
    fn rule(&self) -> AnyWidget {
        Text::line(self.words.section_break.to_string())
            .style(self.styles.disabled.clone())
            .into()
    }

    /// The lines one row takes at `room` cells, its label column at `label`.
    fn row_height(
        &self,
        row: &Row,
        label: Option<usize>,
        width: &dyn Fn(&str) -> usize,
        lines: &dyn Fn(&str, usize) -> usize,
        two_col_lines: &dyn Fn(&str, usize, usize) -> usize,
        room: usize,
    ) -> i32 {
        let hung = self.hang(row, width);
        let name = self.words.name(row);
        let whole_lines = || {
            if name.is_empty() && !row.prefix_spans.is_empty() {
                let text: String = row
                    .prefix_spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect();
                let gutter_w = width(self.words.mark_off) + width(&row.prefix);
                two_col_lines(&text, room.saturating_sub(gutter_w), 0)
            } else {
                lines(&name, room.saturating_sub(hung))
            }
        };
        let taken = match label {
            Some(label) => {
                let text = |selected| self.words.description(row, selected);
                let beside = room.saturating_sub(label + 2);
                let described = [text(false), text(true)]
                    .iter()
                    .flatten()
                    .map(|text| lines(text, beside))
                    .max()
                    .unwrap_or(1);
                let whole = whole_lines();
                let name_lines = [false, true]
                    .into_iter()
                    .map(|selected| {
                        let has_desc = text(selected).is_some();
                        if !has_desc {
                            whole
                        } else if self.splits_two_columns(row, has_desc) {
                            let indent = row.wrap_indent.unwrap_or(0).min(label.saturating_sub(1));
                            two_col_lines(&name, label, indent)
                        } else {
                            1
                        }
                    })
                    .max()
                    .unwrap_or(1);
                name_lines.max(described)
            }
            None => whole_lines(),
        };
        i32::try_from(taken).unwrap_or(1)
    }

    /// The lines of the `max_rows` consecutive rows that take most.
    fn tallest(&self, heights: &[i32]) -> i32 {
        let count = self.max_rows.min(heights.len());
        (0..=heights.len() - count)
            .map(|start| heights[start..start + count].iter().sum())
            .max()
            .unwrap_or(0)
    }

    /// Builds `Span`s for `row.prefix_spans`, linking any raw web URLs.
    fn prefix_spans_for(&self, row: &Row, breakable: bool) -> Vec<Span> {
        let mut out = Vec::new();
        for span in &row.prefix_spans {
            let role_style = self.styles.of_span(span);
            if span.link.is_none() {
                let urls = web_url_ranges(&span.text);
                if !urls.is_empty() {
                    out.extend(linked_spans_from(&span.text, &urls, &role_style, breakable));
                    continue;
                }
            }
            out.push(Span::styled(span.text.clone(), role_style));
        }
        out
    }

    /// A cell's text: wrapped by word, or one line cut with an ellipsis.
    fn text(&self, seg: Measure, data: String, width: usize, style: Style) -> AnyWidget {
        let urls = web_url_ranges(&data);
        if self.single_line {
            if !urls.is_empty() {
                let spans = single_line_linked_spans(
                    seg,
                    linked_spans_from(&data, &urls, &style, false),
                    width,
                    &style,
                );
                Text::rich_line(spans).style(style).into()
            } else {
                Text::line(data)
                    .style(style)
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            }
        } else if !urls.is_empty() {
            rich_block(&data, style, 0)
        } else {
            Text::new(data).style(style).wrap(TextWrap::Word).into()
        }
    }

    /// The row at `index`, in a builder that redraws it when the cursor moves.
    fn row(self: &Rc<Self>, index: usize, label: Option<i32>, room: usize) -> AnyWidget {
        let rows = self.clone();
        let item = rows.items.get(index).copied();
        let tap = rows.taps.get(index).cloned();
        let cursor = rows.selection.clone();
        let built = ListenableBuilder::new(cursor.listenable(), move |cx, _| {
            let on = item.is_some() && cursor.cursor() == item;
            rows.cells(index, on, label, room, segmenter_of(cx))
        });
        match tap {
            Some(on_tap) => GestureDetector::new().on_tap(on_tap).child(built).into(),
            None => built.into(),
        }
    }

    fn cells(
        &self,
        index: usize,
        cursor: bool,
        label_width: Option<i32>,
        room: usize,
        seg: Measure,
    ) -> AnyWidget {
        let Some(row) = self.rows.get(index) else {
            return AnyWidget::default();
        };
        let styles = &self.styles;
        let (label_style, description_style) = if row.disabled {
            (styles.disabled.clone(), styles.disabled.clone())
        } else if cursor {
            (styles.cursor.clone(), styles.cursor_description.clone())
        } else {
            (styles.label.clone(), styles.description.clone())
        };
        let mark = if cursor {
            self.words.mark_on
        } else {
            self.words.mark_off
        };
        let gutter = [mark, row.prefix.as_str()].concat();
        let name = self.words.name(row);
        let desc = self.words.description(row, cursor);
        let described = label_width.is_some() && desc.is_some();

        // Two-column wrapped row: left and right columns wrap independently with a 2-cell gap.
        if let (Some(text), Some(width)) = (desc.as_deref(), label_width)
            && self.splits_two_columns(row, true)
        {
            let left_w = usize::try_from(width).unwrap_or(1).max(1);
            let indent = row.wrap_indent.unwrap_or(0).min(left_w.saturating_sub(1));
            let left = rich_block(&name, label_style, indent);
            let right = rich_block(text, description_style, 0);
            return Line::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(Some(width), None, Some(left)))
                .child(SizedBox::new(Some(2), None, None))
                .child(Expanded::new(1, right))
                .into();
        }

        // The gutter (with the runs of the row) stays put; a name that wraps
        // hangs after it.
        let mut head = Vec::new();
        if !gutter.is_empty() {
            head.push(Span::new(gutter.clone()));
        }
        head.extend(self.prefix_spans_for(row, false));
        let head_width: usize = seg.width(mark)
            + seg.width(&row.prefix)
            + row
                .prefix_spans
                .iter()
                .map(|span| seg.width(&span.text))
                .sum::<usize>();
        let col_limit = label_width
            .and_then(|w| usize::try_from(w).ok())
            .map(|w| w.saturating_add(1))
            .unwrap_or(room);

        let label: AnyWidget = if self.single_line {
            let limit = if described { col_limit } else { room };
            if let Some(indices) = &row.match_indices {
                head.extend(matched_name_spans(&name, indices, &label_style));
            } else {
                let urls = web_url_ranges(&name);
                if !urls.is_empty() {
                    head.extend(linked_spans_from(&name, &urls, &label_style, false));
                } else if !name.is_empty() {
                    head.push(Span::new(name));
                }
            }
            if head.iter().any(|span| span.style.link.is_some()) {
                let spans = single_line_linked_spans(seg, head, limit, &label_style);
                Text::rich_line(spans).style(label_style).into()
            } else {
                Text::rich_line(head)
                    .style(label_style)
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            }
        } else if described {
            // Beside a description the name is one line cut with an ellipsis
            // at the label column; the mark of a disabled row stays after it.
            let stem = self.words.stem(row);
            let suffix = self.words.suffix(row);
            let max_stem = col_limit
                .saturating_sub(head_width)
                .saturating_sub(seg.width(suffix));
            let stem_urls = web_url_ranges(&stem);
            let stem_widget: AnyWidget = if let Some(indices) = &row.match_indices {
                let spans = matched_name_spans(&stem, indices, &label_style);
                Text::rich_line(spans)
                    .style(label_style.clone())
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            } else if !stem_urls.is_empty() {
                let spans = single_line_linked_spans(
                    seg,
                    linked_spans_from(&stem, &stem_urls, &label_style, false),
                    max_stem,
                    &label_style,
                );
                Text::rich_line(spans).style(label_style.clone()).into()
            } else {
                Text::line(stem)
                    .style(label_style.clone())
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            };
            let mut line = Line::new().cross_axis_alignment(CrossAxisAlignment::Start);
            if !head.is_empty() {
                line = line.child(Text::rich_line(head).style(label_style.clone()));
            }
            line = line.child(Flexible::new(1, stem_widget));
            if !suffix.is_empty() {
                line = line.child(Text::line(suffix.to_string()).style(label_style));
            }
            line.into()
        } else if name.is_empty() && !row.prefix_spans.is_empty() {
            let wrapped: AnyWidget = Text::rich(self.prefix_spans_for(row, true))
                .style(label_style.clone())
                .wrap(TextWrap::Word)
                .line_breaks(LineBreaks::all())
                .into();
            if gutter.is_empty() {
                wrapped
            } else {
                Line::new()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .child(Text::line(gutter).style(label_style))
                    .child(Expanded::new(1, wrapped))
                    .into()
            }
        } else {
            let avail = room.saturating_sub(head_width).max(1);
            let mut line = Line::new().cross_axis_alignment(CrossAxisAlignment::Start);
            if !head.is_empty() {
                line = line.child(Text::rich_line(head).style(label_style.clone()));
            }
            line.child(Expanded::new(1, self.text(seg, name, avail, label_style)))
                .into()
        };
        match (desc, label_width) {
            (Some(text), Some(width)) => {
                let right_w = room
                    .saturating_sub(usize::try_from(width).unwrap_or(0) + 2)
                    .max(1);
                Line::new()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    // The oracle cuts a long name to the column's width and adds
                    // the ellipsis after it, in the first cell of the gap.
                    .child(SizedBox::new(Some(width + 1), None, Some(label)))
                    .child(SizedBox::new(Some(1), None, None))
                    .child(Expanded::new(
                        1,
                        self.text(seg, text, right_w, description_style),
                    ))
                    .into()
            }
            _ => label,
        }
    }
}
