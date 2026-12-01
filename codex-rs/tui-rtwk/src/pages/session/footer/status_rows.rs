//! The status and hint rows share the space below the draft (oracle
//! `chat_composer/composer_layout.rs` `FooterLayout`).
//!
//! Flutter writes it as a `Column` of the footer and a `Flexible` line that gets what is left:
//! the composer comes first (the draft keeps its rows), the hints keep theirs, the line takes
//! what a quarter of the pane allows (two to four rows) less those. The draft's rows are read
//! from its `TextEditingController` (`ListenableBuilder`, so a growing draft takes rows from
//! the line while it is typed). The footer is told only the most it may take ([`FooterRows`]),
//! it asks for one row or two within that and the `Column` gives the line the rest: the line's
//! `LayoutBuilder` reads what the footer took from what the `Column` has left. This widget
//! cuts nothing, `Text` wraps and puts the ellipsis on the last row.

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::editing::{TextEditingController, TextRows};
use rtwk::foundation::ListenableBuilder;
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, Flexible, MainAxisSize, Row, SizedBox};
use rtwk::provider::Provider;
use rtwk::style::Span;
use rtwk::text::segmenter_of;
use rtwk::{AnyWidget, Cx, LayoutBuilder, StatelessWidget, impl_widget};

use super::effort::{self, StatusLine};

/// Cells the line starts in (`inset_footer_hint_area`).
const INDENT: i32 = 2;
/// Cells before the draft's text (`LIVE_PREFIX_COLS` and the margin).
const DRAFT_COLS: i32 = 3;
/// The rows the composer's surface takes besides the draft's own (`input_height`).
const SURFACE_ROWS: i32 = 2;

/// The status line `spans`, under a composer holding `composer`'s draft, over the footer.
#[derive(Clone, PartialEq)]
pub struct StatusRows {
    pub spans: Vec<Span>,
    pub composer: TextEditingController,
    /// The footer under the line: it asks for its rows (one, or two) in the room that is
    /// kept for it. None: the caller puts a one-row footer below the line.
    pub footer: Option<AnyWidget>,
}

impl_widget!(stateless eq StatusRows);

/// The rows the host leaves the footer: `max` is one while the pane is short, or the line would
/// have none; `min` is one when the status line fits below the cap so typing does not shift the
/// composer caret vertically (`composer_layout.rs`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FooterRows {
    pub min: i32,
    pub max: i32,
}

/// How many rows the line and the hints share (`FooterLayout::new`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Budget {
    /// A quarter of the room: the line and the hints together, unless two hint rows are
    /// wanted, which keep one row for the line.
    quarter: i32,
    /// The most the two take: with two hint rows, within what the draft leaves.
    whole: i32,
    /// The most the footer may take: the line keeps a row while there is a second.
    footer: i32,
}

fn budget(frame: i32, input: i32, has_status: bool, inline: bool) -> Budget {
    let room = (frame.saturating_mul(2) / 3).max(8).min(frame);
    let quarter = if inline { 2 } else { ((room + 2) / 4).min(4) };
    let two_rows = if inline { 2 } else { quarter.max(3) };
    let available = (room - input - SURFACE_ROWS).max(0);
    let whole = two_rows.min(available);
    let reserve = i32::from(has_status && whole > 1);
    // the footer is drawn, in one row, whatever the draft leaves
    Budget {
        quarter,
        whole: whole.max(1),
        footer: (whole - reserve).max(1),
    }
}

impl Budget {
    /// The rows of the line when the footer took `taken` of them.
    fn line(&self, taken: i32) -> i32 {
        (self.whole - taken)
            .min((self.quarter - taken).max(1))
            .max(0)
    }
}

impl StatelessWidget for StatusRows {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let play = effort::play_of(cx);
        let inline =
            AppBinding::maybe_of(cx).is_some_and(|binding| binding.mode() == ScreenMode::Inline);
        let footer = self.footer.clone();
        let spans = self.spans.clone();
        let composer = self.composer.clone();
        let draft = composer.clone();
        ListenableBuilder::new(draft.listenable(), move |_, _| {
            let play = play.clone();
            let footer = footer.clone();
            let spans = spans.clone();
            let composer = composer.clone();
            LayoutBuilder::new(move |cx, constraints| {
                let seg = segmenter_of(cx);
                let frame = constraints.max_height;
                let width = constraints.max_width.saturating_sub(DRAFT_COLS).max(1);
                let room = (frame.saturating_mul(2) / 3).max(8).min(frame);
                let most = usize::try_from(room.max(1)).unwrap_or(1);
                let mut text_rows = TextRows::new();
                text_rows.update(&composer.buffer(), width, seg, false);
                let input = i32::try_from(text_rows.count(most).max(1)).unwrap_or(1);
                let rows = budget(frame, input, !spans.is_empty(), inline);
                let mut layout = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Start);
                if !spans.is_empty() {
                    let (spans, play) = (spans.clone(), play.clone());
                    // no footer here: the caller's takes the one row the line leaves it
                    let other = i32::from(footer.is_none());
                    layout = layout.child(Flexible::new(
                        1,
                        Row::new()
                            .child(SizedBox::new(Some(INDENT), None, None))
                            .child(Expanded::new(
                                1,
                                LayoutBuilder::new(move |_, left| {
                                    let taken = frame - left.max_height + other;
                                    match usize::try_from(rows.line(taken)) {
                                        Ok(rows) if rows > 0 => StatusLine {
                                            spans: spans.clone(),
                                            rows,
                                            play: play.clone(),
                                        }
                                        .into(),
                                        _ => SizedBox::shrink().into(),
                                    }
                                }),
                            )),
                    ));
                }
                if let Some(footer) = &footer {
                    let status_width =
                        usize::try_from(constraints.max_width.saturating_sub(INDENT).max(1))
                            .unwrap_or(1);
                    let wanted_status = if spans.is_empty() {
                        0
                    } else {
                        let text: String = spans.iter().map(|span| span.text.as_str()).collect();
                        i32::try_from(crate::widgets::measure::rows(seg, &text, status_width).len())
                            .unwrap_or(i32::MAX)
                    };
                    let min = i32::from(
                        !spans.is_empty()
                            && wanted_status > 0
                            && wanted_status < rows.quarter.max(2).min(rows.whole),
                    );
                    layout = layout.child(
                        Provider::value(FooterRows {
                            min,
                            max: rows.footer,
                        })
                        .update_should_notify(|old, new| old != new)
                        .child(footer.clone()),
                    );
                }
                layout.into()
            })
            .into()
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::budget;

    /// The rows of the line when the footer takes `hints` of them.
    fn rows_for(frame: i32, input: i32, hints: i32) -> i32 {
        let rows = budget(frame, input, true, false);
        rows.line(hints.min(rows.footer))
    }

    fn split(frame: i32, input: i32, hints: i32, inline: bool) -> (i32, i32) {
        let rows = budget(frame, input, true, inline);
        let hints = hints.min(rows.footer);
        (rows.line(hints), hints)
    }

    #[test]
    fn a_running_draft_keeps_queue_hints_when_the_viewport_shrinks() {
        assert_eq!(split(6, 1, 2, false), (1, 2));
        assert_eq!(split(5, 1, 2, false), (1, 1));
        assert_eq!(split(7, 1, 2, true), (1, 1));
        assert_eq!(split(4, 1, 2, true), (0, 1));
    }

    #[test]
    fn extra_fullscreen_height_never_reduces_the_footer_budget() {
        let mut previous = split(4, 1, 2, false);
        for height in 5..=24 {
            let next = split(height, 1, 2, false);
            assert!(next.0 >= previous.0 && next.1 >= previous.1);
            previous = next;
        }
    }

    // oracle status_surface_tests.rs `status_rows_respect_host_budget_and_yield_to_the_draft`:
    // the host's rows go to the draft first (3 rows of draft, a hint row left)
    #[test]
    fn the_draft_keeps_its_rows_before_the_line_takes_any() {
        assert_eq!(rows_for(7, 3, 1), 1);
        assert_eq!(rows_for(7, 5, 1), 0);
    }

    // `FooterLayout::new`: the cap is a quarter of the composer's room
    #[test]
    fn the_cap_follows_the_frame() {
        // idle composer (1 row of draft) and one hint row
        assert_eq!(rows_for(12, 1, 1), 1);
        assert_eq!(rows_for(15, 1, 1), 2);
        assert_eq!(rows_for(24, 1, 1), 3);
        assert_eq!(rows_for(40, 1, 1), 3);
    }

    // two hint rows leave the line one
    #[test]
    fn two_hint_rows_leave_the_line_one() {
        assert_eq!(rows_for(40, 1, 2), 2);
    }
}
