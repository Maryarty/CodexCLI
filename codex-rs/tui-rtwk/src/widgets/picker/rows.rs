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

use std::ops::Range;
use std::rc::Rc;

use linkify::{LinkFinder, LinkKind};
use rtwk::controls::SelectionController;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{CrossAxisAlignment, Expanded, Flexible, Row as Line, SizedBox};
use rtwk::scroll::{ListController, ListView};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Handler};
use rtwk_core::unicode::grapheme_boundaries;

use super::list::{Role, Row, Span as Run};

use crate::widgets::measure::{self, Measure};

/// Extra width for halfwidth katakana voiced/semi-voiced sound marks (`\u{FF9E}`, `\u{FF9F}`),
/// which terminals and Ratatui count as a second cell beside the base kana (`tui/src/width.rs`).
fn sound_mark_extra(text: &str) -> usize {
    text.chars()
        .filter(|ch| matches!(ch, '\u{FF9E}' | '\u{FF9F}'))
        .count()
}

/// Terminal cell width matching the oracle's `display_width`.
fn cell_width(seg: Measure, text: &str) -> usize {
    seg.width(text) + sound_mark_extra(text)
}

/// Maximum line width of a possibly multi-line string.
fn max_line_width(seg: Measure, text: &str) -> usize {
    text.split('\n')
        .map(|line| cell_width(seg, line))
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

/// Annotates `text[slice]` with complete URL destinations from `urls` (whose offsets are into `text`).
fn linked_slice_spans(
    text: &str,
    slice: Range<usize>,
    urls: &[(Range<usize>, String)],
    style: &Style,
) -> Vec<Span> {
    if slice.is_empty() {
        return Vec::new();
    }
    if urls.is_empty() {
        return vec![Span::styled(text[slice].to_owned(), style.clone())];
    }
    let mut out = Vec::new();
    let mut at = slice.start;
    for (range, dest) in urls {
        if range.end <= at {
            continue;
        }
        if range.start >= slice.end {
            break;
        }
        let link_start = range.start.max(at);
        let link_end = range.end.min(slice.end);
        if link_start > at {
            out.push(Span::styled(text[at..link_start].to_owned(), style.clone()));
        }
        if link_end > link_start {
            out.push(Span::styled(
                text[link_start..link_end].to_owned(),
                style.clone().link(dest.as_str()),
            ));
        }
        at = link_end;
    }
    if at < slice.end {
        out.push(Span::styled(text[at..slice.end].to_owned(), style.clone()));
    }
    out
}

/// Whether `ch` is a CJK ideograph/kana/hangul that allows line breaks between adjacent characters.
fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
    )
}

/// Breaks one paragraph `part` (no `'\n'`) into byte ranges fitting `width` cells, honoring
/// URL break opportunities (whitespace, `/`, `?`, `-`, CJK) and halfwidth sound-mark widths.
fn break_paragraph_ranges(
    seg: Measure,
    part: &str,
    width: usize,
    subsequent_indent: usize,
) -> Vec<Range<usize>> {
    let width = width.max(1);
    if part.is_empty() {
        return std::iter::once(0..0).collect();
    }
    let graphemes: Vec<(usize, usize, usize)> = grapheme_boundaries(part)
        .map(|(a, b)| (a, b, cell_width(seg, &part[a..b])))
        .collect();
    if graphemes.is_empty() {
        return std::iter::once(0..0).collect();
    }

    // Split into breakable atoms (each atom keeps trailing non-space punctuation like `/`, `?`, `-`).
    let mut atoms: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while i < graphemes.len() {
        let start = graphemes[i].0;
        let g = &part[graphemes[i].0..graphemes[i].1];
        if g.chars().all(char::is_whitespace) {
            while i < graphemes.len()
                && part[graphemes[i].0..graphemes[i].1]
                    .chars()
                    .all(char::is_whitespace)
            {
                i += 1;
            }
            atoms.push(start..graphemes[i - 1].1);
            continue;
        }
        let mut end = graphemes[i].1;
        i += 1;
        while i < graphemes.len() {
            let prev = &part[graphemes[i - 1].0..graphemes[i - 1].1];
            let curr = &part[graphemes[i].0..graphemes[i].1];
            if curr.chars().all(char::is_whitespace) {
                break;
            }
            let prev_ch = prev.chars().next();
            let curr_ch = curr.chars().next();
            // Break after `/` (unless next is also `/`, keeping `://` together), `?`, or `-`.
            let after_punct = matches!(prev_ch, Some('/' | '?' | '-'))
                && !(prev_ch == Some('/') && curr_ch == Some('/'))
                && !(prev_ch == Some('-') && curr_ch == Some('-'));
            let cjk_pair = prev_ch.is_some_and(is_cjk_char) && curr_ch.is_some_and(is_cjk_char);
            if after_punct || cjk_pair {
                break;
            }
            end = graphemes[i].1;
            i += 1;
        }
        atoms.push(start..end);
    }

    let mut lines: Vec<Range<usize>> = Vec::new();
    let mut line_start: Option<usize> = None;
    let mut line_end = 0usize;
    let mut line_w = 0usize;
    let mut pending_ws_w = 0usize;

    let limit_for = |line_count: usize| -> usize {
        if line_count == 0 {
            width
        } else {
            width.saturating_sub(subsequent_indent).max(1)
        }
    };

    for atom in atoms {
        let text = &part[atom.clone()];
        let w = cell_width(seg, text);
        if text.chars().all(char::is_whitespace) {
            if line_start.is_some() {
                pending_ws_w = w;
            } else {
                line_start = Some(atom.start);
                line_end = atom.end;
                line_w = w;
            }
            continue;
        }

        let lim = limit_for(lines.len());
        if line_start.is_some() && line_w + pending_ws_w + w <= lim {
            line_end = atom.end;
            line_w += pending_ws_w + w;
            pending_ws_w = 0;
            continue;
        }

        if let Some(start) = line_start.take() {
            lines.push(start..line_end);
            pending_ws_w = 0;
        }

        let lim = limit_for(lines.len());
        if w <= lim {
            line_start = Some(atom.start);
            line_end = atom.end;
            line_w = w;
        } else {
            // Hard-break oversized atom on grapheme boundaries.
            let mut cur_start = atom.start;
            let mut cur_end = atom.start;
            let mut cur_w = 0usize;
            for (sub_a, sub_b) in grapheme_boundaries(text) {
                let g_start = atom.start + sub_a;
                let g_end = atom.start + sub_b;
                let gw = cell_width(seg, &part[g_start..g_end]);
                let lim = limit_for(lines.len());
                if cur_w > 0 && cur_w + gw > lim {
                    lines.push(cur_start..cur_end);
                    cur_start = g_start;
                    cur_end = g_end;
                    cur_w = gw;
                } else {
                    cur_end = g_end;
                    cur_w += gw;
                }
            }
            line_start = Some(cur_start);
            line_end = cur_end;
            line_w = cur_w;
        }
    }

    if let Some(start) = line_start {
        lines.push(start..line_end);
    } else if lines.is_empty() {
        lines.push(0..0);
    }
    lines
}

const NEWLINE: &str = "\n";
const ELLIPSIS: &str = "\u{2026}";

/// Breaks `text` (preserving hard `'\n'` breaks) into byte ranges into `text`.
fn split_line_ranges(
    seg: Measure,
    text: &str,
    width: usize,
    subsequent_indent: usize,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for part in text.split('\n') {
        if part.is_empty() {
            out.push(offset..offset);
        } else {
            for r in break_paragraph_ranges(seg, part, width, subsequent_indent) {
                out.push((offset + r.start)..(offset + r.end));
            }
        }
        offset += part.len() + 1;
    }
    if out.is_empty() {
        out.push(0..0);
    }
    out
}

/// Builds a multi-line `Text::rich` widget preserving URL links and optional hanging indent.
fn rich_text_lines(
    seg: Measure,
    text: &str,
    width: usize,
    subsequent_indent: usize,
    style: &Style,
) -> AnyWidget {
    let urls = web_url_ranges(text);
    let ranges = split_line_ranges(seg, text, width, subsequent_indent);
    let indent_str = measure::spaces(subsequent_indent);
    let mut spans = Vec::new();
    for (idx, range) in ranges.into_iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(NEWLINE, style.clone()));
            if subsequent_indent > 0 {
                spans.push(Span::styled(indent_str.clone(), style.clone()));
            }
        }
        spans.extend(linked_slice_spans(text, range, &urls, style));
    }
    Text::rich(spans)
        .style(style.clone())
        .wrap(TextWrap::None)
        .into()
}

/// Builds a single-line truncated `Vec<Span>` for `text` at `max_width` cells, preserving full URL
/// destinations on visible URL characters while keeping the trailing `…` unlinked.
fn single_line_linked_spans(
    seg: Measure,
    text: &str,
    max_width: usize,
    style: &Style,
) -> Vec<Span> {
    let urls = web_url_ranges(text);
    if cell_width(seg, text) <= max_width {
        return linked_slice_spans(text, 0..text.len(), &urls, style);
    }
    if max_width == 0 {
        return Vec::new();
    }
    let keep_width = max_width.saturating_sub(1);
    let mut used = 0usize;
    let mut cut = 0usize;
    for (a, b) in grapheme_boundaries(text) {
        let gw = cell_width(seg, &text[a..b]);
        if used + gw > keep_width {
            break;
        }
        used += gw;
        cut = b;
    }
    let mut spans = linked_slice_spans(text, 0..cut, &urls, style);
    spans.push(Span::styled(ELLIPSIS, style.clone()));
    spans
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
                if !web_url_ranges(text).is_empty() || sound_mark_extra(text) > 0 {
                    split_line_ranges(seg, text, width.max(1), 0).len().max(1)
                } else {
                    measure::rows(seg, text, width.max(1)).len().max(1)
                }
            },
            &|text, width, indent| split_line_ranges(seg, text, width.max(1), indent).len().max(1),
            room,
        )
    }

    /// The most lines the list wants: the `max_rows` consecutive rows that
    /// take most (the oracle shows that many items at once).
    pub fn wanted(&self, layout: &Layout) -> i32 {
        self.tallest(&layout.heights)
    }

    /// The list, `height` lines high: a `ListView` over every entry, which
    /// scrolls under the `ListController` when the room is less than it wants.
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
        .controller(self.list.clone())
        .can_request_focus(false);
        SizedBox::new(None, Some(height), Some(list.into())).into()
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
                let whole = lines(&name, room.saturating_sub(hung));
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
            None => lines(&name, room.saturating_sub(hung)),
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

    /// A cell's text: wrapped by word, or one line cut with an ellipsis.
    fn text(&self, seg: Measure, data: String, width: usize, style: Style) -> AnyWidget {
        let has_url = !web_url_ranges(&data).is_empty();
        if self.single_line {
            if has_url {
                let spans = single_line_linked_spans(seg, &data, width, &style);
                Text::rich_line(spans).style(style).into()
            } else {
                Text::line(data)
                    .style(style)
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            }
        } else if has_url || sound_mark_extra(&data) > 0 {
            rich_text_lines(seg, &data, width, 0, &style)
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
            let right_w = room.saturating_sub(left_w + 2).max(1);
            let indent = row.wrap_indent.unwrap_or(0).min(left_w.saturating_sub(1));
            let left = rich_text_lines(seg, &name, left_w, indent, &label_style);
            let right = rich_text_lines(seg, text, right_w, 0, &description_style);
            return Line::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(Some(width), None, Some(left)))
                .child(SizedBox::new(Some(2), None, None))
                .child(Expanded::new(1, right))
                .into();
        }

        // Fuzzy-matched plain described row: render as one rich line so SGR resets cleanly
        // between a bold emoji grapheme and the padding spaces before the description column.
        if let (Some(text), Some(width), Some(indices)) =
            (desc.as_deref(), label_width, row.match_indices.as_deref())
            && !self.single_line
            && gutter.is_empty()
            && row.prefix_spans.is_empty()
            && self.words.suffix(row).is_empty()
        {
            let stem = self.words.stem(row);
            let mut spans = matched_name_spans(&stem, indices, &label_style);
            let used = cell_width(seg, &stem);
            let desc_col = usize::try_from(width).unwrap_or(0) + 2;
            let gap = desc_col.saturating_sub(used).max(2);
            spans.push(Span::styled(measure::spaces(gap), Style::new()));
            spans.push(Span::styled(text.to_owned(), description_style));
            return Text::rich_line(spans).into();
        }

        // The gutter (with the runs of the row) stays put; a name that wraps
        // hangs after it.
        let mut head = Vec::new();
        if !gutter.is_empty() {
            head.push(Span::new(gutter));
        }
        for span in &row.prefix_spans {
            let role_style = styles.of_span(span);
            if span.link.is_none() && !web_url_ranges(&span.text).is_empty() {
                let urls = web_url_ranges(&span.text);
                head.extend(linked_slice_spans(
                    &span.text,
                    0..span.text.len(),
                    &urls,
                    &role_style,
                ));
            } else {
                head.push(Span::styled(span.text.clone(), role_style));
            }
        }
        let head_width: usize = cell_width(seg, mark)
            + cell_width(seg, &row.prefix)
            + row
                .prefix_spans
                .iter()
                .map(|span| cell_width(seg, &span.text))
                .sum::<usize>();
        let col_limit = label_width
            .and_then(|w| usize::try_from(w).ok())
            .map(|w| w.saturating_add(1))
            .unwrap_or(room);

        let label: AnyWidget = if self.single_line {
            let max_name = if described {
                col_limit.saturating_sub(head_width)
            } else {
                room.saturating_sub(head_width)
            };
            if let Some(indices) = &row.match_indices {
                head.extend(matched_name_spans(&name, indices, &label_style));
                Text::rich_line(head)
                    .style(label_style)
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            } else if !web_url_ranges(&name).is_empty() {
                head.extend(single_line_linked_spans(seg, &name, max_name, &label_style));
                Text::rich_line(head).style(label_style).into()
            } else {
                head.push(Span::new(name));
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
                .saturating_sub(cell_width(seg, suffix));
            let stem_widget: AnyWidget = if let Some(indices) = &row.match_indices {
                let spans = matched_name_spans(&stem, indices, &label_style);
                Text::rich_line(spans)
                    .style(label_style.clone())
                    .overflow(TextOverflow::Ellipsis)
                    .into()
            } else if !web_url_ranges(&stem).is_empty() {
                let spans = single_line_linked_spans(seg, &stem, max_stem, &label_style);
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
