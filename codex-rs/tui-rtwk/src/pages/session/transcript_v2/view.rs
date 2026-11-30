//! `Transcript`: the thread's rows over the page. Fullscreen it is a SelectionArea over a
//! SingleChildScrollView of a lazy-window ListView (oldest row first, the end the scroll
//! controller's) with the pinned prompt over it; inline, the settled rows go to the terminal's
//! history (`Static`) and the live rows stay in the region.
//!
//! The rows are planned once, by [`PlanScope`] above the page; nothing here plans. Each widget is
//! rebuilt by what it depends on and by nothing else:
//! - [`Transcript`] watches the plan (a new one when the layout or a tool call changes), never a
//!   streamed delta;
//! - [`Rows`] keeps the list's closures for the plan and reads the thread through a handle, so a
//!   streamed delta rebuilds the row it changes and not the list;
//! - each row ([`RowView`]) selects its own items.

use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode, Static};
use rtwk::gestures::SelectionArea;
use rtwk::layout::{Align, Alignment, Column, CrossAxisAlignment, MainAxisSize, Stack, StackFit};
use rtwk::provider::{read, select, watch};
use rtwk::scroll::{ListView, SingleChildScrollView};
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::threads::ThreadModel;

use super::modes::{OpenSet, TranscriptModes};
use super::plan::{Plan, Row};
use super::prompt_header::PromptHeader;
use super::rows::{RowView, Seen, region_text};
use crate::pages::session::blossom;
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
        let plan = watch::<Plan, _>(cx);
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
            plan,
            ui: self.ui.clone(),
            open: modes.open.clone(),
            shrink: self.inline_draft,
            detailed: self.detailed,
        };
        let mut stack = Stack::new()
            .fit(StackFit::Passthrough)
            .child(SelectionArea::new(rows).controller(modes.area.clone()))
            .child(PromptHeader {
                detailed: self.detailed,
            });
        // the welcome shows over a chat of nothing but its startup notices: the blossom reads
        // the thread when the plan changes (the first item changes the layout)
        let startup = select::<ThreadModel, bool, _>(cx, |t| blossom::startup_only(t.transcript()));
        if self.blossom && startup {
            stack = stack.child(blossom::welcome());
        }
        stack.into()
    }
}

/// The list: SelectionArea's child, a lazy-window ListView with one `RowView` per row of the plan
/// in a scroll view that keeps to the end. The list is made once per plan (`did_update_widget`);
/// its `region_text` reads the thread through `live`, which `did_change_dependencies` keeps.
#[derive(Clone)]
struct Rows {
    plan: Rc<Plan>,
    ui: Rc<ThreadUi>,
    open: OpenSet,
    shrink: bool,
    detailed: bool,
}

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.plan, &other.plan)
            && Rc::ptr_eq(&self.ui, &other.ui)
            && Rc::ptr_eq(&self.open, &other.open)
            && self.shrink == other.shrink
            && self.detailed == other.detailed
    }
}

impl_widget!(stateless eq Rows);

impl StatelessWidget for Rows {
    /// Follows the thread: the rows below are equal `RowView`s and do not rebuild; only the
    /// list's `region_text` reads the thread as it is now.
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let seen = Seen::of(cx);
        let (plan, open, detailed) = (self.plan.clone(), self.open.clone(), self.detailed);
        let found = self.plan.clone();
        let list = ListView::builder(self.plan.rows.len(), move |i| {
            let row = plan.rows[i].clone();
            let key = row.key();
            AnyWidget::from(RowView {
                row,
                open: open.clone(),
                detailed,
            })
            .with_key(key)
        })
        .lazy_window()
        .find_item_index_callback(move |key| found.position(key))
        .region_text(region_text(seen, &self.plan, &self.open, self.detailed));
        // the thread's controller keeps to the end (`Follow`: `with(0, true)`)
        let scroll = SingleChildScrollView::new(list)
            .controller(self.ui.follow.scroll().as_scroll_controller().clone());
        if self.shrink {
            return scroll.into();
        }
        // a short thread sits at the bottom of the window, a long one fills it
        Align::new(Alignment::BOTTOM_LEFT, scroll).into()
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
