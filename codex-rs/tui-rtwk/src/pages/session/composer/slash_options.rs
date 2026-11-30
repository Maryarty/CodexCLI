//! The slash command popup's in-layout options view above the composer (`RawAutocomplete`
//! `optionsViewBuilder` shape, tree §1b & §6 — closes G68).
//!
//! Oracle: `bottom_pane/command_popup.rs` + `bottom_pane/selection_popup_common.rs`:
//! aligned two-column rows (`› ` selected marker with full-width reversed highlight, bold fuzzy
//! match marks on unselected rows, wrapped dim descriptions starting at `desc_col`, dim disabled
//! rows with no `› ` marker), up to `MAX_POPUP_ROWS` (8) items in a scrolling window, placed in
//! layout directly above the composer's prompt box (not a floating `Popover`/`OptionList` with a
//! `▎` bar and shadow).

use std::rc::Rc;

use rtwk::binding::InputListener;
use rtwk::editing::Suggestion;
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::{GestureDetector, Listener, MouseTracker, PointerEvent};
use rtwk::layout::{
    BoxConstraints, Column, ConstrainedBox, CrossAxisAlignment, FlexFit, Flexible, MainAxisSize,
    SizedBox, UNBOUNDED,
};
use rtwk::overlay::fuzzy_match;
use rtwk::prelude::HitTestBehavior;
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, Key, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_core::input::{InputEvent, MouseKind};
use rtwk_render::objects::flex::Axis;

use crate::pages::session::popup;
use crate::widgets::composer_draft::SlashShown;
use crate::widgets::thread_ui::ThreadUi;

/// Flex factor when open in a column alongside `upper` (matches `popovers::mention::OPEN_FLEX`).
const OPEN_FLEX: i32 = 1000;

/// The slash popup slot in a column (`ComposerBox`): zero height while closed or while Find owns
/// the footer, flexible up to its own height when open so it takes rows above the draft without
/// pushing the composer or footer off screen.
pub fn slot(ui: Rc<ThreadUi>, passive: bool) -> AnyWidget {
    if passive {
        return SizedBox::shrink().into();
    }
    let slash = ui.draft.slash();
    let listenable = <dyn Listenable>::merge([
        Some(slash.listenable() as Rc<dyn Listenable>),
        Some(ui.find.listenable() as Rc<dyn Listenable>),
    ]);
    AnyWidget::from(ListenableBuilder::new(Rc::new(listenable), move |_, _| {
        if !ui.draft.slash().is_open() || ui.find.active() {
            return SizedBox::shrink().into();
        }
        Flexible {
            flex: OPEN_FLEX,
            fit: FlexFit::Loose,
            child: SlashOptions {
                ui: ui.clone(),
                max_rows: None,
            }
            .into(),
        }
        .into()
    }))
    .with_key(Key::value("slash-popup"))
}

/// The slash popup capped to at most `room` rows as an inflexible child (for `composer/alone.rs`).
pub fn capped(ui: Rc<ThreadUi>, room: i32) -> AnyWidget {
    let slash = ui.draft.slash();
    let listenable = <dyn Listenable>::merge([
        Some(slash.listenable() as Rc<dyn Listenable>),
        Some(ui.find.listenable() as Rc<dyn Listenable>),
    ]);
    AnyWidget::from(ListenableBuilder::new(Rc::new(listenable), move |_, _| {
        if !ui.draft.slash().is_open() || ui.find.active() || room <= 0 {
            return SizedBox::shrink().into();
        }
        ConstrainedBox::new(
            BoxConstraints::new(0, UNBOUNDED, 0, room),
            SlashOptions {
                ui: ui.clone(),
                max_rows: Some(room),
            },
        )
        .into()
    }))
    .with_key(Key::value("slash-popup"))
}

#[derive(Clone)]
struct SlashOptions {
    ui: Rc<ThreadUi>,
    max_rows: Option<i32>,
}

impl PartialEq for SlashOptions {
    fn eq(&self, other: &SlashOptions) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.max_rows == other.max_rows
    }
}

impl_widget!(stateful eq SlashOptions);

#[derive(Clone, Copy, Debug)]
enum Msg {
    Pick(usize),
    Scroll(i32),
    InsidePress(u64),
    PointerUp(u64),
}

#[derive(Default)]
struct SlashOptionsState {
    /// The `MouseTracker::presses()` sequence of the last pointer-down inside the popup.
    inside_press: u64,
}

impl StatefulWidget for SlashOptions {
    type State = SlashOptionsState;

    fn create_state(&self) -> SlashOptionsState {
        SlashOptionsState::default()
    }
}

impl State for SlashOptionsState {
    type Widget = SlashOptions;
    type Msg = Msg;

    fn update(&mut self, msg: Msg, w: &SlashOptions, _cx: &mut Cx<'_, Self>) -> Rebuild {
        let slash = w.ui.draft.slash();
        match msg {
            Msg::Pick(at) => {
                slash.choose(at);
            }
            Msg::Scroll(delta) => {
                let shown = slash.shown();
                let n = shown.items.len();
                if n > 0 {
                    if delta > 0 {
                        slash.step(1);
                    } else if delta < 0 {
                        slash.step(n - 1);
                    }
                }
            }
            Msg::InsidePress(press) => {
                self.inside_press = press;
            }
            Msg::PointerUp(press) => {
                if self.inside_press != press && slash.is_open() {
                    slash.hide(w.ui.composer.text());
                }
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &SlashOptions, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let shown = w.ui.draft.slash().shown();
        if shown.items.is_empty() || w.ui.find.active() {
            return SizedBox::shrink().into();
        }
        let max_rows_cap = w.max_rows;
        let pick_handler =
            |cx: &mut Cx<'_, Self>, idx: usize| cx.map(move |_: PointerEvent| Msg::Pick(idx));
        let on_scroll = cx.map(|e: PointerEvent| Msg::Scroll(e.scroll_y()));
        let tracker = MouseTracker::of(cx);
        let tracker_down = tracker.clone();
        let on_inside_down = cx.map(move |_: PointerEvent| {
            let press = tracker_down.as_ref().map_or(0, MouseTracker::presses);
            Msg::InsidePress(press)
        });
        let on_up = cx.local_sender();
        let slash_for_input = w.ui.draft.slash();
        let tracker_up = tracker;

        // Pre-build tap handlers for the visible window so `LayoutBuilder` needs no `&mut Cx`.
        let start = shown.scroll_top.min(shown.items.len());
        let end = (start + popup::ROWS).min(shown.items.len());
        let taps: Vec<(usize, rtwk::Handler<PointerEvent>)> = (start..end)
            .map(|idx| (idx, pick_handler(cx, idx)))
            .collect();

        let body = LayoutBuilder::new(move |cx, constraints| {
            let width = usize::try_from(constraints.max_width.max(0)).unwrap_or(0);
            let avail_rows = max_rows_cap.unwrap_or(constraints.max_height).max(0) as usize;
            if width == 0 || avail_rows == 0 {
                return SizedBox::shrink().into();
            }
            render_rows(cx, &shown, width, avail_rows, &taps)
        });

        let interactive = Listener::new()
            .behavior(HitTestBehavior::Opaque)
            .scroll_axis(Axis::Vertical)
            .on_scroll(on_scroll)
            .on_pointer_down(on_inside_down)
            .child(body);

        InputListener::new(interactive, move |event| {
            if let InputEvent::Mouse(mouse) = event
                && matches!(mouse.kind, MouseKind::Up)
                && slash_for_input.is_open()
            {
                let press = tracker_up.as_ref().map_or(0, MouseTracker::presses);
                on_up(Msg::PointerUp(press));
            }
            false
        })
        .into()
    }
}

/// Renders the visible slice of slash rows with oracle's `ColumnWidthMode::AutoAllRows` layout,
/// wrapped descriptions and selection/fuzzy-match styles.
fn render_rows(
    cx: &mut Cx<'_, impl Sized>,
    shown: &SlashShown,
    width: usize,
    avail_rows: usize,
    taps: &[(usize, rtwk::Handler<PointerEvent>)],
) -> AnyWidget {
    let seg = segmenter_of(cx);
    let measure = |s: &str| seg.width(s);
    let desc_col = compute_desc_col(&shown.items, width, &measure);
    let desc_width = width.saturating_sub(desc_col);
    let filter = shown
        .query
        .strip_prefix('/')
        .unwrap_or(&shown.query)
        .trim_start();

    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .overflow_intended(true);

    let mut used_rows = 0usize;
    for &(idx, ref on_tap) in taps {
        let Some(item) = shown.items.get(idx) else {
            continue;
        };
        let selected = shown.highlighted == Some(idx) && item.enabled;
        let lines = build_row_lines(
            item, filter, selected, width, desc_col, desc_width, &measure,
        );
        let needed = lines.len();
        if used_rows + needed > avail_rows {
            if used_rows == 0 {
                // Always render what fits of the first row when room is tiny.
                let mut part = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch);
                for spans in lines.into_iter().take(avail_rows) {
                    part = part.child(
                        Text::rich(spans)
                            .wrap(TextWrap::None)
                            .overflow(TextOverflow::Clip),
                    );
                }
                column = column.child(GestureDetector::new().on_tap(on_tap.clone()).child(part));
            }
            break;
        }
        used_rows += needed;
        let mut row_col = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        for spans in lines {
            row_col = row_col.child(
                Text::rich(spans)
                    .wrap(TextWrap::None)
                    .overflow(TextOverflow::Clip),
            );
        }
        column = column.child(GestureDetector::new().on_tap(on_tap.clone()).child(row_col));
    }
    column.into()
}

/// Oracle `compute_desc_col` with `ColumnWidthMode::AutoAllRows`:
/// prefix `"› "` (2) + max label width across all rows + 2 gap, capped at 70% of width.
fn compute_desc_col(
    items: &[Suggestion],
    content_width: usize,
    measure: &dyn Fn(&str) -> usize,
) -> usize {
    if content_width <= 1 {
        return 0;
    }
    let max_desc_col = content_width.saturating_sub(1);
    let max_auto_desc_col = max_desc_col.min((content_width * 70 / 100).max(1));
    let max_name_width = items
        .iter()
        .map(|item| {
            let label = item.label.as_deref().unwrap_or(&item.text);
            2 + measure(label)
        })
        .max()
        .unwrap_or(0);
    max_name_width.saturating_add(2).min(max_auto_desc_col)
}

fn build_row_lines(
    item: &Suggestion,
    filter: &str,
    selected: bool,
    width: usize,
    desc_col: usize,
    desc_width: usize,
    measure: &dyn Fn(&str) -> usize,
) -> Vec<Vec<Span>> {
    let label = item.label.as_deref().unwrap_or(&item.text);
    let detail = item.detail.as_deref().unwrap_or("");
    let desc_lines = if desc_width > 0 && !detail.is_empty() {
        wrap_words(detail, desc_width, measure)
    } else {
        Vec::new()
    };

    let selected_head = Style::new().attrs(Attrs::BOLD | Attrs::REVERSE);
    let selected_desc = Style::new().attrs(Attrs::REVERSE);
    let plain = Style::new();
    let bold = Style::new().attrs(Attrs::BOLD);
    let dim = Style::new().attrs(Attrs::DIM);
    let bold_dim = Style::new().attrs(Attrs::BOLD | Attrs::DIM);

    // First line: prefix + label (clipped to desc_col) + padding to desc_col + desc_line[0]
    let mut first = Vec::new();
    let prefix = if selected { "› " } else { "  " };
    let head_budget = if desc_width > 0 { desc_col } else { width };
    let shown_label = clip_width(label, head_budget.saturating_sub(2), measure);
    let head_cells = 2 + measure(&shown_label);
    let pad_cells = desc_col.saturating_sub(head_cells);

    if selected {
        let mut head = String::with_capacity(prefix.len() + shown_label.len() + pad_cells);
        head.push_str(prefix);
        head.push_str(&shown_label);
        for _ in 0..pad_cells {
            head.push(' ');
        }
        first.push(Span::styled(head, selected_head.clone()));
    } else {
        let base_style = if item.enabled { &plain } else { &dim };
        let mark_style = if item.enabled { &bold } else { &bold_dim };
        first.push(Span::styled(prefix, base_style.clone()));
        push_marked_label(&mut first, &shown_label, filter, base_style, mark_style);
        if pad_cells > 0 {
            first.push(Span::styled(" ".repeat(pad_cells), base_style.clone()));
        }
    }

    let first_desc = desc_lines.first().map(String::as_str).unwrap_or("");
    let desc_cells = measure(first_desc);
    if !first_desc.is_empty() {
        let style = if selected {
            selected_desc.clone()
        } else {
            dim.clone()
        };
        first.push(Span::styled(first_desc.to_owned(), style));
    }
    if selected {
        let trail = width.saturating_sub(head_cells + pad_cells + desc_cells);
        if trail > 0 {
            first.push(Span::styled(" ".repeat(trail), selected_head.clone()));
        }
    }

    let mut out = vec![first];
    for extra in desc_lines.iter().skip(1) {
        let mut spans = Vec::new();
        let extra_cells = measure(extra);
        if selected {
            if desc_col > 0 {
                spans.push(Span::styled(" ".repeat(desc_col), selected_head.clone()));
            }
            spans.push(Span::styled(extra.clone(), selected_desc.clone()));
            let trail = width.saturating_sub(desc_col + extra_cells);
            if trail > 0 {
                spans.push(Span::styled(" ".repeat(trail), selected_head.clone()));
            }
        } else {
            if desc_col > 0 {
                spans.push(Span::styled(" ".repeat(desc_col), dim.clone()));
            }
            spans.push(Span::styled(extra.clone(), dim.clone()));
        }
        out.push(spans);
    }
    out
}

/// Pushes `label` as spans with fuzzy-match positions of `filter` (matched after the leading `/`,
/// against the command name before any `" (disabled)"` suffix) highlighted with `mark_style`.
fn push_marked_label(
    spans: &mut Vec<Span>,
    label: &str,
    filter: &str,
    base_style: &Style,
    mark_style: &Style,
) {
    let mut positions: Vec<usize> = Vec::new();
    if !filter.is_empty()
        && let Some(after_slash) = label.strip_prefix('/')
    {
        let name_part = after_slash.split(' ').next().unwrap_or(after_slash);
        if let Some(matched) = fuzzy_match(filter, name_part) {
            // Offset by 1 byte for the leading `/`.
            positions = matched.positions.into_iter().map(|p| p + 1).collect();
        }
    }
    if positions.is_empty() {
        spans.push(Span::styled(label.to_owned(), base_style.clone()));
        return;
    }
    let mut run = String::new();
    let mut run_marked = false;
    for (byte_idx, ch) in label.char_indices() {
        let marked = positions.binary_search(&byte_idx).is_ok();
        if !run.is_empty() && marked != run_marked {
            let style = if run_marked { mark_style } else { base_style };
            spans.push(Span::styled(std::mem::take(&mut run), style.clone()));
        }
        run_marked = marked;
        run.push(ch);
    }
    if !run.is_empty() {
        let style = if run_marked { mark_style } else { base_style };
        spans.push(Span::styled(run, style.clone()));
    }
}

/// Word-wraps `text` into lines of at most `max_width` display columns (matching `textwrap` word
/// wrapping used by oracle's `wrap_two_column_row`).
fn wrap_words(text: &str, max_width: usize, measure: &dyn Fn(&str) -> usize) -> Vec<String> {
    if max_width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_w = 0usize;
    for word in text.split_whitespace() {
        let word_w = measure(word);
        if current.is_empty() {
            if word_w <= max_width {
                current.push_str(word);
                current_w = word_w;
            } else {
                // Hard-break an overlong token across lines.
                for ch in word.chars() {
                    let mut buf = [0u8; 4];
                    let cw = measure(ch.encode_utf8(&mut buf));
                    if current_w + cw > max_width && !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                        current_w = 0;
                    }
                    current.push(ch);
                    current_w += cw;
                }
            }
        } else if current_w + 1 + word_w <= max_width {
            current.push(' ');
            current.push_str(word);
            current_w += 1 + word_w;
        } else {
            lines.push(std::mem::take(&mut current));
            current_w = 0;
            if word_w <= max_width {
                current.push_str(word);
                current_w = word_w;
            } else {
                for ch in word.chars() {
                    let mut buf = [0u8; 4];
                    let cw = measure(ch.encode_utf8(&mut buf));
                    if current_w + cw > max_width && !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                        current_w = 0;
                    }
                    current.push(ch);
                    current_w += cw;
                }
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn clip_width(text: &str, max_width: usize, measure: &dyn Fn(&str) -> usize) -> String {
    if measure(text) <= max_width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut w = 0usize;
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let cw = measure(ch.encode_utf8(&mut buf));
        if w + cw > max_width {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out
}
