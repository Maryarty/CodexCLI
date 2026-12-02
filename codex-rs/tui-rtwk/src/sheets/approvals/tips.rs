//! The tips under a request form (`key label`, dim, apart by ` | `): the oracle packs whole tips
//! into rows (`footer_hint::wrap_hint_rows`), so a row never ends in a separator. Flutter writes
//! it as a `Wrap` of the tips; `Wrap` has no separator that drops at the end of a run, so the
//! app only picks WHICH tips stand in which row from the measured width (`LayoutBuilder` +
//! `segmenter_of(cx)`, as `widgets/dots.rs` picks a spelling) and a `Column` of `Text` rows
//! lays them out and paints them.

use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize};
use rtwk::style::{Span, Style};
use rtwk::text::{Text, TextWrap, segmenter_of};
use rtwk::{AnyWidget, LayoutBuilder};

use crate::widgets::measure::Measure;

/// `tips` (each its spans) packed into rows at most `room` cells wide, `separator` (in
/// `separator_style`) between the tips of a row.
pub fn pack(
    seg: Measure,
    tips: Vec<Vec<Span>>,
    separator: &'static str,
    separator_style: Style,
    room: usize,
) -> Vec<Vec<Span>> {
    let cells = |spans: &[Span]| -> usize {
        spans.iter().map(|span| seg.width(&span.text)).sum()
    };
    let gap = seg.width(separator);
    let mut packed: Vec<Vec<Span>> = Vec::new();
    let mut used: usize = 0;
    for tip in tips {
        let width = cells(&tip);
        match packed.last_mut() {
            Some(row) if used.saturating_add(gap).saturating_add(width) <= room => {
                row.push(Span::styled(separator, separator_style.clone()));
                row.extend(tip);
                used = used.saturating_add(gap).saturating_add(width);
            }
            _ => {
                packed.push(tip);
                used = width;
            }
        }
    }
    packed
}

/// `tips` (each its spans) in rows as wide as the room, `separator` between the tips of a row.
pub fn rows(tips: Vec<Vec<Span>>, separator: &'static str, separator_style: Style) -> AnyWidget {
    LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let room = usize::try_from(constraints.max_width.max(0)).unwrap_or(0);
        let packed = pack(seg, tips.clone(), separator, separator_style.clone(), room);
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        for row in packed {
            column = column.child(Text::rich(row).wrap(TextWrap::Word));
        }
        column.into()
    })
    .into()
}
