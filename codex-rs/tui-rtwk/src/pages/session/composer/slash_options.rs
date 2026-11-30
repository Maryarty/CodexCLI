//! In-layout options view for the slash command popup (`RawAutocomplete.optionsViewBuilder` shape,
//! tree §1b, §6, closing G68).
//!
//! Renders above the composer inside `ComposerBox` (and `composer/alone`), never as a floating
//! `Popover`, matching oracle `command_popup.rs` + `selection_popup_common.rs`:
//! - `ColumnWidthMode::AutoAllRows`: aligned description column (`"› "` + widest command name + 2,
//!   capped at 70% of width).
//! - Native rtwk `Row` + `SizedBox(desc_col)` + `Expanded(Text::new(detail).wrap(TextWrap::Word))`
//!   so descriptions wrap natively on continuation lines aligned to `desc_col`, with `BoxWidget`
//!   filling `Attrs::REVERSE` across the whole selected row.
//! - Fuzzy-matched characters bolded in unselected rows (matched after the leading `/`).
//! - Disabled rows rendered dim without `› ` even if nothing is selectable.
//! - Pointer tap picks the clicked row (`Slash::choose`), mouse wheel steps the highlight, and a
//!   pointer-up outside the popup dismisses it (`Slash::hide`) while keeping the draft.

use std::rc::Rc;

use rtwk::editing::Suggestion;
use rtwk::foundation::{Listenable, ListenableBuilder, VoidCallback};
use rtwk::gestures::{GestureDetector, Listener, MouseTracker, PointerEvent};
use rtwk::layout::{
    Axis, BoxConstraints, BoxWidget, Column, ConstrainedBox, CrossAxisAlignment, Expanded, FlexFit,
    Flexible, MainAxisSize, Row, SizedBox, UNBOUNDED,
};
use rtwk::prelude::HitTestBehavior;
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{Text, TextOverflow, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, Key, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::kit::fuzzy::fuzzy_match;

use crate::pages::session::popup::ROWS as MAX_POPUP_ROWS;
use crate::widgets::composer_draft::{Slash, SlashShown};
use crate::widgets::measure;
use crate::widgets::thread_ui::ThreadUi;

/// Flex factor for an open popup above the composer (matches `mention::OPEN_FLEX`).
const OPEN_FLEX: i32 = 1000;

fn visibility_listenable(ui: &ThreadUi) -> Rc<impl Listenable + 'static> {
    Rc::new(<dyn Listenable>::merge([
        Some(ui.draft.slash().listenable() as Rc<dyn Listenable>),
        Some(ui.find.listenable() as Rc<dyn Listenable>),
    ]))
}

/// Wraps a page subtree so any pointer press outside [`SlashOptions`] dismisses the open slash
/// popup while keeping the draft.
pub fn dismiss_scope(ui: Rc<ThreadUi>, child: AnyWidget) -> AnyWidget {
    DismissScope { ui, child }.into()
}

#[derive(Clone)]
struct DismissScope {
    ui: Rc<ThreadUi>,
    child: AnyWidget,
}

impl PartialEq for DismissScope {
    fn eq(&self, other: &DismissScope) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.child == other.child
    }
}

impl_widget!(stateful eq DismissScope);

struct DismissScopeState;

impl StatefulWidget for DismissScope {
    type State = DismissScopeState;

    fn create_state(&self) -> DismissScopeState {
        DismissScopeState
    }
}

impl State for DismissScopeState {
    type Widget = DismissScope;
    type Msg = u64;

    fn update(&mut self, press: u64, w: &DismissScope, _: &mut Cx<'_, Self>) -> Rebuild {
        w.ui.draft
            .slash()
            .dismiss_outside_press(press, w.ui.composer.text());
        Rebuild::No
    }

    fn build(&self, w: &DismissScope, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tracker = MouseTracker::of(cx);
        Listener::new()
            .behavior(HitTestBehavior::Translucent)
            .on_pointer_down(
                cx.map(move |_: PointerEvent| tracker.as_ref().map_or(0, MouseTracker::presses)),
            )
            .child(w.child.clone())
            .into()
    }
}

/// Mounts the slash command options view as a column child inside `ComposerBox`: zero height when
/// closed, passive, or while Find is active; `Flexible(OPEN_FLEX, Loose)` when open so it takes
/// the rows left above the composer without overflowing the footer.
pub fn slot(ui: Rc<ThreadUi>, passive: bool) -> AnyWidget {
    if passive {
        return SizedBox::shrink().into();
    }
    let listenable = visibility_listenable(&ui);
    AnyWidget::from(ListenableBuilder::new(listenable, move |_, _| {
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
    .with_key(Key::value("slash-options"))
}

/// Mounts the slash command options view capped to at most `room` rows, for standalone harnesses
/// (`composer/alone`) where the draft takes the remaining height.
pub fn capped(ui: Rc<ThreadUi>, room: i32) -> AnyWidget {
    let listenable = visibility_listenable(&ui);
    AnyWidget::from(ListenableBuilder::new(listenable, move |_, _| {
        if !ui.draft.slash().is_open() || ui.find.active() {
            return SizedBox::shrink().into();
        }
        let max_rows = usize::try_from(room.max(0)).unwrap_or(0);
        ConstrainedBox::new(
            BoxConstraints::new(0, UNBOUNDED, 0, room.max(0)),
            SlashOptions {
                ui: ui.clone(),
                max_rows: Some(max_rows),
            },
        )
        .into()
    }))
    .with_key(Key::value("slash-options"))
}

#[derive(Clone)]
struct SlashOptions {
    ui: Rc<ThreadUi>,
    max_rows: Option<usize>,
}

impl PartialEq for SlashOptions {
    fn eq(&self, other: &SlashOptions) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.max_rows == other.max_rows
    }
}

impl_widget!(stateful eq SlashOptions);

#[derive(Clone, Copy, Debug)]
enum Msg {
    Changed,
    Pick(usize),
    Scroll(i32),
    InsideDown(u64),
}

#[derive(Default)]
struct SlashOptionsState {
    listening: Option<(Slash, VoidCallback)>,
}

impl SlashOptionsState {
    fn listen(&mut self, ui: &ThreadUi, tell: Rc<dyn Fn(Msg)>) {
        self.unlisten();
        let slash = ui.draft.slash();
        let cb: VoidCallback = Rc::new(move || tell(Msg::Changed));
        slash.listenable().add_listener(cb.clone());
        self.listening = Some((slash, cb));
    }

    fn unlisten(&mut self) {
        if let Some((slash, cb)) = self.listening.take() {
            slash.listenable().remove_listener(&cb);
        }
    }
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

    fn init_state(&mut self, w: &SlashOptions, cx: &mut Cx<'_, Self>) {
        let tell = cx.local_sender();
        self.listen(&w.ui, tell);
    }

    fn did_update_widget(&mut self, old: &SlashOptions, w: &SlashOptions, cx: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            let tell = cx.local_sender();
            self.listen(&w.ui, tell);
        }
    }

    fn dispose(&mut self) {
        self.unlisten();
    }

    fn update(&mut self, msg: Msg, w: &SlashOptions, _cx: &mut Cx<'_, Self>) -> Rebuild {
        let slash = w.ui.draft.slash();
        match msg {
            Msg::Changed => return Rebuild::Yes,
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
            Msg::InsideDown(press) => {
                slash.note_inside_press(press);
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
        let on_scroll = cx.map(|e: PointerEvent| Msg::Scroll(e.scroll_y()));
        let tracker = MouseTracker::of(cx);
        let on_inside_down = cx.map(move |_: PointerEvent| {
            Msg::InsideDown(tracker.as_ref().map_or(0, MouseTracker::presses))
        });

        let visible_start = shown.scroll_top.min(shown.items.len());
        let visible_end = (visible_start + MAX_POPUP_ROWS).min(shown.items.len());
        let taps: Vec<(usize, rtwk::Handler<PointerEvent>)> = (visible_start..visible_end)
            .map(|idx| (idx, cx.map(move |_: PointerEvent| Msg::Pick(idx))))
            .collect();

        let body = LayoutBuilder::new(move |cx, constraints| {
            let width = usize::try_from(constraints.max_width.max(0)).unwrap_or(0);
            let avail_rows = usize::try_from(constraints.max_height.max(0))
                .unwrap_or(MAX_POPUP_ROWS)
                .min(max_rows_cap.unwrap_or(usize::MAX));
            if width == 0 || avail_rows == 0 {
                return SizedBox::shrink().into();
            }
            render_rows(cx, &shown, width, avail_rows, &taps)
        });

        Listener::new()
            .behavior(HitTestBehavior::Opaque)
            .scroll_axis(Axis::Vertical)
            .on_scroll(on_scroll)
            .on_pointer_down(on_inside_down)
            .child(body)
            .into()
    }
}

/// Renders the visible slice of slash rows with oracle's `ColumnWidthMode::AutoAllRows` layout,
/// native rtwk wrapped descriptions, and selection/fuzzy-match styles.
fn render_rows(
    cx: &mut Cx<'_, impl Sized>,
    shown: &SlashShown,
    width: usize,
    avail_rows: usize,
    taps: &[(usize, rtwk::Handler<PointerEvent>)],
) -> AnyWidget {
    let seg = segmenter_of(cx);
    let desc_col = compute_desc_col(&shown.items, width, |s| seg.width(s));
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
        let detail = item.detail.as_deref().unwrap_or("");
        let needed = if desc_width > 0 && !detail.is_empty() {
            measure::rows(seg, detail, desc_width).len().max(1)
        } else {
            1
        };
        if used_rows + needed > avail_rows {
            if used_rows == 0 {
                let selected = shown.highlighted == Some(idx) && item.enabled;
                let row = build_row(
                    item,
                    filter,
                    selected,
                    desc_col,
                    desc_width,
                    Some(avail_rows),
                );
                column = column.child(GestureDetector::new().on_tap(on_tap.clone()).child(row));
            }
            break;
        }
        used_rows += needed;
        let selected = shown.highlighted == Some(idx) && item.enabled;
        let row = build_row(item, filter, selected, desc_col, desc_width, None);
        column = column.child(GestureDetector::new().on_tap(on_tap.clone()).child(row));
    }
    column.into()
}

/// Oracle `compute_desc_col` with `ColumnWidthMode::AutoAllRows`:
/// prefix `"› "` (2) + max label width across all rows + 2 gap, capped at 70% of width.
fn compute_desc_col(
    items: &[Suggestion],
    content_width: usize,
    measure: impl Fn(&str) -> usize,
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

fn build_row(
    item: &Suggestion,
    filter: &str,
    selected: bool,
    desc_col: usize,
    desc_width: usize,
    max_lines: Option<usize>,
) -> AnyWidget {
    let label = item.label.as_deref().unwrap_or(&item.text);
    let detail = item.detail.as_deref().unwrap_or("");

    let selected_head = Style::new().attrs(Attrs::BOLD | Attrs::REVERSE);
    let selected_desc = Style::new().attrs(Attrs::REVERSE);
    let plain = Style::new();
    let bold = Style::new().attrs(Attrs::BOLD);
    let dim = Style::new().attrs(Attrs::DIM);
    let bold_dim = Style::new().attrs(Attrs::BOLD | Attrs::DIM);

    let prefix = if selected { "› " } else { "  " };
    let mut head_spans = Vec::new();
    if selected {
        head_spans.push(Span::styled(prefix, selected_head.clone()));
        head_spans.push(Span::styled(label.to_owned(), selected_head));
    } else {
        let base_style = if item.enabled { &plain } else { &dim };
        let mark_style = if item.enabled { &bold } else { &bold_dim };
        head_spans.push(Span::styled(prefix, base_style.clone()));
        push_marked_label(&mut head_spans, label, filter, base_style, mark_style);
    }

    let head = Text::rich(head_spans)
        .wrap(TextWrap::None)
        .overflow(TextOverflow::Clip);

    let row_widget: AnyWidget = if desc_width > 0 && !detail.is_empty() {
        let desc_style = if selected { selected_desc.clone() } else { dim };
        let mut desc = Text::new(detail.to_owned())
            .style(desc_style)
            .wrap(TextWrap::Word)
            .overflow(TextOverflow::Clip);
        if let Some(limit) = max_lines {
            desc = desc.max_lines(Some(limit));
        }
        let col_w = i32::try_from(desc_col).unwrap_or(i32::MAX);
        Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(SizedBox::new(Some(col_w), None, Some(head.into())))
            .child(Expanded::new(1, desc))
            .into()
    } else {
        head.into()
    };

    if selected {
        BoxWidget::new()
            .style(selected_desc)
            .child(row_widget)
            .into()
    } else {
        row_widget
    }
}

/// Pushes `label` as spans with fuzzy-match positions of `filter` (matched after the leading `/`,
/// matching oracle `command_popup::filtered_items`) rendered in `mark_style`.
fn push_marked_label(
    out: &mut Vec<Span>,
    label: &str,
    filter: &str,
    base_style: &Style,
    mark_style: &Style,
) {
    let indices: Option<Vec<usize>> = if filter.is_empty() {
        None
    } else if let Some(rest) = label.strip_prefix('/') {
        fuzzy_match(rest, filter).map(|(idx, _)| idx.into_iter().map(|i| i + 1).collect())
    } else {
        fuzzy_match(label, filter).map(|(idx, _)| idx)
    };
    let Some(indices) = indices else {
        out.push(Span::styled(label.to_owned(), base_style.clone()));
        return;
    };
    let mut mark_iter = indices.into_iter().peekable();
    let mut buf = String::new();
    let mut buf_marked = false;
    for (char_idx, ch) in label.chars().enumerate() {
        let is_marked = mark_iter.peek().copied() == Some(char_idx);
        if is_marked {
            mark_iter.next();
        }
        if !buf.is_empty() && buf_marked != is_marked {
            let style = if buf_marked { mark_style } else { base_style };
            out.push(Span::styled(std::mem::take(&mut buf), style.clone()));
        }
        buf_marked = is_marked;
        buf.push(ch);
    }
    if !buf.is_empty() {
        let style = if buf_marked { mark_style } else { base_style };
        out.push(Span::styled(buf, style.clone()));
    }
}
