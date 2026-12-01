//! Visual-line scrolling and visibility tracking for async-question choices (oracle
//! `bottom_pane/async_questions/options.rs`). Only choices whose lines have been painted without
//! horizontal clipping may be submitted.

use std::ops::Range;

/// What the options viewport last painted: its dimensions, visual-line offset, which choices were
/// completely visible vertically, which were clipped horizontally, and how many consecutive lines
/// of the selected choice have been shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionViewport {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) offset: usize,
    pub(super) total: usize,
    pub(super) visible: Range<usize>,
    pub(super) selected: Option<usize>,
    pub(super) selected_start: usize,
    pub(super) seen_end: usize,
    pub(super) selected_height: usize,
    pub(super) horizontally_clipped: Vec<usize>,
}

impl OptionViewport {
    /// Visual-line delta to page within an oversized selected choice, or `None` when the key
    /// should fall through to list paging.
    pub(super) fn selected_page(&self, down: bool) -> Option<isize> {
        let step = self.height;
        if self.selected_height <= step || step == 0 {
            return None;
        }
        let step_signed = isize::try_from(step).unwrap_or(isize::MAX);
        if down && self.offset + step < self.selected_start + self.selected_height {
            Some(step_signed)
        } else if !down && self.offset > self.selected_start {
            let back = step.min(self.offset - self.selected_start);
            Some(-isize::try_from(back).unwrap_or(isize::MAX))
        } else {
            None
        }
    }

    /// Moves the visual-line offset by `delta`, clamped to a single page and the content bounds.
    pub(super) fn scroll(&mut self, delta: isize) {
        let page = isize::try_from(self.height).unwrap_or(isize::MAX);
        let max = self.total.saturating_sub(self.height);
        self.offset = self
            .offset
            .saturating_add_signed(delta.clamp(-page, page))
            .min(max);
    }

    /// Whether choice `index` has been painted whole without horizontal clipping (either all at
    /// once in the viewport, or every consecutive line of an oversized selected choice).
    pub(super) fn option_fully_seen(&self, index: usize) -> bool {
        (self.visible.contains(&index) && !self.horizontally_clipped.contains(&index))
            || (self.selected == Some(index)
                && (self.selected_start..self.selected_start + self.selected_height)
                    .contains(&self.offset)
                && self.selected_height > self.height
                && self.seen_end == self.selected_height)
    }

    /// Updates viewport metrics for a layout pass of `width` x `available` rows with `selected`
    /// active and each option's visual-line display widths in `line_widths`.
    /// Returns `(offset, bottom_padding)` in rows.
    pub(super) fn update(
        &mut self,
        width: usize,
        available: usize,
        selected: usize,
        line_widths: &[Vec<usize>],
    ) -> (usize, usize) {
        if width == 0 || available == 0 {
            *self = OptionViewport::default();
            return (0, 0);
        }
        let total: usize = line_widths.iter().map(Vec::len).sum();
        let start: usize = line_widths.iter().take(selected).map(Vec::len).sum();
        let height = line_widths.get(selected).map_or(0, Vec::len);
        if self.selected != Some(selected) || self.width != width {
            self.selected = Some(selected);
            self.seen_end = 0;
            let offset = self.offset;
            if start < offset || height > available {
                self.offset = start;
            } else if start + height > offset + available {
                self.offset = (start + height).saturating_sub(available);
            }
        } else if self.height != available && height <= available {
            self.offset = self
                .offset
                .clamp((start + height).saturating_sub(available), start);
        }
        self.width = width;
        self.height = available;
        self.total = total;
        self.selected_height = height;
        self.selected_start = start;
        let offset = self.offset.min(total.saturating_sub(available));
        self.offset = offset;
        let bottom_padding = available.saturating_sub(total);
        let mut line_start = 0;
        let mut first_full = None;
        let mut full_count = 0;
        self.horizontally_clipped.clear();
        let fits = |w: &usize| *w <= width;
        for (index, widths) in line_widths.iter().enumerate() {
            let end = line_start + widths.len();
            let visible_start = line_start.max(offset);
            let visible_end = end.min(offset + available);
            if visible_start < visible_end {
                if line_start >= offset && end <= offset + available {
                    first_full.get_or_insert(index);
                    full_count += 1;
                    if !widths.iter().all(fits) {
                        self.horizontally_clipped.push(index);
                    }
                }
                if index == selected {
                    for line in visible_start..visible_end {
                        let relative = line - line_start;
                        if relative == self.seen_end && fits(&widths[relative]) {
                            self.seen_end += 1;
                        }
                    }
                }
            }
            line_start = end;
        }
        let first = first_full.unwrap_or(0);
        self.visible = first..first + full_count;
        (offset, bottom_padding)
    }
}
