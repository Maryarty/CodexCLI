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
use rtwk::foundation::ValueNotifier;
use rtwk::graphics::GraphicsScope;
use rtwk::layout::{
    Align, Alignment, BoxConstraints, Column, CrossAxisAlignment, MainAxisSize, SizedBox, UNBOUNDED,
};
use rtwk::provider::{Provider, read, select};
use rtwk::render::{
    Change, ChildModel, IntrinsicCx, LayoutCx, PaintCx, RenderError, RenderObject, RenderTree, Size,
};
use rtwk::scroll::{ScrollController, SingleChildScrollView};
use rtwk::style::Theme;
use rtwk::text::segmenter_of;
use rtwk::{
    AnyWidget, Children, Cx, Key, LayoutBuilder, RenderObjectWidget, State, StatefulWidget,
    WidgetTree, impl_widget,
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

    fn advance(&self, row: Key) {
        self.0.set_value(Some(row));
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

/// Where the history was when this transcript came, and how far it has advanced: what it writes
/// goes after `base`, tracked in lifecycle hooks so `build` stays pure.
pub struct InlineState {
    base: Option<Key>,
    cut: usize,
    reading: Vec<(usize, ArtifactInterest)>,
    /// The live rows are a window on the end of what is still changing: a long one shows its tail.
    scroll: ScrollController,
}

impl StatefulWidget for Inline {
    type State = InlineState;

    fn create_state(&self) -> InlineState {
        InlineState {
            base: self.presented.last(),
            cut: 0,
            reading: Vec::new(),
            scroll: ScrollController::with(0, true),
        }
    }
}

impl InlineState {
    /// Computes the committed horizon and pending artifact reads from the current providers and
    /// advances `w.presented` outside `build`.
    fn sync(&mut self, w: &Inline, cx: &mut Cx<'_, Self>) {
        let sent = through(&w.plan, w.presented.last().as_ref());
        let raw = read::<ScreenStates, _>(cx).chat.raw_output;
        let graphics = GraphicsScope::of(cx);
        let (final_, reading) = {
            let thread = read::<ThreadModel, _>(cx);
            let end = final_rows(&w.plan, &thread);
            (end, reads(&w.plan, &thread, sent..end, raw, graphics))
        };
        let ready = {
            let features = read::<FeatureStates, _>(cx);
            reading
                .iter()
                .find(|(_, interest)| artifact_pending(&features, interest))
                .map_or(final_, |(row, _)| *row)
        };
        let cut = ready.max(sent);
        self.cut = cut;
        self.reading = reading;
        if cut > sent
            && let Some(last) = w.plan.rows.get(cut - 1)
        {
            w.presented.advance(last.key());
        }
    }
}

impl State for InlineState {
    type Widget = Inline;
    type Msg = ();

    fn did_change_dependencies(&mut self, w: &Inline, cx: &mut Cx<'_, Self>) {
        self.sync(w, cx);
    }

    fn did_update_widget(&mut self, old: &Inline, w: &Inline, cx: &mut Cx<'_, Self>) {
        if old.presented != w.presented {
            self.base = w.presented.last();
        }
        self.sync(w, cx);
    }

    fn build(&self, w: &Inline, cx: &mut Cx<'_, Self>) -> AnyWidget {
        // Register narrow dependencies so changes wake `did_change_dependencies` and advance the
        // horizon before the next build.
        let sent = through(&w.plan, w.presented.last().as_ref());
        let raw = select::<ScreenStates, bool, _>(cx, |s| s.chat.raw_output);
        let graphics = GraphicsScope::of(cx);
        let (final_, reading) = {
            let plan = w.plan.clone();
            select::<ThreadModel, (usize, Vec<(usize, ArtifactInterest)>), _>(cx, move |thread| {
                let end = final_rows(&plan, thread);
                (end, reads(&plan, thread, sent..end, raw, graphics))
            })
        };
        let waiting = reading;
        let _ready = select::<FeatureStates, usize, _>(cx, move |features| {
            waiting
                .iter()
                .find(|(_, interest)| artifact_pending(features, interest))
                .map_or(final_, |(row, _)| *row)
        });

        let segmenter = segmenter_of(cx);
        let plan = w.plan.clone();
        let open = w.open.clone();
        let scroll = self.scroll.clone();
        let cut = self.cut.min(plan.rows.len());
        let first = through(&plan, self.base.as_ref()).min(cut);
        let history: Rc<[Row]> = plan.rows[first..cut].into();
        let watches: Rc<[(Key, ArtifactInterest)]> = self
            .reading
            .iter()
            .filter_map(|(row, interest)| {
                plan.rows
                    .get(*row)
                    .map(|r| (r.key(), interest.clone()))
            })
            .collect();
        LayoutBuilder::new(move |_, bounds| {
            let room = Room {
                width: bounds.max_width,
                segmenter,
            };
            let open_row = open.clone();
            let view = move |row: &Row| RowView {
                row: row.clone(),
                open: open_row.clone(),
                detailed: false,
                room: Some(room),
            };
            let committed = view.clone();
            let live = plan.rows[cut..].iter().fold(
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch),
                |column, row| column.child(AnyWidget::from(view(row)).with_key(row.key())),
            );
            let live = SingleChildScrollView::new(live).controller(scroll.clone());
            // A row stays watched until it is committed: its artifact's snapshot goes with it.
            let column = watches.iter().fold(
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .child(Static::new(history.clone(), move |_, row: &Row| {
                        committed(row).into()
                    }))
                    .child(live),
                |column, (key, interest)| {
                    let watch = Interest::new(interest.clone(), SizedBox::shrink());
                    column.child(AnyWidget::from(watch).with_key(key.clone()))
                },
            );
            // Provide `Room` so cells and image previews skip `LayoutBuilder` during inline commit.
            Provider::value(room).child(column).into()
        })
        .into()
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

/// `rtwk::app::inline::branch_height` queries `max_intrinsic_height` on a `Static` branch before
/// `perform_layout`, while `rtwk-rich`'s `MarkdownView` wraps tables, containers and display math
/// in internal `LayoutBuilder`s whose `max_intrinsic_height` is 0. Lay out `child` at the
/// requested width (forwarding the live `ScreenStates`, `TuiSettings`, `FeatureStates`, `Room`
/// and `GraphicsScope` providers) so inline commit reserves its true height without overflow.
pub(super) fn measure_for_inline<S: 'static>(cx: &mut Cx<'_, S>, child: AnyWidget) -> AnyWidget {
    let screens = Provider::<ScreenStates>::maybe_of(cx, false)
        .unwrap_or_else(|| Rc::new(ScreenStates::default()));
    let settings = Provider::<TuiSettings>::maybe_of(cx, false)
        .map_or_else(TuiSettings::default, |settings| *settings);
    let features = Provider::<FeatureStates>::maybe_of(cx, false)
        .unwrap_or_else(|| Rc::new(FeatureStates::default()));
    let inner = match Provider::<Room>::maybe_of(cx, false) {
        Some(room) => Provider::value(*room).child(child.clone()).into(),
        None => child.clone(),
    };
    let measure = Theme::new(
        Theme::of(cx),
        Provider::value(settings).child(
            Provider::value_shared(features).child(Provider::value_shared(screens).child(inner)),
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
