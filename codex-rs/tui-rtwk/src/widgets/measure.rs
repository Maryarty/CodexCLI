//! The rows a text takes when `Text` wraps it by word (G38: not a gap, this
//! is Flutter's `TextPainter.layout().computeLineMetrics()`). The details pane puts an elision on its last visible
//! row and keeps two rows of a prompt, so the view must know how many rows
//! a text takes; no widget tells it. The breaking is rtwk-render's own
//! `break_lines` (the engine `Text` uses).

use rtwk::render::{TextSegmenter, break_lines};
use rtwk::text::{LineBreaks, TextWrap};
use rtwk_core::style::PenId;
use rtwk_render::objects::text::{TextPainter, break_lines_by};

/// The segmenter the tree lays text out with (`segmenter_of`), carried to the
/// measuring helpers of this directory (the gap files); the views name only
/// this alias.
pub type Measure = TextSegmenter;

/// The rows of `text` at `width` cells, an empty line for a blank one.
pub fn rows(seg: TextSegmenter, text: &str, width: usize) -> Vec<String> {
    let width = i32::try_from(width).unwrap_or(i32::MAX);
    text.split('\n')
        .flat_map(|part| {
            if part.trim().is_empty() {
                return vec![String::new()];
            }
            let breaks = break_lines(&seg, part, width, TextWrap::Word);
            breaks
                .into_iter()
                .map(|(a, b)| part[a..b].to_owned())
                .collect()
        })
        .collect()
}

/// How many rows `text` takes at `width` cells when `Text` wraps it by word (`TextWrap::Word`),
/// without allocating the broken lines.
pub fn line_count(seg: TextSegmenter, text: &str, width: usize) -> usize {
    let width = width.max(1);
    text.split('\n')
        .map(|part| {
            if part.trim().is_empty() {
                1
            } else {
                wrapped_lines(seg, part, width, LineBreaks::TWK, 0)
            }
        })
        .sum::<usize>()
        .max(1)
}

/// How many rows `text` takes at `width` cells when `Text` breaks it
/// between any two graphemes (`TextWrap::Grapheme`: a path).
pub fn grapheme_rows(seg: TextSegmenter, text: &str, width: usize) -> usize {
    let width = i32::try_from(width).unwrap_or(i32::MAX);
    text.split('\n')
        .map(|part| {
            break_lines(&seg, part, width, TextWrap::Grapheme)
                .len()
                .max(1)
        })
        .sum()
}

/// How many rows `text` takes at `width` cells when `Text` wraps it by word with `breaks` and
/// optional `continuation_indent`.
pub fn wrapped_lines(
    seg: TextSegmenter,
    text: &str,
    width: usize,
    breaks: LineBreaks,
    continuation_indent: usize,
) -> usize {
    let width = i32::try_from(width.max(1)).unwrap_or(i32::MAX);
    if continuation_indent == 0 {
        return break_lines_by(&seg, text, width, TextWrap::Word, breaks)
            .len()
            .max(1);
    }
    let indent = u16::try_from(continuation_indent).unwrap_or(u16::MAX);
    let mut painter = TextPainter::new([(text, PenId(0))])
        .with_wrap(TextWrap::Word)
        .with_line_breaks(breaks)
        .with_continuation_indent(indent);
    usize::try_from(painter.intrinsic_height(width, &seg))
        .unwrap_or(1)
        .max(1)
}
