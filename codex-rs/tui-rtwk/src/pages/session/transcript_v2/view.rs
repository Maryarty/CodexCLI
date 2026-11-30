//! `Transcript`: the thread's rows over the page. Fullscreen it is a SelectionArea over a
//! reverse ListView with the pinned prompt over it; inline, the settled rows go to the terminal's
//! history (`Static`) and the live rows stay in the region.
//!
//! Three widgets, each rebuilt by what it depends on and by nothing else:
//! - [`Transcript`] plans the rows ([`Plan`]) when the thread's layout, a tool call or the
//!   settings change, never on a streamed delta;
//! - [`Rows`] (the list) and [`Inline`] (the scrollback) take the plan; `Rows` also follows every
//!   thread change, so the list's `item_text` reads the text as it is now;
//! - each row ([`RowView`]) selects its own items.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode, Static};
use rtwk::gestures::SelectionArea;
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize, Stack, StackFit};
use rtwk::provider::{Provider, read, select, watch};
use rtwk::scroll::{ItemText, ListView};
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::ThreadModel;

use super::modes::TranscriptModes;
use super::plan::{Opts, Plan, Row};
use super::prompt_header::PromptHeader;
use super::rows::{Reading, RowView, text_of};
use crate::pages::session::cells;
use crate::pages::session::{blossom, strings as chat_strings};
use crate::widgets::thread_ui::ThreadUi;

#[derive(Clone)]
pub struct Transcript {
    pub ui: Rc<ThreadUi>,
    /// The startup draft in inline mode: the list fits its rows.
    pub inline_draft: bool,
    /// The welcome blossom may show over an empty chat.
    pub blossom: bool,
    /// The detailed transcript (Ctrl+T): the detailed-only items show, nothing folds.
    pub detailed: bool,
}

impl PartialEq for Transcript {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.inline_draft == other.inline_draft
            && self.blossom == other.blossom
            && self.detailed == other.detailed
    }
}

impl_widget!(stateless eq Transcript);

impl StatelessWidget for Transcript {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let modes = read::<TranscriptModes, _>(cx);
        let fold = Provider::<TuiSettings>::maybe_of(cx, true)
            .is_some_and(|_| select::<TuiSettings, bool, _>(cx, |s| s.collapse_turn_details));
        // what a plan reads: the layout, the tool calls (a lone finished search stays a row),
        // whether the history begins at its first turn
        let _plan_key = select::<ThreadModel, (u64, u64, u64, bool), _>(cx, |t| {
            let tr = t.transcript();
            (
                tr.reset_revision(),
                tr.layout_revision(),
                tr.activity_revision(),
                t.history_state() == codex_tui_core::threads::HistoryState::Complete,
            )
        });
        let thread = read::<ThreadModel, _>(cx);
        let plan = Rc::new(Plan::of(
            thread.transcript(),
            Opts::of(&thread, fold, self.detailed),
        ));
        let inline = AppBinding::maybe_of(cx).is_some_and(|b| b.mode() == ScreenMode::Inline);
        if inline && !self.inline_draft {
            return Inline {
                plan,
                open: modes.open.clone(),
                detailed: self.detailed,
            }
            .into();
        }
        let rows = Rows {
            plan: plan.clone(),
            ui: self.ui.clone(),
            shrink: self.inline_draft,
            detailed: self.detailed,
        };
        let mut stack = Stack::new()
            .fit(StackFit::Passthrough)
            .child(SelectionArea::new(rows).controller(modes.area.clone()))
            .child(PromptHeader {
                plan,
                ui: self.ui.clone(),
                detailed: self.detailed,
            });
        if self.blossom && blossom::startup_only(thread.transcript()) {
            stack = stack.child(blossom::welcome());
        }
        stack.into()
    }
}

/// The list: SelectionArea's child, a reverse ListView with one `RowView` per row of the plan.
#[derive(Clone)]
struct Rows {
    plan: Rc<Plan>,
    ui: Rc<ThreadUi>,
    shrink: bool,
    detailed: bool,
}

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.plan, &other.plan)
            && Rc::ptr_eq(&self.ui, &other.ui)
            && self.shrink == other.shrink
            && self.detailed == other.detailed
    }
}

impl_widget!(stateless eq Rows);

impl StatelessWidget for Rows {
    /// The list is asked its keys by `plan.position` (a map, not a scan) and the text of an item
    /// of the thread as it is now: this widget follows the thread, the rows below it do not
    /// rebuild (equal `RowView`s), and the list makes its text index again from the bottom up.
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let modes = read::<TranscriptModes, _>(cx);
        let thread = watch::<ThreadModel, _>(cx);
        let reading = Reading {
            cells: cells::strings::of(cx),
            chat: chat_strings::of(cx),
            detailed: self.detailed,
            clock: select::<ScreenStates, _, _>(cx, |s| s.cells.clock),
            cwd: None,
            open: modes.open.clone(),
        };
        let count = self.plan.rows.len();
        // item 0 is the newest row, at the bottom
        let newest_first = move |i: usize| count - 1 - i;
        let (plan, open, detailed) = (self.plan.clone(), modes.open.clone(), self.detailed);
        let (found, texts) = (self.plan.clone(), self.plan.clone());
        ListView::builder(count, move |i| {
            let row = plan.rows[newest_first(i)].clone();
            let key = row.key();
            AnyWidget::from(RowView {
                row,
                open: open.clone(),
                detailed,
            })
            .with_key(key)
        })
        .reverse(true)
        .shrink_wrap(self.shrink)
        .controller(self.ui.follow.scroll())
        .find_item_index_callback(move |key| found.position(key).map(newest_first))
        .item_text(move |i, sink| {
            let text = text_of(&thread, &texts.rows[newest_first(i)], &reading);
            sink.give(ItemText::new(&text))
        })
        .into()
    }
}

/// The inline transcript: the settled rows are written to the terminal's history once (they take
/// no room in the region), the rows still changing stay in it.
#[derive(Clone)]
struct Inline {
    plan: Rc<Plan>,
    open: super::modes::OpenSet,
    detailed: bool,
}

impl PartialEq for Inline {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.plan, &other.plan)
            && Rc::ptr_eq(&self.open, &other.open)
            && self.detailed == other.detailed
    }
}

impl_widget!(stateless eq Inline);

impl StatelessWidget for Inline {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let plan = self.plan.clone();
        let settled = select::<ThreadModel, usize, _>(cx, move |t| plan.settled(t.transcript()));
        let (open, detailed) = (self.open.clone(), self.detailed);
        let view = move |row: &Row| RowView {
            row: row.clone(),
            open: open.clone(),
            detailed,
        };
        let done: Rc<[Row]> = self.plan.rows[..settled].into();
        let live = self.plan.rows[settled..].iter().fold(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch),
            |column, row| column.child(AnyWidget::from(view(row)).with_key(row.key())),
        );
        let committed = view.clone();
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Static::new(done, move |_, row: &Row| committed(row).into()))
            .child(live)
            .into()
    }
}
