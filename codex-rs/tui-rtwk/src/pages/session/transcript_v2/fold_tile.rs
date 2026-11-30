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

use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, ListenableBuilder, Listening};
use rtwk::layout::{Column, CrossAxisAlignment, ExpansionController, ExpansionTile, MainAxisSize};
use rtwk::provider::{read, select};
use rtwk::style::Attrs;
use rtwk::text::Text;
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::cells::ViewerClock;
use codex_tui_core::threads::{ItemKey, ThreadModel};

use super::activity::{ActivityController, walk_keys};
use super::calls;
use super::modes::{OpenSet, Opened, TranscriptModes, toggle};
use super::plan::{FoldKind, Row};
use super::rows::RowView;
use crate::app::theme::Tokens;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::{self, disclosure, separator};

#[derive(Clone)]
pub struct FoldTile {
    pub kind: FoldKind,
    pub head: ItemKey,
    pub end: Option<usize>,
    pub rows: Rc<Vec<Row>>,
    pub open: OpenSet,
}

impl PartialEq for FoldTile {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.head == other.head
            && self.end == other.end
            && self.rows == other.rows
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

impl State for FoldState {
    type Widget = FoldTile;
    type Msg = ();

    fn init_state(&mut self, w: &FoldTile, cx: &mut Cx<'_, Self>) {
        self.activity = read::<TranscriptModes, _>(cx).activity.clone();
        self.listening = Some(Listening::new(cx, w.open.clone(), ()));
        self.wanting = Some(Listening::new(cx, self.activity.wanted_changes(), ()));
        // a step that landed here before the tile was built tells it: the focus comes in `update`
        self.activity.attach(w.opened(), self.node.clone());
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
    fn update(&mut self, _: (), w: &FoldTile, _: &mut Cx<'_, Self>) -> Rebuild {
        for listening in [&self.listening, &self.wanting].into_iter().flatten() {
            listening.handled();
        }
        self.activity.take_wanted(&w.opened(), &self.node);
        self.controller
            .set_expanded(w.open.value().contains(&w.opened()));
        Rebuild::No
    }

    fn build(&self, w: &FoldTile, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let cells = cells::strings::of(cx);
        let clock = select::<ScreenStates, ViewerClock, _>(cx, |s| s.cells.clock);
        let (kind, head, end, rows) = (w.kind, w.head.clone(), w.end, w.rows.clone());
        let title = select::<ThreadModel, String, _>(cx, move |t| {
            label_of(t, kind, &head, end, &rows, cells, clock)
        });
        let body = w.rows.iter().fold(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch),
            |column, row| {
                column.child(RowView {
                    row: row.clone(),
                    open: w.open.clone(),
                    detailed: false,
                })
            },
        );
        let (open, what) = (w.open.clone(), w.opened());
        let changed: Handler<bool> = cx.callback(move |_, on: bool| {
            if open.value().contains(&what) != on {
                toggle(&open, what.clone());
            }
        });
        // in focus the header is the accent in bold (oracle `render_disclosure`)
        let (node, accent) = (
            self.node.clone(),
            Tokens::of(cx).accent().attrs(Attrs::BOLD),
        );
        let header = ListenableBuilder::new(Rc::new(node.clone()), move |_, _| {
            let text = Text::new(title.clone());
            if node.has_primary_focus() {
                text.style(accent.clone()).into()
            } else {
                text.into()
            }
        });
        let tile = ExpansionTile::new(header, body)
            .controller(self.controller.clone())
            .focus_node(self.node.clone())
            .on_expansion_changed(changed);
        walk_keys(cx, tile.into())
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
    type Msg = ();

    fn init_state(&mut self, w: &DisclosureTile, cx: &mut Cx<'_, Self>) {
        self.activity = read::<TranscriptModes, _>(cx).activity.clone();
        self.wanting = Some(Listening::new(cx, self.activity.wanted_changes(), ()));
        // a step that landed here before the cell was built tells it: the focus comes in `update`
        self.activity
            .attach(Opened::Cell(w.key.clone()), self.node.clone());
    }

    fn dispose(&mut self) {
        if let Some(wanting) = self.wanting.take() {
            wanting.cancel();
        }
        self.activity.detach(&self.node);
        self.node.dispose();
    }

    fn update(&mut self, _: (), w: &DisclosureTile, _: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(wanting) = &self.wanting {
            wanting.handled();
        }
        self.activity
            .take_wanted(&Opened::Cell(w.key.clone()), &self.node);
        Rebuild::No
    }

    /// Only this cell builds again when the open set or its focus changes.
    fn build(&self, w: &DisclosureTile, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let changes = <dyn Listenable>::merge([
            Some(w.open.clone() as Rc<dyn Listenable>),
            Some(Rc::new(self.node.clone()) as Rc<dyn Listenable>),
        ]);
        let (w, node) = (w.clone(), self.node.clone());
        let tile = ListenableBuilder::new(Rc::new(changes), move |_, _| {
            let what = Opened::Cell(w.key.clone());
            let open = w.open.value().contains(&what);
            let set = w.open.clone();
            let tap = Rc::new(move || toggle(&set, what.clone()));
            disclosure::tile_with(
                w.key.clone(),
                open,
                node.has_primary_focus(),
                node.clone(),
                tap,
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
    clock: ViewerClock,
) -> String {
    match kind {
        FoldKind::Calls => calls::label(t.transcript(), rows, cells),
        FoldKind::Details => {
            let facts = separator::Facts {
                today: None,
                clock,
                metrics: t.screen_slots().cells.metrics(&head.turn),
            };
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
