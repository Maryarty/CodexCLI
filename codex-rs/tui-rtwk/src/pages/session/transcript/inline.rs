//! The inline transcript: the rows nothing more will happen to are written to the terminal's
//! history once (`Static`, which takes no room in the region); the rows still changing stay in
//! the region. A row is final when its turn is over, when no artifact it shows is still being
//! read, and when it is no part of a heading with nothing under it.
//!
//! The history is append-only and outlives this widget (the reader of Ctrl+T takes the region,
//! another thread may, and this one comes back): [`Presented`], the thread's, holds the last row
//! written, so a transcript that comes back goes on after it. The rows put to the history are
//! built once, at the width the region has (`RowView::room`): the terminal cannot ask a
//! `LayoutBuilder` for it at their first layout.

use std::ops::Range;
use std::rc::Rc;

use rtwk::binding::Static;
use rtwk::foundation::{ListenableBuilder, ValueNotifier};
use rtwk::graphics::GraphicsScope;
use rtwk::layout::{
    Align, Alignment, BoxConstraints, Column, CrossAxisAlignment, MainAxisSize, SizedBox,
    UNBOUNDED,
};
use rtwk::provider::{Provider, select};
use rtwk::render::{
    Change, ChildModel, IntrinsicCx, LayoutCx, PaintCx, RenderError, RenderObject, RenderTree, Size,
};
use rtwk::scroll::{ScrollController, SingleChildScrollView};
use rtwk::style::Theme;
use rtwk::text::segmenter_of;
use rtwk::{
    AnyWidget, Children, Cx, Key, LayoutBuilder, RenderObjectWidget, State, StatefulWidget,
    StatelessWidget, WidgetTree, impl_widget,
};
use rtwk_core::graphics::GraphicsCaps;

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{Item, ItemKey, ThreadModel, TurnState};

use super::modes::OpenSet;
use super::plan::{Plan, Row};
use super::rows::RowView;
use crate::features::{ArtifactInterest, artifact_interest, artifact_pending, artifact_source};
use crate::pages::session::cells::text::Room;
use crate::widgets::interest::Interest;

/// The last row of a thread written to the terminal's history.
#[derive(Clone)]
pub struct Presented(Rc<ValueNotifier<Option<Key>>>);

impl Default for Presented {
    fn default() -> Self {
        Presented(Rc::new(ValueNotifier::new(None)))
    }
}

impl PartialEq for Presented {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Presented {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Presented").field(&self.0.value()).finish()
    }
}

impl Presented {
    fn last(&self) -> Option<Key> {
        self.0.value()
    }
}

/// How many rows of `plan` are at or before `row` (none when it is no row of it).
fn through(plan: &Plan, row: Option<&Key>) -> usize {
    row.and_then(|row| plan.position(row))
        .map_or(0, |at| at + 1)
}

/// The transcript of the thread in the inline region.
#[derive(Clone)]
pub struct Inline {
    pub plan: Rc<Plan>,
    pub open: OpenSet,
    pub presented: Presented,
}

impl PartialEq for Inline {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.plan, &other.plan)
            && Rc::ptr_eq(&self.open, &other.open)
            && self.presented == other.presented
    }
}

impl_widget!(stateful eq Inline);

/// Where the history was when this transcript came: what it writes goes after it.
pub struct InlineState {
    base: Option<Key>,
    /// The live rows are a window on the end of what is still changing: a long one shows its tail.
    scroll: ScrollController,
}

impl StatefulWidget for Inline {
    type State = InlineState;

    fn create_state(&self) -> InlineState {
        InlineState {
            base: self.presented.last(),
            scroll: ScrollController::with(0, true),
        }
    }
}

impl State for InlineState {
    type Widget = Inline;
    type Msg = ();

    fn build(&self, w: &Inline, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let segmenter = segmenter_of(cx);
        let (plan, open, presented, base, scroll) = (
            w.plan.clone(),
            w.open.clone(),
            w.presented.clone(),
            self.base.clone(),
            self.scroll.clone(),
        );
        LayoutBuilder::new(move |_, bounds| {
            Region {
                plan: plan.clone(),
                open: open.clone(),
                presented: presented.clone(),
                base: base.clone(),
                scroll: scroll.clone(),
                room: Room {
                    width: bounds.max_width,
                    segmenter,
                },
            }
            .into()
        })
        .into()
    }
}

#[derive(Clone)]
struct Region {
    plan: Rc<Plan>,
    open: OpenSet,
    presented: Presented,
    base: Option<Key>,
    scroll: ScrollController,
    room: Room,
}

impl PartialEq for Region {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.plan, &other.plan)
            && Rc::ptr_eq(&self.open, &other.open)
            && self.presented == other.presented
            && self.base == other.base
            && self.scroll == other.scroll
            && self.room == other.room
    }
}

impl_widget!(stateless eq Region);

impl StatelessWidget for Region {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let region = self.clone();
        ListenableBuilder::new(self.presented.0.clone(), move |cx, _| region.rows(cx)).into()
    }
}

impl Region {
    fn rows<S: 'static>(&self, cx: &mut Cx<'_, S>) -> AnyWidget {
        let plan = &self.plan;
        // the rows written so far, and how far the thread allows: the rows of finished turns,
        // and of those the artifacts being read, which hold the rows after them back
        let sent = through(plan, self.presented.last().as_ref());
        let raw = select::<ScreenStates, bool, _>(cx, |s| s.chat.raw_output);
        let graphics = GraphicsScope::of(cx);
        let (final_, reading) = {
            let plan = plan.clone();
            select::<ThreadModel, (usize, Vec<(usize, ArtifactInterest)>), _>(cx, move |thread| {
                let end = final_rows(&plan, thread);
                (end, reads(&plan, thread, sent..end, raw, graphics))
            })
        };
        let waiting = reading.clone();
        let ready = select::<FeatureStates, usize, _>(cx, move |features| {
            waiting
                .iter()
                .find(|(_, interest)| artifact_pending(features, interest))
                .map_or(final_, |(row, _)| *row)
        });
        let cut = ready.max(sent);

        let first = through(plan, self.base.as_ref()).min(cut);
        let (open, room, presented) = (self.open.clone(), self.room, self.presented.clone());
        let view = move |row: &Row| RowView {
            row: row.clone(),
            open: open.clone(),
            detailed: false,
            room: Some(room),
        };
        let committed = view.clone();
        let history: Rc<[Row]> = plan.rows[first..cut].into();
        let live = plan.rows[cut..].iter().fold(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch),
            |column, row| column.child(AnyWidget::from(view(row)).with_key(row.key())),
        );
        let live = SingleChildScrollView::new(live).controller(self.scroll.clone());
        // a row stays read until it is written: its artifact's snapshot goes with it
        let column = reading.into_iter().fold(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .child(Static::new(history, move |_, row: &Row| {
                    Written {
                        row: row.key(),
                        presented: presented.clone(),
                        child: committed(row).into(),
                    }
                    .into()
                }))
                .child(live),
            |column, (row, interest)| {
                let watch = Interest::new(interest, SizedBox::shrink());
                column.child(AnyWidget::from(watch).with_key(plan.rows[row].key()))
            },
        );
        column.into()
    }
}

/// A row in the terminal's history says so: the next transcript of the thread goes on after it.
#[derive(Clone, Debug, PartialEq)]
struct Written {
    row: Key,
    presented: Presented,
    child: AnyWidget,
}

impl_widget!(stateful eq Written);

struct WrittenState;

impl StatefulWidget for Written {
    type State = WrittenState;

    fn create_state(&self) -> WrittenState {
        WrittenState
    }
}

impl State for WrittenState {
    type Widget = Written;
    type Msg = ();

    fn init_state(&mut self, w: &Written, _: &mut Cx<'_, Self>) {
        w.presented.0.set_value(Some(w.row.clone()));
    }

    fn build(&self, w: &Written, _: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}

/// How many rows from the first the thread has no more to say of. The heading waits for the
/// first row that goes with it.
fn final_rows(plan: &Plan, thread: &ThreadModel) -> usize {
    let transcript = thread.transcript();
    let end = plan
        .rows
        .iter()
        .take_while(|row| {
            row.items().iter().all(|at| {
                transcript
                    .get(at.index)
                    .filter(|(key, _)| **key == at.key)
                    .is_none_or(|(key, item)| final_item(thread, key, item))
            })
        })
        .count();
    if end == 1 && matches!(plan.rows.first(), Some(Row::Header)) {
        0
    } else {
        end
    }
}

/// Nothing on the item will change: its turn is over, or it is an entry of the client's own
/// that says all it will say (and is no part of a turn still running).
fn final_item(thread: &ThreadModel, key: &ItemKey, item: &Item) -> bool {
    if thread.transcript().is_agent_streaming(key)
        || matches!(
            item,
            Item::Status {
                request: Some(_),
                ..
            }
        )
    {
        return false;
    }
    let running = matches!(thread.turn(), TurnState::Running(running) if running.turn == key.turn);
    thread.turn_finished(&key.turn)
        || matches!(item, Item::VoiceTranscript { .. })
        || (!running
            && matches!(
                item,
                Item::Notice(_)
                    | Item::Note(_)
                    | Item::Status { .. }
                    | Item::StartupWarning(_)
                    | Item::Error { .. }
                    | Item::HighLoad
                    | Item::Decision(_)
                    | Item::Review(_)
                    | Item::Hook(_)
                    | Item::ImageView { .. }
            ))
}

/// The artifacts the rows `rows` show, with the position of the row of each: what the host
/// reads for them before those rows can be written.
fn reads(
    plan: &Plan,
    thread: &ThreadModel,
    rows: Range<usize>,
    raw: bool,
    graphics: Option<GraphicsCaps>,
) -> Vec<(usize, ArtifactInterest)> {
    let transcript = thread.transcript();
    let count = rows.end.saturating_sub(rows.start);
    plan.rows
        .iter()
        .enumerate()
        .skip(rows.start)
        .take(count)
        .flat_map(|(position, row)| {
            row.items().into_iter().filter_map(move |at| {
                let (key, item) = transcript
                    .get(at.index)
                    .filter(|(key, _)| **key == at.key)?;
                let source = artifact_source(thread.id(), key, item)?;
                let preview = matches!(item, Item::Generated(_)) && !raw;
                Some((position, artifact_interest(source, graphics, preview)))
            })
        })
        .collect()
}

/// A committed table or image can contain a `LayoutBuilder`. The inline terminal sink asks the
/// mounted branch for `max_intrinsic_height` before that builder has run; lay out the same cell in
/// a data tree at the requested width so the commit reserves its true height.
pub(super) fn measure_for_inline<S: 'static>(cx: &mut Cx<'_, S>, child: AnyWidget) -> AnyWidget {
    let mut screens = ScreenStates::default();
    screens.cells.link_display = crate::app::theme::Tokens::link_display(cx);
    let settings = Provider::<TuiSettings>::maybe_of(cx, false)
        .map_or_else(TuiSettings::default, |settings| *settings);
    let features = Provider::<FeatureStates>::maybe_of(cx, false)
        .unwrap_or_else(|| Rc::new(FeatureStates::default()));
    let measure = Theme::new(
        Theme::of(cx),
        Provider::value(settings).child(
            Provider::value_shared(features).child(Provider::value(screens).child(child.clone())),
        ),
    );
    let measure = crate::app::run::localized(measure, crate::l10n::lang(cx));
    let measure = match GraphicsScope::of(cx) {
        Some(caps) => GraphicsScope::new(caps, measure).into(),
        None => measure.into(),
    };
    MeasureHistoryRow {
        child,
        measure,
        segmenter: segmenter_of(cx),
    }
    .into()
}

#[derive(Debug)]
struct MeasureHistoryRow {
    child: AnyWidget,
    measure: AnyWidget,
    segmenter: crate::widgets::measure::Measure,
}

impl RenderObjectWidget for MeasureHistoryRow {
    type Object = RenderMeasureHistoryRow;

    fn create_render_object(&self, _: &mut Cx<'_>) -> Self::Object {
        RenderMeasureHistoryRow {
            measure: self.measure.clone(),
            segmenter: self.segmenter,
            measured: None,
        }
    }

    fn update_render_object(&self, cx: &mut Cx<'_>, object: &mut Self::Object) -> Change {
        *object = self.create_render_object(cx);
        Change::Layout
    }

    fn children(&self) -> Children<'_> {
        Children::One(Some(&self.child))
    }
}

impl_widget!(render MeasureHistoryRow);

#[derive(Debug)]
struct RenderMeasureHistoryRow {
    measure: AnyWidget,
    segmenter: crate::widgets::measure::Measure,
    measured: Option<(i32, i32)>,
}

impl RenderObject for RenderMeasureHistoryRow {
    fn child_model(&self) -> ChildModel {
        ChildModel::Single
    }

    fn compute_max_intrinsic_height(&mut self, cx: &mut IntrinsicCx<'_>, width: i32) -> i32 {
        if let Some((measured_width, height)) = self.measured
            && measured_width == width
        {
            return height;
        }
        let mut tree =
            WidgetTree::with_render_tree(RenderTree::for_data_with_segmenter(self.segmenter));
        tree.show(Align::new(
            Alignment::TOP_LEFT,
            SizedBox::new(Some(width), None, Some(self.measure.clone())),
        ));
        let height = if tree.layout(width, UNBOUNDED).is_ok()
            && let Some(root) = tree.render_object_of(tree.root())
            && let Some(row) = tree.render_tree().child(root)
        {
            tree.render_tree().size(row).h
        } else {
            cx.child()
                .map_or(0, |child| cx.max_intrinsic_height(child, width))
        };
        self.measured = Some((width, height));
        height
    }

    fn perform_layout(
        &mut self,
        cx: &mut LayoutCx<'_>,
        constraints: BoxConstraints,
    ) -> Result<Size, RenderError> {
        let Some(child) = cx.child() else {
            return Ok(Size::new(constraints.min_width, constraints.min_height));
        };
        let size = cx.layout_child_sized(child, constraints);
        cx.set_child_offset(child, 0, 0);
        Ok(size)
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_>) -> Result<(), RenderError> {
        if let Some(child) = cx.child() {
            cx.paint_child(child);
        }
        Ok(())
    }
}
