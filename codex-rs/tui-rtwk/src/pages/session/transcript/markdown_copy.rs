//! What a selection of a Markdown message copies besides its text (oracle `markdown_copy.rs`,
//! `transcript_view/selection.rs` `copy_selected_text_with`): the selected words with the
//! semantic formatting they had, as balanced Markdown, which the host renders to the HTML flavour
//! of the clipboard (`CopyFormat::MarkdownSelection`). The plain flavour is the text the area
//! selected, unchanged. A selection that is only code, or only a code span, offers no Markdown:
//! it stays literal. Rich selections keep the selected words and their emphasis, strong, strike,
//! code and links, the list markers and quote marks of the blocks, a heading's `#`s, and fence a
//! code block that is selected with prose; they do not reproduce the whole response's source
//! spelling (`/copy` does).
//!
//! The oracle annotates each rendered line with [`Line`]; here each [`Node`] (one `Text` of the
//! `MarkdownView`, `markdown_text`) carries it, and a selection is addressed as the nodes it spans
//! and a byte range of each, which [`locate`] finds from the text the area copied and the offsets
//! it tells (`SelectionAreaController::start`/`end`: the area gives the render object of a `Text`
//! and no more, so the node is found by its text). A selection that runs over more than one
//! message, or over a table, is left plain.

use std::collections::BTreeMap;
use std::ops::Range;

use super::markdown_text::Node;
use std::sync::Arc;

/// Where a node sits in its Markdown table, for single-cell and rectangular table copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableCell {
    pub table_id: usize,
    pub row: usize,
    pub col: usize,
    pub alignments: Arc<[&'static str]>,
}

/// What a run of a node's text is wrapped in, outermost first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Inline {
    Link(Arc<str>),
    Delimiter(&'static str),
    Code,
    Ignored,
}

/// The semantic annotations of one Markdown node, in byte offsets of the node's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub prefix: String,
    pub continuation: String,
    pub item_prefix: String,
    pub code: bool,
    pub table: bool,
    pub table_cell: Option<TableCell>,
    pub heading: usize,
    pub hard_breaks: Vec<usize>,
    pub(crate) runs: Vec<(Range<usize>, Vec<Inline>)>,
    pub(crate) literal: Vec<Range<usize>>,
}

/// Bounds a retained inline stack independently of how deeply the source nests.
const MAX_DEPTH: usize = 64;

impl Line {
    /// A code block.
    pub fn code() -> Line {
        Line {
            code: true,
            ..Line::default()
        }
    }

    /// A table cell.
    pub fn cell() -> Line {
        Line {
            table: true,
            ..Line::default()
        }
    }

    /// The next `length` bytes of the node's text are wrapped in `inline`.
    pub fn push(&mut self, length: usize, inline: &[Inline]) {
        if length == 0 {
            return;
        }
        let inline = &inline[..inline.len().min(MAX_DEPTH)];
        let literal = inline.iter().any(|mark| matches!(mark, Inline::Code));
        let mut inline: Vec<Inline> = inline
            .iter()
            .filter(|mark| !matches!(mark, Inline::Ignored))
            .cloned()
            .collect();
        inline.sort();
        inline.dedup();
        let start = self.runs.last().map_or(0, |(range, _)| range.end);
        // literal spans stay apart so they never split a prose run's escaping
        if literal {
            if let Some(range) = self.literal.last_mut()
                && range.end == start
            {
                range.end += length;
            } else {
                self.literal.push(start..start + length);
            }
        }
        if let Some((range, previous)) = self.runs.last_mut()
            && previous == &inline
        {
            range.end += length;
        } else {
            self.runs.push((start..start + length, inline));
        }
    }

    fn is_literal(&self, range: &Range<usize>) -> bool {
        !range.is_empty()
            && self
                .literal
                .iter()
                .any(|literal| literal.start <= range.start && range.end <= literal.end)
    }

    /// The Markdown of `range` of `text`, its later lines starting with `continuation`.
    fn render(&self, text: &str, range: Range<usize>, depth: usize, continuation: &str) -> String {
        self.render_in(text, range, depth, continuation, false)
    }

    fn render_in(
        &self,
        text: &str,
        range: Range<usize>,
        depth: usize,
        continuation: &str,
        in_table_cell: bool,
    ) -> String {
        let mut out = String::new();
        let first = self.runs.partition_point(|(run, _)| run.end <= range.start);
        let mut runs = self.runs[first..]
            .iter()
            .take_while(|(run, _)| run.start < range.end)
            .peekable();
        while let Some((run, inline)) = runs.next() {
            let start = run.start.max(range.start);
            let mut end = run.end.min(range.end);
            if start >= end {
                continue;
            }
            let mark = inline.get(depth);
            while let Some((next, inline)) = runs.peek()
                && next.start == end
                && inline.get(depth) == mark
                && end < range.end
            {
                end = next.end.min(range.end);
                runs.next();
            }
            match mark {
                Some(Inline::Code) => {
                    let raw = &text[start..end];
                    let content = if in_table_cell {
                        std::borrow::Cow::Owned(raw.replace('|', "\\|"))
                    } else {
                        std::borrow::Cow::Borrowed(raw)
                    };
                    let fence = fence(&content, 1);
                    let padded = (content.starts_with(['`', ' ']) || content.ends_with(['`', ' ']))
                        && !content.chars().all(|ch| ch == ' ');
                    let padding = if padded { " " } else { "" };
                    append(
                        &mut out,
                        &format!("{fence}{padding}{content}{padding}{fence}"),
                    );
                }
                Some(mark) => {
                    let body =
                        self.render_in(text, start..end, depth + 1, continuation, in_table_cell);
                    let trimmed = body.trim();
                    if trimmed.is_empty() {
                        out.push_str(&body);
                        continue;
                    }
                    out.push_str(&body[..body.len() - body.trim_start().len()]);
                    match mark {
                        Inline::Delimiter(delimiter) => {
                            append(&mut out, &format!("{delimiter}{trimmed}{delimiter}"));
                        }
                        Inline::Link(destination) => {
                            let destination = destination
                                .replace('\\', "\\\\")
                                .replace('&', "&amp;")
                                .replace('<', "%3C")
                                .replace('>', "%3E")
                                .replace('|', "%7C")
                                .replace('\n', "%0A")
                                .replace('\r', "%0D");
                            append(&mut out, &format!("[{trimmed}](<{destination}>)"));
                        }
                        Inline::Code | Inline::Ignored => {}
                    }
                    out.push_str(&body[body.trim_end().len()..]);
                }
                None => {
                    let marks = self.heading.min(end).max(start);
                    out.push_str(&text[start..marks]);
                    append(&mut out, &self.prose(text, marks..end, continuation));
                }
            }
        }
        out
    }

    /// Plain words as Markdown: escaped, a hard break kept as one, a later line indented.
    fn prose(&self, text: &str, range: Range<usize>, continuation: &str) -> String {
        let mut out = String::new();
        let mut at = range.start;
        for (offset, _) in text[range.clone()].match_indices('\n') {
            let line_break = range.start + offset;
            out.push_str(&escape(&text[at..line_break]));
            out.push_str(if self.hard_breaks.contains(&line_break) {
                "  \n"
            } else {
                "\n"
            });
            out.push_str(continuation);
            at = line_break + 1;
        }
        out.push_str(&escape(&text[at..range.end]));
        out
    }
}

/// One node's part in a selection.
#[derive(Clone, Copy)]
pub struct Selected<'a> {
    pub node: &'a Node,
    /// The selected bytes of the node's text.
    pub range: (usize, usize),
}

impl Selected<'_> {
    fn bytes(&self) -> Range<usize> {
        self.range.0..self.range.1
    }

    fn empty(&self) -> bool {
        self.range.0 >= self.range.1
    }
}

/// Where `text`, as a `SelectionArea` copied it, lies in `nodes`: the nodes it spans, whole but
/// for the first and the last, as `(node, bytes)`. `from` and `to` are the offsets the area tells
/// for the first and the last node, when it tells them; the first place that fits is taken (the
/// same words twice in a message with the same offsets look the same to the reader).
pub fn locate(
    nodes: &[Node],
    text: &str,
    from: Option<usize>,
    to: Option<usize>,
) -> Option<Vec<(usize, Range<usize>)>> {
    if text.is_empty() {
        return None;
    }
    for (first, node) in nodes.iter().enumerate() {
        let starts: Vec<usize> = match from {
            Some(at) if at <= node.text.len() && node.text.is_char_boundary(at) => vec![at],
            Some(_) => continue,
            None => node
                .text
                .char_indices()
                .map(|(at, _)| at)
                .chain([node.text.len()])
                .collect(),
        };
        for start in starts {
            let suffix = &node.text[start..];
            // all of it in this node
            if suffix.starts_with(text) {
                let end = start + text.len();
                if to.is_none_or(|to| to == end) {
                    return Some(vec![(first, start..end)]);
                }
            }
            if suffix.is_empty() || !text.starts_with(suffix) {
                continue;
            }
            if let Some(found) = follow(nodes, first, start, &text[suffix.len()..], to) {
                return Some(found);
            }
        }
    }
    None
}

/// The nodes after `first` that `rest` is the text of.
fn follow(
    nodes: &[Node],
    first: usize,
    start: usize,
    mut rest: &str,
    to: Option<usize>,
) -> Option<Vec<(usize, Range<usize>)>> {
    let mut found = vec![(first, start..nodes[first].text.len())];
    let mut pending_sep: Option<&str> = None;
    for (at, node) in nodes.iter().enumerate().skip(first + 1) {
        // SelectionArea omits empty Text widgets (e.g. empty table cells); skip them while
        // preserving a "\n\n" gap between header and body rows.
        if node.copy.table && node.text.is_empty() {
            if pending_sep != Some("\n\n") {
                pending_sep = Some(node.before);
            }
            continue;
        }
        let sep = match pending_sep.take() {
            Some("\n\n") => "\n\n",
            _ => node.before,
        };
        rest = if node.copy.table && nodes[first].copy.table {
            rest.strip_prefix("\n\n")
                .or_else(|| rest.strip_prefix("\n"))?
        } else {
            rest.strip_prefix(sep)?
        };
        if let Some(after) = rest.strip_prefix(node.text.as_str()) {
            found.push((at, 0..node.text.len()));
            if after.is_empty() {
                return to.is_none_or(|to| to == node.text.len()).then_some(found);
            }
            rest = after;
        } else if node.text.starts_with(rest) {
            found.push((at, 0..rest.len()));
            return to.is_none_or(|to| to == rest.len()).then_some(found);
        } else {
            return None;
        }
    }
    None
}

/// The Markdown of a selection of `nodes` that reads `text`: none where it is not a rich one (only
/// code, only a code span, a table) or `text` is not in the nodes.
pub fn serialize(
    nodes: &[Node],
    text: &str,
    from: Option<usize>,
    to: Option<usize>,
) -> Option<String> {
    let found = locate(nodes, text, from, to)?;
    let lines: Vec<Selected<'_>> = found
        .iter()
        .map(|(at, range)| Selected {
            node: &nodes[*at],
            range: (range.start, range.end),
        })
        .collect();
    selection(&lines)
}

/// The Markdown of the nodes' selected parts: the oracle's `render_selection`, which is a line
/// to it where a node is a `Text` here.
pub fn selection(lines: &[Selected<'_>]) -> Option<String> {
    // a selection inside one code span is the words it selects
    if let [line] = lines
        && line.node.copy.is_literal(&line.bytes())
    {
        return None;
    }
    let content: Vec<&Selected<'_>> = lines.iter().filter(|line| !line.empty()).collect();
    if content.iter().any(|line| line.node.copy.table) {
        return None;
    }
    // quote-only selections omit the quote marks; a task list still has its checkboxes to keep
    let quote_only = !content.is_empty()
        && content
            .iter()
            .all(|line| line.node.copy.prefix.contains("> "));
    if quote_only
        && !lines.iter().any(|line| {
            let item = &line.node.copy.item_prefix;
            item.contains("[x] ") || item.contains("[ ] ")
        })
    {
        return None;
    }
    if content.iter().all(|line| line.node.copy.code) {
        return None;
    }
    let unquote = |prefix: &str| {
        if quote_only {
            prefix.replace("> ", "")
        } else {
            prefix.to_owned()
        }
    };
    let mut out = String::new();
    let mut first = true;
    let mut indentation: Option<usize> = None;
    // the continuation of the node before, as it is written
    let mut before = String::new();
    for (at, line) in lines.iter().enumerate() {
        let copy = &line.node.copy;
        let more = at + 1 < lines.len();
        let continuation = unquote(&copy.continuation);
        let held = dedent(&continuation, indentation.unwrap_or(0));
        if !first {
            // a blank line keeps the quotes both sides are in, and no more
            let common: String = held
                .chars()
                .zip(before.chars())
                .take_while(|(left, right)| left == right)
                .map(|(ch, _)| ch)
                .collect();
            out.push_str(&separator(line.node.before, common.trim_end()));
        }
        before = held;
        let prefix = unquote(if indentation.is_none() && !line.empty() && more {
            &copy.item_prefix
        } else {
            &copy.prefix
        });
        if !line.empty() {
            let spaces: usize = prefix
                .split("> ")
                .map(|part| part.len() - part.trim_start_matches(' ').len())
                .sum();
            indentation = Some(indentation.map_or(spaces, |previous| previous.min(spaces)));
        }
        let prefix = dedent(&prefix, indentation.unwrap_or(0));
        let continuation = dedent(&continuation, indentation.unwrap_or(0));
        if line.empty() {
            if line.node.text.is_empty() {
                out.push_str(prefix.trim_end());
            }
            first = false;
            continue;
        }
        let text = line.node.text.as_str();
        if copy.code {
            let code = &text[line.bytes()];
            let fence = fence(code, 3);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            // a checkbox label comes before the fence on its own line
            if prefix.ends_with("[ ] ") || prefix.ends_with("[x] ") {
                out.push_str(prefix.trim_end());
                out.push('\n');
                out.push_str(&continuation);
            } else {
                out.push_str(&prefix);
            }
            out.push_str(&format!("{fence}\n"));
            for row in code.split_inclusive('\n') {
                out.push_str(&continuation);
                out.push_str(row);
            }
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&continuation);
            out.push_str(&fence);
        } else {
            if line.range.0 == 0 || first && more {
                out.push_str(&prefix);
            }
            out.push_str(&copy.render(text, line.bytes(), 0, &continuation));
        }
        first = false;
    }
    out.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
    Some(out)
}

/// What lies between two selected nodes, `blank` being what a blank line between them holds (the
/// `>` of a quote, so that it stays one).
fn separator(before: &str, blank: &str) -> String {
    if before == "\n\n" {
        format!("\n{blank}\n")
    } else {
        before.to_owned()
    }
}

/// Removes the padding of the list items that are not selected, without the quote marks.
fn dedent(prefix: &str, mut spaces: usize) -> String {
    prefix
        .split_inclusive("> ")
        .map(|part| {
            let remove = spaces.min(part.len() - part.trim_start_matches(' ').len());
            spaces -= remove;
            &part[remove..]
        })
        .collect()
}

/// The backticks that fence `text` (at least `minimum`, one more than its longest run).
fn fence(text: &str, minimum: usize) -> String {
    let longest = text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    std::iter::repeat_n('`', longest.saturating_add(1).max(minimum)).collect()
}

/// Entity decoding and omitted link wrappers can turn a delimiter's punctuation neighbour into a
/// word character: protect that boundary without changing the selected text or adding space.
fn append(out: &mut String, text: &str) {
    let word = |ch: char| !ch.is_whitespace() && !ch.is_ascii_punctuation();
    let left = text.starts_with('_')
        || text.starts_with(['*', '~'])
            && text
                .chars()
                .next()
                .and_then(|delimiter| text.trim_start_matches(delimiter).chars().next())
                .is_some_and(|ch| !ch.is_alphanumeric());
    if left && let Some(ch) = out.chars().last().filter(|ch| word(*ch)) {
        out.pop();
        out.push_str(&format!("&#{};", u32::from(ch)));
    }
    let right = out.ends_with('_')
        || out.ends_with(['*', '~'])
            && out
                .chars()
                .next_back()
                .and_then(|delimiter| out.trim_end_matches(delimiter).chars().next_back())
                .is_some_and(|ch| !ch.is_alphanumeric());
    if right && let Some(ch) = text.chars().next().filter(|ch| word(*ch)) {
        out.push_str(&format!("&#{};", u32::from(ch)));
        out.push_str(&text[ch.len_utf8()..]);
    } else {
        out.push_str(text);
    }
}

/// Plain words with the characters Markdown would read as markup escaped.
fn escape(text: &str) -> String {
    let mut out = String::new();
    let mut whitespace_prefix = true;
    let mut numeric_prefix = false;
    let mut number_has_trailing_space = false;
    for ch in text.chars() {
        let block_marker =
            "=-+".contains(ch) && whitespace_prefix || matches!(ch, '.' | ')') && numeric_prefix;
        if "\\`*_[]<>~#|&!".contains(ch) || block_marker {
            out.push('\\');
        }
        out.push(ch);
        if ch.is_whitespace() {
            number_has_trailing_space |= numeric_prefix;
        } else {
            numeric_prefix = ch.is_ascii_digit()
                && (whitespace_prefix || numeric_prefix && !number_has_trailing_space);
            whitespace_prefix = false;
        }
    }
    out
}

/// Whether `destination` is one the web serves (`http` or `https` with a host): the links whose
/// label is copied with its destination.
pub fn web(destination: &str) -> bool {
    destination
        .strip_prefix("https://")
        .or_else(|| destination.strip_prefix("http://"))
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .is_some_and(|host| !host.is_empty() && !host.chars().any(char::is_control))
}

/// Rectangular and single-cell table copy output: `(plain_override, markdown_selection)`.
struct TableCopy {
    plain: Option<String>,
    markdown: Option<String>,
}

/// Formats a selection that lies entirely inside one Markdown table (oracle `markdown_copy/table.rs`):
/// - a single cell keeps its plain text literal and offers inline Markdown when not a code span;
/// - a multi-cell mouse drag (`!keyboard`) formats the bounding rectangle of complete cells as a
///   GFM pipe table with escaped literal pipes (`\|` / `\\`) for both plain and Markdown flavours;
/// - a keyboard-adjusted multi-cell selection (`keyboard`) falls back to plain text.
fn table_copy(
    nodes: &[Node],
    found: &[(usize, Range<usize>)],
    keyboard: bool,
) -> Option<TableCopy> {
    let first_meta = nodes.get(found.first()?.0)?.copy.table_cell.as_ref()?;
    let last_meta = nodes.get(found.last()?.0)?.copy.table_cell.as_ref()?;
    if first_meta.table_id != last_meta.table_id {
        return None;
    }
    if !found.iter().all(|(idx, _)| {
        nodes
            .get(*idx)
            .and_then(|n| n.copy.table_cell.as_ref())
            .is_some_and(|cell| cell.table_id == first_meta.table_id)
    }) {
        return None;
    }
    // Single-cell selection: keep plain text unchanged, offer inline Markdown unless literal code.
    if let [(idx, range)] = found {
        let node = &nodes[*idx];
        if node.copy.is_literal(range) {
            return Some(TableCopy {
                plain: None,
                markdown: None,
            });
        }
        let mut md = node.copy.render_in(&node.text, range.clone(), 0, "", false);
        md.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
        let plain = &node.text[range.clone()];
        return Some(TableCopy {
            plain: None,
            markdown: (md != plain).then_some(md),
        });
    }
    // Keyboard-adjusted selection across table cells falls back to plain text.
    if keyboard {
        return Some(TableCopy {
            plain: None,
            markdown: None,
        });
    }
    // Rectangular table selection spanning the bounding box of the anchor and head cells.
    let table_id = first_meta.table_id;
    let alignments = &first_meta.alignments;
    let row_lo = first_meta.row.min(last_meta.row);
    let row_hi = first_meta.row.max(last_meta.row);
    let col_lo = first_meta.col.min(last_meta.col);
    let col_hi = first_meta.col.max(last_meta.col);

    let mut plain_cells: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut md_cells: BTreeMap<(usize, usize), String> = BTreeMap::new();
    for node in nodes {
        let Some(meta) = &node.copy.table_cell else {
            continue;
        };
        if meta.table_id != table_id {
            continue;
        }
        if (row_lo..=row_hi).contains(&meta.row) && (col_lo..=col_hi).contains(&meta.col) {
            let plain = node.text.replace('\\', "\\\\").replace('|', "\\|");
            let mut md = node
                .copy
                .render_in(&node.text, 0..node.text.len(), 0, "", true);
            md.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
            plain_cells.insert((meta.row, meta.col), plain);
            md_cells.insert((meta.row, meta.col), md);
        }
    }

    let plain = format_table_grid(&plain_cells, alignments, row_lo..=row_hi);
    let markdown = format_table_grid(&md_cells, alignments, row_lo..=row_hi);
    Some(TableCopy {
        plain: Some(plain),
        markdown: Some(markdown),
    })
}

fn format_table_grid(
    cells: &BTreeMap<(usize, usize), String>,
    alignments: &[&'static str],
    row_range: std::ops::RangeInclusive<usize>,
) -> String {
    let col_count = alignments.len();
    let mut rows: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    rows.insert(0, vec![""; col_count]);
    for row in row_range {
        rows.entry(row).or_insert_with(|| vec![""; col_count]);
    }
    for ((row, col), text) in cells {
        if *col < col_count {
            rows.entry(*row).or_insert_with(|| vec![""; col_count])[*col] = text.as_str();
        }
    }
    let mut out = String::new();
    for (row, values) in rows {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("| {} |", values.join(" | ")));
        if row == 0 {
            out.push_str("\n|");
            for alignment in alignments {
                out.push_str(alignment);
                out.push('|');
            }
        }
    }
    out
}

/// Formats a selection that spans prose and one or more multi-cell Markdown tables, rendering
/// each multi-cell table group as a GFM pipe table while keeping single-cell fragments plain.
fn mixed_table_copy(nodes: &[Node], found: &[(usize, Range<usize>)]) -> Option<TableCopy> {
    let has_table = found.iter().any(|(idx, _)| nodes[*idx].copy.table);
    if !has_table {
        return None;
    }
    let mut plain_out = String::new();
    let mut md_out = String::new();
    let mut changed = false;
    let mut i = 0;
    while i < found.len() {
        let (idx, ref range) = found[i];
        let node = &nodes[idx];
        if i > 0 {
            plain_out.push_str(node.before);
            md_out.push_str(node.before);
        }
        if let Some(meta) = &node.copy.table_cell {
            let table_id = meta.table_id;
            let mut end = i + 1;
            while end < found.len()
                && nodes[found[end].0]
                    .copy
                    .table_cell
                    .as_ref()
                    .is_some_and(|next| next.table_id == table_id)
            {
                end += 1;
            }
            if end - i > 1 {
                let mut row_lo = usize::MAX;
                let mut row_hi = 0usize;
                let mut plain_cells = BTreeMap::new();
                let mut md_cells = BTreeMap::new();
                for (g_idx, g_range) in &found[i..end] {
                    let g_node = &nodes[*g_idx];
                    let Some(cell) = &g_node.copy.table_cell else {
                        continue;
                    };
                    row_lo = row_lo.min(cell.row);
                    row_hi = row_hi.max(cell.row);
                    let plain = g_node.text[g_range.clone()]
                        .replace('\\', "\\\\")
                        .replace('|', "\\|");
                    let mut md =
                        g_node
                            .copy
                            .render_in(&g_node.text, g_range.clone(), 0, "", true);
                    md.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
                    plain_cells.insert((cell.row, cell.col), plain);
                    md_cells.insert((cell.row, cell.col), md);
                }
                plain_out.push_str(&format_table_grid(
                    &plain_cells,
                    &meta.alignments,
                    row_lo..=row_hi,
                ));
                md_out.push_str(&format_table_grid(
                    &md_cells,
                    &meta.alignments,
                    row_lo..=row_hi,
                ));
                changed = true;
                i = end;
                continue;
            }
        }
        plain_out.push_str(&node.text[range.clone()]);
        let piece = Selected {
            node,
            range: (range.start, range.end),
        };
        if let Some(rendered) = selection(&[piece]) {
            md_out.push_str(&rendered);
        } else {
            md_out.push_str(&node.text[range.clone()]);
        }
        i += 1;
    }
    changed.then_some(TableCopy {
        plain: Some(plain_out),
        markdown: Some(md_out),
    })
}

/// Normalizes a `SelectionArea` copy taken from a revealed `PlanUpdateCell`, removing the
/// wrapping branch gutter (`  └`) and joining step checkboxes (`✔`, `□`) onto their step text.
/// Follow-up (out-of-area `cells/plan_update.rs`): wrap the gutter in `ExcludeSelection` and
/// render steps with `Text::rich(..).continuation_indent(2)` in `PlanUpdateCell`, then drop this.
fn normalize_plan_update(
    update: &codex_tui_core::threads::PlanUpdate,
    cells: &crate::pages::session::cells::strings::Strings,
    text: &str,
) -> Option<String> {
    use codex_tui_core::threads::StepStatus;

    let mut raw = String::new();
    let mut clean = String::new();
    let mut spans: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let push_mapped =
        |raw: &mut String, clean: &mut String, spans: &mut Vec<(Range<usize>, Range<usize>)>, r: &str, c: &str| {
            let rs = raw.len();
            let cs = clean.len();
            raw.push_str(r);
            clean.push_str(c);
            spans.push((rs..raw.len(), cs..clean.len()));
        };
    let header = format!("{}{}", cells.bullet, cells.updated_plan);
    push_mapped(&mut raw, &mut clean, &mut spans, &header, &header);
    let branch = cells.plan_branch.trim_end();
    push_mapped(&mut raw, &mut clean, &mut spans, &format!("\n{branch}"), "");
    if let Some(note) = update.note() {
        let part = format!("\n{note}");
        push_mapped(&mut raw, &mut clean, &mut spans, &part, &part);
    }
    if update.steps.is_empty() {
        let part = format!("\n{}", cells.no_steps);
        push_mapped(&mut raw, &mut clean, &mut spans, &part, &part);
    }
    for step in &update.steps {
        let mark = match step.status {
            StepStatus::Completed => "✔",
            StepStatus::InProgress | StepStatus::Pending => "□",
        };
        push_mapped(
            &mut raw,
            &mut clean,
            &mut spans,
            &format!("\n{mark}\n"),
            &format!("\n{mark} "),
        );
        push_mapped(&mut raw, &mut clean, &mut spans, &step.text, &step.text);
    }
    let at = raw.find(text)?;
    let end = at + text.len();
    let mut out = String::new();
    for (r_span, c_span) in spans {
        let s = r_span.start.max(at);
        let e = r_span.end.min(end);
        if s >= e {
            continue;
        }
        if r_span.len() == c_span.len() {
            let rel_s = s - r_span.start;
            let rel_e = e - r_span.start;
            out.push_str(&clean[c_span.start + rel_s..c_span.start + rel_e]);
        } else if s == r_span.start && e == r_span.end {
            out.push_str(&clean[c_span]);
        } else {
            out.push_str(&raw[s..e]);
        }
    }
    (out != text).then_some(out)
}

/// `job` with the Markdown of what `area` selects, when that is a rich selection inside one message
/// of the thread (an assistant answer or a plan): the oracle also offers words with no formatting as
/// Markdown (an HTML paragraph of them); here they stay plain text, which pastes the same. The
/// messages are read from the thread as it is now, as the cells draw them (`cells::citation`).
pub fn marked<S: 'static>(
    cx: &mut rtwk::Cx<'_, S>,
    area: &rtwk::gestures::SelectionAreaController,
    mut job: crate::app::copy::CopyJob,
) -> crate::app::copy::CopyJob {
    use codex_tui_core::app::effects::CopyFormat;
    use codex_tui_core::app::facts::TuiSettings;
    use codex_tui_core::threads::{Item, ThreadModel};
    use rtwk::provider::read;

    if job.format != CopyFormat::PlainText || area.text() != job.text {
        return job;
    }
    let thread = read::<ThreadModel, _>(cx);
    let cells = crate::pages::session::cells::strings::of(cx);
    let rendering = read::<TuiSettings, _>(cx).rendering;
    let cwd = thread.screen_slots().chat.cwd.clone();
    let (from, to) = (area.start().map(|p| p.offset), area.end().map(|p| p.offset));
    let keyboard = area.caret().is_some();
    for (_, item) in thread.transcript().iter() {
        if let Item::PlanUpdate(update) = item
            && let Some(clean) = normalize_plan_update(update, cells, &job.text)
        {
            job.text = clean;
            return job;
        }
        let (Item::Agent { text, .. } | Item::Plan { text }) = item else {
            continue;
        };
        let blocks = crate::pages::session::cells::citation::blocks_of(
            text,
            false,
            cwd.as_deref(),
            cells,
            rendering,
        );
        let Some(nodes) = super::markdown_text::nodes(&blocks) else {
            continue;
        };
        let Some(found) = locate(&nodes, &job.text, from, to) else {
            continue;
        };
        if let Some(table) = table_copy(&nodes, &found, keyboard) {
            if let Some(plain) = table.plain {
                job.text = plain;
            }
            if let Some(markdown) = table.markdown {
                job = job.markdown(markdown);
            }
            return job;
        }
        if let Some(mixed) = mixed_table_copy(&nodes, &found) {
            if let Some(plain) = mixed.plain {
                job.text = plain;
            }
            if let Some(markdown) = mixed.markdown {
                job = job.markdown(markdown);
            }
            return job;
        }
        let lines: Vec<Selected<'_>> = found
            .iter()
            .map(|(at, range)| Selected {
                node: &nodes[*at],
                range: (range.start, range.end),
            })
            .collect();
        if let Some(source) = selection(&lines).filter(|source| *source != job.text) {
            job = job.markdown(source);
        }
        return job;
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn escape_protects_markup_and_block_markers() {
        assert_eq!(escape("a_b *c* [d]"), "a\\_b \\*c\\* \\[d\\]");
        assert_eq!(escape("1. x"), "1\\. x");
        assert_eq!(escape("- x"), "\\- x");
    }

    #[test]
    fn a_fence_is_longer_than_the_backticks_inside() {
        assert_eq!(fence("a", 3), "```");
        assert_eq!(fence("a ``` b", 3), "````");
        assert_eq!(fence("a ` b", 1), "``");
    }

    #[test]
    fn the_web_serves_http_with_a_host() {
        assert!(web("https://example.com/a"));
        assert!(web("http://example.com"));
        assert!(!web("file:///tmp/a"));
        assert!(!web("https:///a"));
        assert!(!web("mailto:a@b.c"));
    }

    #[test]
    fn a_prefix_loses_the_padding_of_the_unselected_items_not_the_quote() {
        assert_eq!(dedent("  > - ", 2), "> - ");
        assert_eq!(dedent(">   ", 2), "> ");
        assert_eq!(dedent("> ", 2), "> ");
    }
}
