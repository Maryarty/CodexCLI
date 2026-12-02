//! The disclosures of the list as tiles: a fold of rows behind a header (`FoldTile`, an
//! `ExpansionTile`), and a cell with a control (`DisclosureTile`, around the cell). Each owns a
//! `FocusNode` that F4 walks (`activity.rs`) and tells the controller it exists; the tile's own
//! keys (Enter, Space, `←`, `→`) and a tap write the open set.
//!
//! The open set (`TranscriptModes::open`) is the one truth of what is open. The tile's controller
//! follows it (one way: a set that changes sets the controller); a tap or a key flips the
//! controller itself (`ExpansionTile` does that), so the tile reports the new value to the set
//! through `on_expansion_changed`, and the set's answer is the value the controller already has:
//! `set_expanded` of the same value is a no-op, the pair does not loop. Whether the tile is in
//! focus is the node's: the header style listens to it, no flag is kept.

use std::rc::Rc;
use std::time::Duration;

use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, ListenableBuilder, Listening};
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, ExpansionController, ExpansionTile, MainAxisSize,
    Padding,
};
use rtwk::provider::{read, select};
use rtwk::style::{Attrs, Theme};
use rtwk::text::{Text, TextOverflow};
use rtwk::{
    AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget, Str,
    impl_widget,
};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{ItemKey, ThreadModel};

use super::activity::{ActivityController, walk_keys};
use super::calls;
use super::modes::{OpenSet, Opened, TranscriptModes};
use super::plan::{FoldKind, Row};
use super::rows::RowView;
use crate::app::theme::Tokens;
use crate::pages::session::cells::separator::Viewer;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::text::Room;
use crate::pages::session::cells::{self, disclosure, separator};

#[derive(Clone)]
pub struct FoldTile {
    pub kind: FoldKind,
    pub head: ItemKey,
    pub end: Option<usize>,
    pub rows: Rc<Vec<Row>>,
    pub open: OpenSet,
    /// Inline, the region's width (`RowView::room`).
    pub room: Option<Room>,
}

impl PartialEq for FoldTile {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.head == other.head
            && self.end == other.end
            && self.rows == other.rows
            && self.room == other.room
            && Rc::ptr_eq(&self.open, &other.open)
    }
}

pub struct FoldState {
    controller: ExpansionController,
    node: FocusNode,
    activity: ActivityController,
    listening: Option<Listening>,
    /// The focus a step gives this tile.
    wanting: Option<Listening>,
}

impl FoldTile {
    fn opened(&self) -> Opened {
        Opened::Fold(self.head.clone())
    }
}

impl StatefulWidget for FoldTile {
    type State = FoldState;

    fn create_state(&self) -> FoldState {
        FoldState {
            controller: ExpansionController::new(self.open.value().contains(&self.opened())),
            node: FocusNode::new(),
            activity: ActivityController::default(),
            listening: None,
            wanting: None,
        }
    }
}

impl_widget!(stateful eq FoldTile);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TileMsg {
    Sync,
}

impl State for FoldState {
    type Widget = FoldTile;
    type Msg = TileMsg;

    fn init_state(&mut self, w: &FoldTile, cx: &mut Cx<'_, Self>) {
        let modes = read::<TranscriptModes, _>(cx);
        self.activity = modes.activity.clone();
        self.listening = Some(Listening::new(cx, w.open.clone(), TileMsg::Sync));
        self.wanting = Some(Listening::new(
            cx,
            self.activity.wanted_changes(),
            TileMsg::Sync,
        ));
        let tx = cx.channel_with(|this: &mut Self, w: &FoldTile, (), _| {
            // When `collapse_turn_details` folds previously uncollapsed cells into this tile,
            // `ListView` may still hold those cell elements in its `kept` cache with their
            // `FocusNode`s attached to `activity.group`. Detach any hidden member cells so F4
            // focuses this fold instead of an offscreen ghost cell.
            for row in w.rows.iter() {
                for at in row.items() {
                    this.activity.detach_what(&Opened::Cell(at.key.clone()));
                }
            }
            this.activity.attach(w.opened(), this.node.clone());
            this.activity.take_wanted(&w.opened(), &this.node);
            Rebuild::No
        });
        let _ = tx.send(());
    }

    fn dispose(&mut self) {
        for listening in [self.listening.take(), self.wanting.take()]
            .into_iter()
            .flatten()
        {
            listening.cancel();
        }
        self.activity.detach(&self.node);
        self.node.dispose();
        self.controller.dispose();
    }

    /// The open set changed: the controller follows it. A step that landed here takes the focus.
    fn update(&mut self, msg: TileMsg, w: &FoldTile, _: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            TileMsg::Sync => {
                for listening in [&self.listening, &self.wanting].into_iter().flatten() {
                    listening.handled();
                }
                self.activity.take_wanted(&w.opened(), &self.node);
                self.controller
                    .set_expanded(w.open.value().contains(&w.opened()));
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &FoldTile, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let cells = cells::strings::of(cx);
        let clock = select::<ScreenStates, Viewer, _>(cx, Viewer::of);
        let (kind, head, end, rows) = (w.kind, w.head.clone(), w.end, w.rows.clone());
        let title = select::<ThreadModel, String, _>(cx, move |t| {
            label_of(t, kind, &head, end, &rows, cells, clock)
        });
        let body: AnyWidget = match w.kind {
            FoldKind::Details => w
                .rows
                .iter()
                .fold(
                    Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch),
                    |column, row| {
                        column.child(RowView {
                            row: row.clone(),
                            open: w.open.clone(),
                            detailed: false,
                            room: w.room,
                        })
                    },
                )
                .into(),
            // an open run lists what its calls are called, one line each — unless Find is
            // temporarily revealing one matched member inside the run.
            FoldKind::Calls => {
                let rows = w.rows.clone();
                let calls = select::<ThreadModel, Vec<String>, _>(cx, move |t| {
                    calls::labels(t.transcript(), &rows, cells)
                });
                let modes = read::<TranscriptModes, _>(cx);
                let find_member = modes.find.disclosed_member.clone();
                let head = w.head.clone();
                let hidden = w.rows.clone();
                let open = w.open.clone();
                let room = w.room;
                ListenableBuilder::new(find_member.clone(), move |_, _| {
                    if let Some(member_key) = find_member.with(|m| m.get(&head).cloned())
                        && let Some(member_row) = hidden
                            .iter()
                            .find(|r| r.items().first().is_some_and(|a| a.key == member_key))
                    {
                        let mut member = member_row.clone();
                        if let Row::Cell { first, .. } = &mut member {
                            *first = true;
                        }
                        return RowView {
                            row: member,
                            open: open.clone(),
                            detailed: false,
                            room,
                        }
                        .into();
                    }
                    calls
                        .iter()
                        .fold(
                            Column::new()
                                .main_axis_size(MainAxisSize::Min)
                                .cross_axis_alignment(CrossAxisAlignment::Stretch),
                            |column, call| {
                                column.child(
                                    Text::new(call.replace(char::is_control, " "))
                                        .max_lines(Some(1))
                                        .overflow(TextOverflow::Ellipsis),
                                )
                            },
                        )
                        .into()
                })
                .into()
            }
        };
        // a run whose last call is a search shows the search's mark while it is closed
        let fold_strings = super::strings::of(cx);
        let search = w.kind == FoldKind::Calls
            && select::<ThreadModel, bool, _>(cx, {
                let rows = w.rows.clone();
                move |t| {
                    calls::labels(t.transcript(), &rows, cells)
                        .last()
                        .is_some_and(|call| call.starts_with(fold_strings.search_prefix))
                }
            });
        let modes = read::<TranscriptModes, _>(cx).as_ref().clone();
        let what = w.opened();
        let changed: Handler<bool> = cx.callback(move |_, on: bool| {
            if modes.open.value().contains(&what) != on {
                modes.set_manual(what.clone(), on);
            }
        });
        // in focus the header, arrow and words, is the accent in bold (oracle `render_disclosure`)
        let (node, accent) = (
            self.node.clone(),
            Tokens::of(cx).accent().attrs(Attrs::BOLD),
        );
        let (controller, room, kind) = (self.controller.clone(), w.room, w.kind);
        let tile_listen = Rc::new(node.clone());
        let make = move |width: i32| -> AnyWidget {
            let (title, body) = (title.clone(), body.clone());
            let (controller, node, accent) = (controller.clone(), node.clone(), accent.clone());
            let changed = changed.clone();
            ListenableBuilder::new(tile_listen.clone(), move |_, _| {
                let (title, body) = (title.clone(), body.clone());
                let (controller, node, accent) =
                    (controller.clone(), node.clone(), accent.clone());
                let changed = changed.clone();
                // the calls' control stands a quarter of the width in, at most four columns; an
                // open run's lines are six columns in, a prompt's fold is under a blank row
                let (left, top) = match kind {
                    FoldKind::Calls => ((width / 4).min(4), 0),
                    FoldKind::Details => (0, 1),
                };
                // the header is one row, cut at the edge
                let header = Text::new(title)
                    .max_lines(Some(1))
                    .overflow(TextOverflow::Clip);
                let tile = ExpansionTile::new(header, body)
                    .controller(controller)
                    .focus_node(node.clone())
                    .duration(Duration::ZERO)
                    .indent(match kind {
                        FoldKind::Calls => CALL_INDENT - left,
                        FoldKind::Details => 2,
                    })
                    .on_expansion_changed(changed);
                let tile: AnyWidget = if node.has_primary_focus() {
                    tile.header_style(accent).into()
                } else {
                    tile.into()
                };
                Padding::new(EdgeInsets::only(left, top, 0, 0), tile).into()
            })
            .into()
        };
        let tile: AnyWidget = match (kind, room) {
            (FoldKind::Details, _) => make(0),
            (FoldKind::Calls, Some(r)) => make(r.width),
            (FoldKind::Calls, None) => {
                LayoutBuilder::new(move |_, bounds| make(bounds.max_width)).into()
            }
        };
        let tile: AnyWidget = if search {
            SearchMark { child: tile }.into()
        } else {
            tile
        };
        walk_keys(cx, tile)
    }
}

/// The columns an open run's lines are indented by (oracle: six spaces).
const CALL_INDENT: i32 = 6;

/// The closed mark of a run whose last call is a search: the search's own glyph (oracle `arrow`).
/// The tile draws the theme's `collapsed` mark; the theme under this widget says another.
#[derive(Clone, PartialEq)]
struct SearchMark {
    child: AnyWidget,
}

impl_widget!(stateless eq SearchMark);

impl StatelessWidget for SearchMark {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let mut data = (*Theme::of(cx)).clone();
        data.glyphs.collapsed = Str::Static(super::strings::of(cx).fold_search);
        Theme::new(data, self.child.clone()).into()
    }
}

/// A cell that may draw a disclosure control, with the node that control takes the focus by.
/// The tile gives the cell its answers (`disclosure::tile_with`): open while the open set holds
/// it, in focus while its node is, and its control (a tap, Enter, Space, `←`, `→`) writes the set.
/// A cell that draws no control never mounts the node, so F4 does not stop on it.
#[derive(Clone)]
pub struct DisclosureTile {
    pub key: ItemKey,
    pub open: OpenSet,
    pub cell: AnyWidget,
}

impl PartialEq for DisclosureTile {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && Rc::ptr_eq(&self.open, &other.open) && self.cell == other.cell
    }
}

pub struct DisclosureState {
    node: FocusNode,
    activity: ActivityController,
    /// The focus a step gives this tile.
    wanting: Option<Listening>,
}

impl StatefulWidget for DisclosureTile {
    type State = DisclosureState;

    fn create_state(&self) -> DisclosureState {
        DisclosureState {
            node: FocusNode::new(),
            activity: ActivityController::default(),
            wanting: None,
        }
    }
}

impl_widget!(stateful eq DisclosureTile);

impl State for DisclosureState {
    type Widget = DisclosureTile;
    type Msg = TileMsg;

    fn init_state(&mut self, _: &DisclosureTile, cx: &mut Cx<'_, Self>) {
        self.activity = read::<TranscriptModes, _>(cx).activity.clone();
        self.wanting = Some(Listening::new(
            cx,
            self.activity.wanted_changes(),
            TileMsg::Sync,
        ));
        let tx = cx.channel_with(|this: &mut Self, w: &DisclosureTile, (), _| {
            let what = Opened::Cell(w.key.clone());
            this.activity.attach(what.clone(), this.node.clone());
            this.activity.take_wanted(&what, &this.node);
            Rebuild::No
        });
        let _ = tx.send(());
    }

    fn dispose(&mut self) {
        if let Some(wanting) = self.wanting.take() {
            wanting.cancel();
        }
        self.activity.detach(&self.node);
        self.node.dispose();
    }

    fn update(&mut self, msg: TileMsg, w: &DisclosureTile, _: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            TileMsg::Sync => {
                if let Some(wanting) = &self.wanting {
                    wanting.handled();
                }
                self.activity
                    .take_wanted(&Opened::Cell(w.key.clone()), &self.node);
            }
        }
        Rebuild::No
    }

    /// Only this cell builds again when the open set or its focus changes.
    fn build(&self, w: &DisclosureTile, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let changes = <dyn Listenable>::merge([
            Some(w.open.clone() as Rc<dyn Listenable>),
            Some(Rc::new(self.node.clone()) as Rc<dyn Listenable>),
        ]);
        let modes = read::<TranscriptModes, _>(cx).as_ref().clone();
        let what = Opened::Cell(w.key.clone());
        let tap: Handler<()> = cx.callback_with(move |_, (), _| {
            modes.toggle_manual(what.clone());
            Rebuild::No
        });
        let (w, node) = (w.clone(), self.node.clone());
        let tile = ListenableBuilder::new(Rc::new(changes), move |_, _| {
            let what = Opened::Cell(w.key.clone());
            let open = w.open.value().contains(&what);
            disclosure::tile_with(
                w.key.clone(),
                open,
                node.has_primary_focus(),
                node.clone(),
                tap.clone(),
                w.cell.clone(),
            )
        });
        walk_keys(cx, tile.into())
    }
}

/// The header of a fold as the thread says it now: how long the turn worked, or how many messages
/// and calls it holds (details); what the run of calls did (calls). It follows the thread, not the
/// plan: a running call changes its words while the rows stay. The row's `item_text` is the same.
pub fn label_of(
    t: &ThreadModel,
    kind: FoldKind,
    head: &ItemKey,
    end: Option<usize>,
    rows: &[Row],
    cells: &Strings,
    viewer: Viewer,
) -> String {
    match kind {
        FoldKind::Calls => calls::label(t.transcript(), rows, cells),
        FoldKind::Details => {
            let facts = viewer.facts(t.screen_slots().cells.metrics(&head.turn));
            end.and_then(|end| t.transcript().timing_after(end))
                .and_then(|timing| separator::label(timing, facts, cells))
                .unwrap_or_else(|| previous(rows.iter().map(|row| row.items().len()).sum(), cells))
        }
    }
}

/// `3 previous messages` (oracle `TURN_DETAILS_PREVIOUS_MESSAGES`), `1 previous message`.
fn previous(count: usize, cells: &Strings) -> String {
    use crate::oracle_strings::transcript::TURN_DETAILS_PREVIOUS_MESSAGES as MANY;
    let template = if count == 1 {
        cells.previous_message
    } else {
        MANY
    };
    template.replace("{count}", &count.to_string())
}
