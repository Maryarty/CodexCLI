//! A fold of the list: rows behind a header, as an `ExpansionTile`. The open set
//! (`TranscriptModes::open`) is the truth; the tile's own controller follows it, and a tap on the
//! header writes it. The pair cannot be one-way: `ExpansionTile` flips its controller itself on a
//! tap, so the tile tells the set (`on_expansion_changed`) and the set tells the controller; the
//! second telling is a no-op (`set_expanded` of the same value), so there is no loop.

use std::rc::Rc;

use rtwk::foundation::Listening;
use rtwk::layout::{Column, CrossAxisAlignment, ExpansionController, ExpansionTile, MainAxisSize};
use rtwk::provider::select;
use rtwk::text::Text;
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::cells::ViewerClock;
use codex_tui_core::threads::{ItemKey, ThreadModel};

use super::calls;
use super::modes::{OpenSet, Opened, toggle};
use super::plan::{FoldKind, Row};
use super::rows::RowView;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::{self, separator};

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
    listening: Option<Listening>,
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
            listening: None,
        }
    }
}

impl_widget!(stateful eq FoldTile);

impl State for FoldState {
    type Widget = FoldTile;
    type Msg = ();

    fn init_state(&mut self, w: &FoldTile, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, w.open.clone(), ()));
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.listening.take() {
            listening.cancel();
        }
        self.controller.dispose();
    }

    /// The set changed: the tile follows it.
    fn update(&mut self, _: (), w: &FoldTile, _: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.listening {
            listening.handled();
        }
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
        ExpansionTile::new(Text::new(title), body)
            .controller(self.controller.clone())
            .on_expansion_changed(changed)
            .into()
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
                .unwrap_or_else(|| previous(rows.iter().map(|row| row.items().len()).sum()))
        }
    }
}

/// `3 previous messages` (oracle `TURN_DETAILS_PREVIOUS_MESSAGES`).
fn previous(count: usize) -> String {
    use crate::oracle_strings::transcript::TURN_DETAILS_PREVIOUS_MESSAGES as MANY;
    let text = MANY.replace("{count}", &count.to_string());
    // the oracle's singular is the plural without its `s`
    if count == 1 {
        text.trim_end_matches('s').to_owned()
    } else {
        text
    }
}
