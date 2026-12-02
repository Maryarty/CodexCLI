//! The option rows of a dialog (the oracle's `list_selection_view`: a number
//! and a label, a description column that wraps, the cursor row marked `›`),
//! one for the confirmation of the agents, the generic selection dialog and
//! the request dialog of approvals. Built on `ListView::builder` +
//! `ListController::ensure_index_visible` (`shrink_wrap(true)` inside a
//! `Flexible` so short dialogs hug their options and tall ones scroll), with
//! the cursor in a `SelectionController`.
//!
//! The mouse (ADR-011) is the widget's own, the controller stays the only
//! holder of the cursor: each row is a `GestureDetector` whose tap moves the
//! cursor there (told to `on_move`), and a tap on the row the cursor is
//! already on, or a double tap (its two taps), accepts it (`on_accept(row)`:
//! the caller turns it into what Enter does at that row). The wheel is the
//! `ListView`'s own.

use std::rc::Rc;

use rtwk::controls::SelectionController;
use rtwk::foundation::{ChangeNotifier, ListenableBuilder, Listening};
use rtwk::gestures::{GestureDetector, PointerEvent};
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, Flexible, MainAxisSize, Row,
    SizedBox,
};
use rtwk::prelude::HitTestBehavior;
use rtwk::scroll::{ListController, ListView, ScrollController};
use rtwk::style::{Span, Style};
use rtwk::text::{LineBreaks, Text, segmenter_of};
use rtwk::{AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};

use super::measure;

/// The horizontal gap between the label column and the description column.
pub(crate) const COLUMN_GAP: usize = 2;

/// Maximum label-column width for a two-column option/picker list at `room` cells:
/// 70% of `room` minus [`COLUMN_GAP`] so the description column keeps at least 30%
/// (oracle `compute_desc_col`).
pub(crate) fn description_column_cap(room: usize) -> usize {
    (room * 70 / 100).saturating_sub(COLUMN_GAP)
}

/// A row: the label (`1. name`) and the description beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionRow {
    pub label: String,
    pub description: Option<String>,
}

/// A row whose label hangs: the `prefix` (the number, `1. `, or blanks for a
/// row that has none) stays at the left, the label (spans: an underlined
/// hotkey, a coloured status) wraps to the right of it and its continuation
/// lines start under the label's first cell (the oracle's `wrap_indent`).
#[derive(Clone, Debug, PartialEq)]
pub struct RichRow {
    pub prefix: String,
    pub label: Vec<Span>,
    pub description: Option<String>,
}

/// A row of the stacked menu: the lead (the mark and the number, as the
/// cursor row has it and as the others do), the label and the description
/// under it. A row that is not `enabled` is shown and cannot be tapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackedRow {
    pub lead_on: String,
    pub lead_off: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
}

/// The look of the stacked menu: the cursor row's lead and label and
/// description, the others' label and description, and the indent of the
/// description line.
#[derive(Clone, Debug)]
pub struct Stacked {
    pub indent: &'static str,
    pub cursor_lead: Style,
    pub cursor_label: Style,
    pub cursor_description: Style,
    pub label: Style,
    pub description: Style,
}

/// What the list draws: a row of either kind.
struct Item {
    /// `Some`: a hanging label (the mark and the prefix in a column of their
    /// own); `None`: the mark and the label in one text.
    prefix: Option<String>,
    label: Vec<Span>,
    description: Option<String>,
}

impl Item {
    fn text(&self) -> String {
        self.label.iter().map(|span| span.text.as_ref()).collect()
    }
}

/// The styles of a row: the cursor row, the label and the description of
/// the others.
#[derive(Clone, Debug)]
pub struct OptionStyles {
    pub cursor: Style,
    pub label: Style,
    pub description: Style,
}

/// The cursor and the scroll of the rows.
#[derive(Clone)]
pub struct Options {
    selection: SelectionController<usize>,
    scroll: ListController,
    /// Signals [`OptionsScroll`] to bring the cursor row into view once without
    /// double-scrolling via both `ensure_index_visible` and whole-item alignment.
    reveal: Rc<ChangeNotifier>,
    /// Told the row a tap moved the cursor to.
    moved: Option<Handler<usize>>,
    /// Told the row a tap accepted (the cursor was on it) or a double tap.
    accept: Option<Handler<usize>>,
}

/// Two `Options` are the same when they share the controllers and tell the
/// same handlers (what a row's tap widget compares).
impl PartialEq for Options {
    fn eq(&self, other: &Options) -> bool {
        self.scroll == other.scroll && self.moved == other.moved && self.accept == other.accept
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

impl Options {
    pub fn new() -> Self {
        let selection = SelectionController::new();
        selection.set_cursor(Some(0));
        Self {
            selection,
            scroll: ListController::new(),
            reveal: Rc::new(ChangeNotifier::new()),
            moved: None,
            accept: None,
        }
    }

    /// The same controllers, telling `handler` the row a tap accepts: a tap
    /// on the row the cursor is on, or a double tap. Made by the state that
    /// builds the rows (`cx.map(|row: usize| Msg::Accept(row))`); the cursor
    /// is on the row already when it is told.
    #[must_use]
    pub fn on_accept(&self, handler: Handler<usize>) -> Options {
        Options {
            accept: Some(handler),
            ..self.clone()
        }
    }

    /// The same controllers, telling `handler` the row a tap moved the
    /// cursor to (for a screen that shows something that follows the cursor).
    #[must_use]
    pub fn on_move(&self, handler: Handler<usize>) -> Options {
        Options {
            moved: Some(handler),
            ..self.clone()
        }
    }

    /// The row the cursor is on.
    pub fn cursor(&self) -> usize {
        self.selection.cursor().unwrap_or(0)
    }

    /// No row has the cursor (the oracle's `selected_idx: None`): no row is marked until a key
    /// or a tap sets one. `cursor()` still answers row 0, where a step starts.
    pub fn clear(&self) {
        self.selection.set_cursor(None);
    }

    /// The cursor goes to `row` and the list scrolls to show it.
    pub fn set(&self, row: usize) {
        self.selection.set_cursor(Some(row));
        self.reveal.notify_listeners();
    }

    /// The cursor one row on (`delta` 1) or back, round the ends.
    pub fn step(&self, delta: i64, len: usize) {
        if len == 0 {
            return;
        }
        let len = i64::try_from(len).unwrap_or(1);
        let from = i64::try_from(self.cursor()).unwrap_or(0);
        self.set(usize::try_from((from + delta).rem_euclid(len)).unwrap_or(0));
    }

    /// The scroll of the rows, for what shows whether rows are hidden above
    /// or below (the oracle's picker arrows).
    pub fn scroll(&self) -> ScrollController {
        self.scroll.as_scroll_controller().clone()
    }

    pub fn dispose(&self) {
        self.selection.dispose();
        self.scroll.dispose();
        self.reveal.dispose();
    }

    /// The rows: as tall as they are, scrolled by the room the dialog leaves
    /// (a `Flexible` for the `Column` of the dialog).
    pub fn view(&self, rows: Rc<Vec<OptionRow>>, styles: OptionStyles, indent: i32) -> AnyWidget {
        let items = rows
            .iter()
            .map(|row| Item {
                prefix: None,
                label: vec![Span::new(row.label.clone())],
                description: row.description.clone(),
            })
            .collect();
        self.items_view(Rc::new(items), styles, indent)
    }

    /// The same with hanging, styled labels (`RichRow`).
    pub fn view_rich(
        &self,
        rows: Rc<Vec<RichRow>>,
        styles: OptionStyles,
        indent: i32,
    ) -> AnyWidget {
        let items = rows
            .iter()
            .map(|row| Item {
                prefix: Some(row.prefix.clone()),
                label: row.label.clone(),
                description: row.description.clone(),
            })
            .collect();
        self.items_view(Rc::new(items), styles, indent)
    }

    /// The rows as a menu whose descriptions stand under the labels, a blank
    /// row after each (the oracle's `render_pick_mode`: one paragraph, the
    /// lines wrap where they stand). When the room the menu is given is less
    /// than that, the descriptions and gaps give way and the labels stay (a
    /// `LayoutBuilder` over the room, which the `Column` it stands in gives
    /// after the lines around it). A `Flexible` for that `Column`.
    pub fn view_stacked(&self, rows: Rc<Vec<StackedRow>>, look: Stacked) -> AnyWidget {
        let me = self.clone();
        Flexible::new(
            1,
            LayoutBuilder::new(move |cx, constraints| {
                let seg = segmenter_of(cx);
                let width = usize::try_from(constraints.max_width).unwrap_or(0).max(1);
                let lines = |text: &str| -> i64 {
                    i64::try_from(measure::wrapped_lines(seg, text, width, LineBreaks::TWK, 0))
                        .unwrap_or(1)
                };
                let full: i64 = rows
                    .iter()
                    .map(|row| {
                        let head = lines(&[row.lead_off.as_str(), row.label.as_str()].concat());
                        let body = lines(&[look.indent, row.description.as_str()].concat());
                        head + body + 1
                    })
                    .sum();
                let compact = full > i64::from(constraints.max_height);
                let (rows, look, me) = (rows.clone(), look.clone(), me.clone());
                let (scroll, selection, reveal) = (
                    me.scroll.clone(),
                    me.selection.clone(),
                    me.reveal.clone(),
                );
                let list = ListView::builder(rows.len(), move |index| {
                    let row = rows[index].clone();
                    let enabled = row.enabled;
                    let (look, watch) = (look.clone(), me.selection.clone());
                    let lines = ListenableBuilder::new(watch.clone().listenable(), move |_, _| {
                        let on = watch.cursor() == Some(index) && row.enabled;
                        let (head, body) = if on {
                            (
                                vec![
                                    Span::styled(row.lead_on.clone(), look.cursor_lead.clone()),
                                    Span::styled(row.label.clone(), look.cursor_label.clone()),
                                ],
                                look.cursor_description.clone(),
                            )
                        } else {
                            (
                                vec![Span::styled(
                                    [row.lead_off.as_str(), row.label.as_str()].concat(),
                                    look.label.clone(),
                                )],
                                look.description.clone(),
                            )
                        };
                        let mut lines = Column::new()
                            .main_axis_size(MainAxisSize::Min)
                            .cross_axis_alignment(CrossAxisAlignment::Stretch)
                            .child(Text::rich(head));
                        if !compact {
                            lines = lines.child(Text::rich(vec![Span::styled(
                                [look.indent, row.description.as_str()].concat(),
                                body,
                            )]));
                        }
                        lines.into()
                    });
                    let item: AnyWidget = if enabled {
                        me.tap(index, lines)
                    } else {
                        lines.into()
                    };
                    if compact {
                        item
                    } else {
                        Column::new()
                            .main_axis_size(MainAxisSize::Min)
                            .cross_axis_alignment(CrossAxisAlignment::Stretch)
                            .child(item)
                            .child(SizedBox::new(None, Some(1), None))
                            .into()
                    }
                })
                .shrink_wrap(true)
                .controller(scroll.clone())
                .can_request_focus(false);
                OptionsScroll {
                    scroll,
                    selection,
                    reveal,
                    heights: None,
                    child: list.into(),
                }
                .into()
            }),
        )
        .into()
    }

    /// A row high, `mark` where rows are scrolled out of view above (or
    /// below), in `style`: the oracle's `↑` and `↓` of a picker. It follows
    /// the scroll of the rows.
    pub fn arrow(&self, above: bool, mark: &'static str, style: Style) -> AnyWidget {
        scroll_arrow(&self.scroll, above, mark, style)
    }

    /// `child` as the row `index`'s: a tap on it moves the cursor there or
    /// accepts (see the module's note).
    fn tap(&self, index: usize, child: impl Into<AnyWidget>) -> AnyWidget {
        TapRow {
            options: self.clone(),
            index,
            child: child.into(),
        }
        .into()
    }

    fn items_view(&self, items: Rc<Vec<Item>>, styles: OptionStyles, indent: i32) -> AnyWidget {
        let me = self.clone();
        let (selection, scroll) = (self.selection.clone(), self.scroll.clone());
        Flexible::new(
            1,
            LayoutBuilder::new(move |cx, constraints| {
                let seg = segmenter_of(cx);
                let hang = items.iter().any(|item| item.prefix.is_some());
                // The mark and the prefix: the column of a hanging label.
                let lead = |item: &Item| {
                    seg.width(&format!(
                        "\u{203a} {}",
                        item.prefix.as_deref().unwrap_or("")
                    ))
                };
                let lead_width = if hang {
                    items.iter().map(lead).max().unwrap_or(0)
                } else {
                    0
                };
                let wide = |item: &Item| {
                    if hang {
                        seg.width(&item.text())
                    } else {
                        seg.width(&format!("\u{203a} {}", item.text()))
                    }
                };
                let room = usize::try_from((constraints.max_width - 2 * indent).max(0)).unwrap_or(0);
                // The label column is the widest label, at most 70% of the
                // room less the gap (the oracle's `compute_desc_col`) when
                // there are descriptions: a longer label wraps inside it.
                let described = items.iter().any(|item| {
                    item.description
                        .as_deref()
                        .is_some_and(|text| !text.is_empty())
                });
                let cap = if described {
                    description_column_cap(room)
                } else {
                    room
                }
                .saturating_sub(lead_width)
                .max(1);
                let label_cols = items.iter().map(wide).max().unwrap_or(0).min(cap).max(1);
                let label_width = i32::try_from(label_cols).unwrap_or(1);
                let lead_cols = i32::try_from(lead_width).unwrap_or(0);
                let description_width = room
                    .saturating_sub(lead_width + label_cols + COLUMN_GAP)
                    .max(1);
                let heights: Vec<i64> = items
                    .iter()
                    .map(|item| {
                        let desc_lines = item.description.as_deref().map_or(1, |text| {
                            measure::wrapped_lines(seg, text, description_width, LineBreaks::TWK, 0)
                        });
                        let text = if hang {
                            item.text()
                        } else {
                            ["\u{203a} ", item.text().as_str()].concat()
                        };
                        let label_lines =
                            measure::wrapped_lines(seg, &text, label_cols, LineBreaks::TWK, 0);
                        i64::try_from(desc_lines.max(label_lines).max(1)).unwrap_or(1)
                    })
                    .collect();
                let total: i64 = heights.iter().sum();
                let max_height = i64::from(constraints.max_height);
                let tail = if total > max_height {
                    let mut last_window = 0i64;
                    for &h in heights.iter().rev() {
                        if last_window > 0 && last_window + h > max_height {
                            break;
                        }
                        last_window += h;
                    }
                    i32::try_from((max_height - last_window).max(0)).unwrap_or(0)
                } else {
                    0
                };

                let (sel_for_scroll, reveal_for_scroll) = (selection.clone(), me.reveal.clone());
                let (items, styles, selection, me) = (
                    items.clone(),
                    styles.clone(),
                    selection.clone(),
                    me.clone(),
                );
                let list = ListView::builder(items.len(), move |index| {
                    let item = &items[index];
                    let (lead_text, label, desc) = (
                        item.prefix.clone().unwrap_or_default(),
                        item.label.clone(),
                        item.description.clone().unwrap_or_default(),
                    );
                    let (watch, st) = (selection.clone(), styles.clone());
                    let row = ListenableBuilder::new(watch.clone().listenable(), move |_, _| {
                        let on = watch.cursor() == Some(index);
                        let mark = if on { "\u{203a} " } else { "  " };
                        let label_style = if on {
                            st.cursor.clone()
                        } else {
                            st.label.clone()
                        };
                        let desc_style = if on {
                            st.cursor.clone()
                        } else {
                            st.description.clone()
                        };
                        let mut line = Row::new().cross_axis_alignment(CrossAxisAlignment::Start);
                        let label_widget = if hang {
                            line = line.child(SizedBox::new(
                                Some(lead_cols),
                                None,
                                Some(
                                    Text::line([mark, lead_text.as_str()].concat())
                                        .style(label_style.clone())
                                        .into(),
                                ),
                            ));
                            Text::rich(label.clone()).style(label_style.clone())
                        } else {
                            let mut spans = Vec::with_capacity(label.len() + 1);
                            spans.push(Span::new(mark));
                            spans.extend(label.iter().cloned());
                            Text::rich(spans).style(label_style.clone())
                        };
                        if described {
                            line = line
                                .child(SizedBox::new(
                                    Some(label_width),
                                    None,
                                    Some(label_widget.into()),
                                ))
                                .child(SizedBox::new(Some(2), None, None))
                                .child(Expanded::new(
                                    1,
                                    Text::new(desc.clone()).style(desc_style),
                                ));
                        } else {
                            line = line.child(Expanded::new(1, label_widget));
                        }
                        cursor_fill(on, &label_style, line.into())
                    });
                    me.tap(index, row)
                })
                .shrink_wrap(true)
                .padding(EdgeInsets::only(indent, 0, indent, tail))
                .controller(scroll.clone())
                .can_request_focus(false);
                OptionsScroll {
                    scroll: scroll.clone(),
                    selection: sel_for_scroll,
                    reveal: reveal_for_scroll,
                    heights: (total > max_height).then_some(heights),
                    child: list.into(),
                }
                .into()
            }),
        )
        .into()
    }
}

/// Aligns `ListController` once per cursor change: to a whole-item window when
/// `heights` is `Some` (overflowing wrapped list, oracle
/// `is_selected_visible_in_wrapped_viewport`), or via `ensure_index_visible`
/// otherwise. Driven strictly from `Options::set` notifications in `update()`.
#[derive(Clone)]
struct OptionsScroll {
    scroll: ListController,
    selection: SelectionController<usize>,
    reveal: Rc<ChangeNotifier>,
    heights: Option<Vec<i64>>,
    child: AnyWidget,
}

impl PartialEq for OptionsScroll {
    fn eq(&self, other: &Self) -> bool {
        self.scroll == other.scroll
            && self.selection == other.selection
            && Rc::ptr_eq(&self.reveal, &other.reveal)
            && self.heights == other.heights
            && self.child == other.child
    }
}

#[derive(Default)]
struct OptionsScrollState {
    listening: Option<Listening>,
}

impl OptionsScrollState {
    fn sync(&self, w: &OptionsScroll) {
        let Some(row) = w.selection.cursor() else {
            return;
        };
        let Some(heights) = &w.heights else {
            w.scroll.ensure_index_visible(row);
            return;
        };
        if row >= heights.len() || !w.scroll.has_clients() {
            return;
        }
        let position = w.scroll.position();
        let (pixels, view) = (position.pixels(), position.viewport_dimension());
        let mut tops = Vec::with_capacity(heights.len());
        let mut top = 0;
        for height in heights {
            tops.push(top);
            top += height;
        }
        let mut first = tops.iter().position(|top| *top >= pixels).unwrap_or(row);
        if row < first {
            first = row;
        } else {
            while first < row && !fits(&heights[first..], row - first, view) {
                first += 1;
            }
        }
        if tops[first] != pixels {
            w.scroll.jump_to_index(first);
        }
    }
}

impl StatefulWidget for OptionsScroll {
    type State = OptionsScrollState;

    fn create_state(&self) -> OptionsScrollState {
        OptionsScrollState::default()
    }
}

impl_widget!(stateful eq OptionsScroll);

impl State for OptionsScrollState {
    type Widget = OptionsScroll;
    type Msg = ();

    fn init_state(&mut self, w: &OptionsScroll, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, w.reveal.clone(), ()));
        if w.selection.cursor().is_some_and(|row| row > 0) {
            cx.emit(&cx.send(()), ());
        }
    }

    fn did_update_widget(
        &mut self,
        old: &OptionsScroll,
        w: &OptionsScroll,
        cx: &mut Cx<'_, Self>,
    ) {
        if !Rc::ptr_eq(&old.reveal, &w.reveal) {
            if let Some(listening) = self.listening.take() {
                listening.cancel();
            }
            self.listening = Some(Listening::new(cx, w.reveal.clone(), ()));
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.listening.take() {
            listening.cancel();
        }
    }

    fn update(&mut self, (): (), w: &OptionsScroll, _: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.listening {
            listening.handled();
        }
        self.sync(w);
        Rebuild::No
    }

    fn build(&self, w: &OptionsScroll, _: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}

/// Whether the row `at` of `heights` (the first of them the top of the
/// window) is whole in a window `view` lines high (the oracle's
/// `is_selected_visible_in_wrapped_viewport`).
fn fits(heights: &[i64], at: usize, view: i64) -> bool {
    let mut used = 0;
    for (index, height) in heights.iter().enumerate() {
        if used > 0 && used + height > view {
            return false;
        }
        if index == at {
            return true;
        }
        used += height;
        if used >= view {
            return false;
        }
    }
    false
}

/// A 1-row overflow arrow (`↑` / `↓`) observing a `ListController` directly.
pub fn scroll_arrow(
    scroll: &ListController,
    above: bool,
    mark: &'static str,
    style: Style,
) -> AnyWidget {
    let scroll = scroll.clone();
    let watched = Rc::new((*scroll).clone());
    SizedBox::new(
        None,
        Some(1),
        Some(
            ListenableBuilder::new(watched, move |_, _| {
                let shown = scroll.try_position().is_ok_and(|at| {
                    if above {
                        at.pixels() > 0
                    } else {
                        at.pixels() < at.max_scroll_extent()
                    }
                });
                Text::line(if shown { mark } else { "" })
                    .style(style.clone())
                    .into()
            })
            .into(),
        ),
    )
    .into()
}

/// The cursor row's cell filled edge to edge in the cursor style (the oracle
/// reverses the whole row, blanks included).
fn cursor_fill(on: bool, style: &Style, cell: AnyWidget) -> AnyWidget {
    if on {
        BoxWidget::new().style(style.clone()).child(cell).into()
    } else {
        cell
    }
}

/// A row's cell under a tap: the first tap of a row moves the cursor to it
/// (`GestureDetector::on_tap`), a tap on the row the cursor is on accepts it,
/// so a double tap (two taps) selects and accepts.
#[derive(Clone, Debug, PartialEq)]
struct TapRow {
    options: Options,
    index: usize,
    child: AnyWidget,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("cursor", &self.cursor())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tap {
    On,
}

struct TapRowState;

impl StatefulWidget for TapRow {
    type State = TapRowState;

    fn create_state(&self) -> TapRowState {
        TapRowState
    }
}

impl_widget!(stateful eq TapRow);

impl State for TapRowState {
    type Widget = TapRow;
    type Msg = Tap;

    fn update(&mut self, Tap::On: Tap, w: &TapRow, cx: &mut Cx<'_, Self>) -> Rebuild {
        let options = &w.options;
        if options.cursor() == w.index {
            if let Some(accept) = &options.accept {
                cx.emit(accept, w.index);
            }
            return Rebuild::No;
        }
        options.set(w.index);
        if let Some(moved) = &options.moved {
            cx.emit(moved, w.index);
        }
        Rebuild::No
    }

    fn build(&self, w: &TapRow, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tap: Handler<PointerEvent> = cx.map(|_: PointerEvent| Tap::On);
        GestureDetector::new()
            .behavior(HitTestBehavior::Opaque)
            .on_tap(tap)
            .child(w.child.clone())
            .into()
    }
}
