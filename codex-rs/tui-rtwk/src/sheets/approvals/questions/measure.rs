//! What the editor of the async questions measures before it lays out: the rows the wrapped
//! question, a choice, the draft and the footer take at a width (G38: `TextPainter`, the engine
//! `Text` wraps with), and the footer's tips packed into rows and cut with an ellipsis as the
//! oracle cuts them (`truncate_line_word_boundary_with_ellipsis`).

use rtwk::style::Span;
use rtwk::text::LineBreaks;
use rtwk_core::unicode::{TextSegmenter, grapheme_boundaries};

use crate::pages::session::transcript::markdown_text;
use crate::widgets::{markdown, measure as text_measure};

/// The rows `text` takes at `width` cells, one at least.
pub fn rows(seg: TextSegmenter, text: &str, width: usize) -> usize {
    let width = width.max(1);
    text.split('\n')
        .map(|part| {
            if part.trim().is_empty() {
                1
            } else {
                text_measure::wrapped_lines(seg, part, width, LineBreaks::TWK, 0)
            }
        })
        .sum::<usize>()
        .max(1)
}

/// The display width of each visual row `text` takes at `width` cells, one row at least.
pub fn line_widths(seg: TextSegmenter, text: &str, width: usize) -> Vec<usize> {
    let lines = text_measure::rows(seg, text, width.max(1));
    if lines.is_empty() {
        return vec![0];
    }
    lines.iter().map(|line| seg.width(line)).collect()
}

/// The rows of the Markdown `source` at `width` cells, as the view draws it: each block's text,
/// and the blank row between two blocks. `math` is the `tui.rendering.math` preference the view
/// draws under (`widgets::markdown::source`): the formula is measured as the text it is drawn as.
pub fn markdown_rows(seg: TextSegmenter, source: &str, width: usize, math: bool) -> usize {
    nodes_of(source, math, width)
        .into_iter()
        .map(|node| usize::from(node.before == "\n\n") + rows(seg, &node.text, width))
        .sum()
}

/// The display width of each visual row of the Markdown `source` at `width` cells.
pub fn markdown_line_widths(
    seg: TextSegmenter,
    source: &str,
    width: usize,
    math: bool,
) -> Vec<usize> {
    let nodes = nodes_of(source, math, width);
    if nodes.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for node in nodes {
        if node.before == "\n\n" {
            out.push(0);
        }
        out.extend(line_widths(seg, &node.text, width));
    }
    out
}

fn nodes_of(source: &str, math: bool, width: usize) -> Vec<markdown_text::Node> {
    let mut stream = markdown::stream(source, math);
    let blocks = stream.blocks().to_vec();
    let definitions = stream.definitions().clone();
    let blocks = markdown::prepared(&blocks, &definitions, None);
    markdown_text::nodes_in(&blocks, width).unwrap_or_default()
}

/// The width of `spans` in cells.
pub fn width_of(seg: TextSegmenter, spans: &[Span]) -> usize {
    spans.iter().map(|span| seg.width(&span.text)).sum()
}

/// `tips` (each its spans) packed into rows as wide as `width`, `gap` between the tips of a row.
pub fn pack(
    seg: TextSegmenter,
    tips: Vec<Vec<Span>>,
    gap: &'static str,
    width: usize,
) -> Vec<Vec<Span>> {
    let mut lines: Vec<Vec<Span>> = Vec::new();
    let mut line: Vec<Span> = Vec::new();
    for tip in tips {
        if !line.is_empty() {
            if width_of(seg, &line) + seg.width(gap) + width_of(seg, &tip) > width {
                lines.push(std::mem::take(&mut line));
            } else {
                line.push(Span::new(gap));
            }
        }
        line.extend(tip);
    }
    lines.push(line);
    lines
}

/// `spans` cut to `max` cells at a word boundary when there is one, with an ellipsis. The cut
/// falls between grapheme clusters, never inside one (`ｶﾞ` stays whole or goes whole).
pub fn truncate(seg: TextSegmenter, spans: Vec<Span>, max: usize) -> Vec<Span> {
    if max == 0 {
        return Vec::new();
    }
    if width_of(seg, &spans) <= max {
        return spans;
    }
    let ellipsis = "…";
    if seg.width(ellipsis) >= max {
        return vec![Span::new(ellipsis)];
    }
    let limit = max - seg.width(ellipsis);
    // The grapheme clusters in order with the span each belongs to.
    let clusters: Vec<(usize, &str)> = spans
        .iter()
        .enumerate()
        .flat_map(|(at, span)| {
            grapheme_boundaries(&span.text).map(move |(start, end)| (at, &span.text[start..end]))
        })
        .collect();
    let mut used = 0;
    let mut fit = 0;
    let mut word = None;
    for (at, (_, cluster)) in clusters.iter().enumerate() {
        let w = seg.width(cluster);
        if used + w > limit {
            break;
        }
        if cluster.chars().all(char::is_whitespace) && at > 0 {
            word = Some(at);
        }
        used += w;
        fit = at + 1;
    }
    // A cut at a word boundary only when the text really goes on past it.
    let cut = word.unwrap_or(fit);
    let mut kept = clusters[..cut].to_vec();
    while kept
        .last()
        .is_some_and(|(_, cluster)| cluster.chars().all(char::is_whitespace))
    {
        kept.pop();
    }
    let mut groups: Vec<(usize, String)> = Vec::new();
    for (at, cluster) in &kept {
        match groups.last_mut() {
            Some((last, text)) if last == at => text.push_str(cluster),
            _ => groups.push((*at, (*cluster).to_owned())),
        }
    }
    let mark_style = groups
        .last()
        .map_or_else(Default::default, |(at, _)| spans[*at].style.clone());
    let mut out: Vec<Span> = groups
        .into_iter()
        .map(|(at, text)| Span::styled(text, spans[at].style.clone()))
        .collect();
    out.push(Span::styled(ellipsis, mark_style));
    out
}

#[cfg(test)]
mod tests {
    use super::markdown_rows;
    use crate::widgets::measure::Measure;

    /// A question or a choice with a formula is measured as the text the view draws for it:
    /// Unicode with the preference on, the source with it off; a display formula is its rows.
    #[test]
    fn a_formula_is_measured_as_the_text_the_view_draws() {
        let seg = Measure::default();
        let source = "x $\\alpha$ and $\\beta$";
        assert_eq!(markdown_rows(seg, source, 12, true), 1);
        assert_eq!(markdown_rows(seg, source, 12, false), 2);
        assert_eq!(markdown_rows(seg, "$$\\frac{a}{b}$$", 20, true), 3);
    }
}
