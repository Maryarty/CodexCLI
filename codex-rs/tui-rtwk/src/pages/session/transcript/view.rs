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
use std::time::Duration;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::foundation::{ListenableBuilder, Listening};
use rtwk::layout::{Align, Alignment, Positioned, SizedBox, Stack, StackFit};
use rtwk::provider::{read, select, watch};
use rtwk::scroll::{
    ListView, OverscrollNotification, ScrollBehavior, ScrollConfiguration, ScrollNotification,
    SingleChildScrollView,
};
use rtwk::{
    AnyWidget, Cx, GlobalKey, Key, NotificationListener, Rebuild, State, StatefulWidget,
    StatelessWidget, impl_widget,
};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{HistoryState, ItemKey, ThreadModel};

use super::inline::Inline;
use super::modes::{OpenSet, TranscriptModes};
use super::plan::{Plan, Row, starts_at_top};
use super::prompt_header::PromptHeader;
use super::rows::{RowView, Seen, region_text};
use super::selection::Selectable;
use crate::app::view::Hs;
use crate::pages::session::blossom;
use crate::pages::session::thread_ui::{Parked, Reading, ThreadUi};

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
        // the detailed transcript is the reader's: it takes the region, the history keeps what
        // it has (`inline::Presented`)
        if inline && !self.inline_draft && !self.detailed {
            return Inline {
                plan,
                open: modes.open.clone(),
                presented: self.ui.presented.clone(),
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
        let mut stack = Stack::new().fit(StackFit::Passthrough).child(Selectable {
            ui: self.ui.clone(),
            modes: (*modes).clone(),
            child: rows.into(),
        });
        // the chat that owns its transcript (`tui.fullscreen_transcript`, fullscreen) pins the
        // prompt over the list's first row, as wide as the list and as tall as its one line; the
        // chat that hands its history to the terminal's scrollback has no header (oracle
        // `transcript_view`)
        let owned = super::plan::owned(cx);
        if owned {
            stack = stack.child(
                Positioned::new(PromptHeader {
                    list: self.ui.follow.list(),
                    detailed: self.detailed,
                })
                .top(0)
                .left(0)
                .right(0),
            );
        }
        // the welcome shows over a chat of nothing but its startup notices, nothing sent and
        // nothing of another's to read, while no detailed transcript or raw rendering is asked
        // for and the settings have the animation on (oracle `app/empty_state_policy.rs`)
        let startup = select::<ThreadModel, bool, _>(cx, |t| {
            blossom::startup_only(t.transcript()) && t.last_submit().is_none() && !t.read_only()
        });
        let welcome = select::<ScreenStates, bool, _>(cx, |s| {
            s.chat.status.animations && s.chat.status.empty_state && !s.chat.raw_output
        });
        if self.blossom && !self.detailed && startup && welcome {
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

impl_widget!(stateful eq Rows);

impl StatefulWidget for Rows {
    type State = RowsState;

    fn create_state(&self) -> RowsState {
        RowsState {
            tail: None,
            scroll_key: GlobalKey::new(),
            batches: 0,
            laid: None,
            send: None,
        }
    }
}

struct RowsState {
    /// The last item of the thread as the reader last saw it: its thread, key and revision.
    tail: Option<(ThreadId, ItemKey, u64)>,
    /// The scroll view keeps its place when a wheel speed comes or goes above it (`WheelPolicy`).
    scroll_key: GlobalKey,
    /// How many batches of rows came to a list that fitted its window: it is made again for each
    /// (`G-new-list-batch-follow`).
    batches: u32,
    /// The list made again waits for its first layout (`Msg::Laid`).
    laid: Option<Listening>,
    /// Sends `Msg::Top` from scroll notifications without minting a sender in `build`.
    send: Option<Rc<dyn Fn(Msg)>>,
}

/// What the list's scroll and layout tell the list.
#[derive(Clone, PartialEq)]
enum Msg {
    /// The reader is at the first row: an older page, when there is one.
    Top,
    /// The list made again for a batch of rows laid out: its window is bound by the next build.
    Laid,
    /// The frame of an item that grew in a list that fitted its window is done.
    Grown,
}

/// The cells from the first row that count as being at it.
const TOP_SLACK: i64 = 3;

impl RowsState {
    /// The rows lay out inside the window: nothing to scroll to, and nothing to lose by a list
    /// made again.
    fn fitted(&self, w: &Rows) -> bool {
        w.ui.follow
            .scroll()
            .try_position()
            .is_ok_and(|position| position.max_scroll_extent() == 0)
    }

    /// The list is made again, as a first frame lays out its rows. TEMPORARY
    /// (`G-new-list-batch-follow`): the list that was left is let go of after the frame, and
    /// takes with it the binding the new one found its window in, which the build after the
    /// frame makes again (`G-new-list-remount-unbind`).
    fn remount(&mut self, w: &Rows, cx: &mut Cx<'_, Self>) {
        self.batches += 1;
        self.laid = Some(Listening::new(
            cx,
            w.ui.follow.list().visible_items_listenable(),
            Msg::Laid,
        ));
    }

    /// An item of a list that fitted its window grew (a card that filled in): the frame it is
    /// laid out in is looked at once it is done (`Msg::Grown`).
    fn look_after_frame(&self, cx: &mut Cx<'_, Self>) {
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::Grown));
        }
    }

    /// A list whose rows fit its window shows them all. TEMPORARY (`G-new-list-batch-follow`):
    /// one that grew in the layout shows only the last rows with blank rows above them until it
    /// is laid out again, which the next layout does not do by itself: made again.
    fn grown(&mut self, w: &Rows, cx: &mut Cx<'_, Self>) -> Rebuild {
        let shown =
            w.ui.follow
                .list()
                .visible_items()
                .is_some_and(|v| v.first == 0);
        if shown
            || !self.fitted(w)
            || w.plan.rows.is_empty()
            || self.laid.is_some()
            || w.ui.reader.area.has_selection()
            || w.ui.follow.held().is_some()
            || w.ui.reader.activity.is_active()
        {
            return Rebuild::No;
        }
        self.remount(w, cx);
        Rebuild::Yes
    }
}

impl State for RowsState {
    type Widget = Rows;
    type Msg = Msg;

    fn init_state(&mut self, _: &Rows, cx: &mut Cx<'_, Self>) {
        self.send = Some(cx.local_sender());
    }

    fn update(&mut self, msg: Msg, w: &Rows, cx: &mut Cx<'_, Self>) -> Rebuild {
        if msg == Msg::Laid {
            self.laid = None;
            return Rebuild::Yes;
        }
        if msg == Msg::Grown {
            return self.grown(w, cx);
        }
        let thread = read::<ThreadModel, _>(cx);
        let ask = match msg {
            Msg::Laid | Msg::Grown => false,
            Msg::Top => {
                thread.can_load_history() && thread.history_state() != HistoryState::Loading
            }
        };
        if ask {
            let hs = read::<Hs, _>(cx);
            cx.emit(&hs.load_history, thread.id().clone());
        }
        Rebuild::No
    }

    /// The thread moved: news at its end is news for a reader that is away, and a view waiting for
    /// the first row goes on.
    fn did_change_dependencies(&mut self, w: &Rows, cx: &mut Cx<'_, Self>) {
        let thread = read::<ThreadModel, _>(cx);
        let items = thread.transcript();
        let tail = items
            .item_keys()
            .last()
            .and_then(|key| Some((thread.id().clone(), key.clone(), items.item_revision(key)?)));
        if let (Some(before), Some(now)) = (&self.tail, &tail)
            && before.0 == now.0
            && before != now
        {
            w.ui.follow.note_activity();
            // a card that fills in grows in the layout of a list that fitted it
            // (`G-new-list-batch-follow`)
            if self.fitted(w) {
                self.look_after_frame(cx);
            }
        }
        self.tail = tail;
        // `Ctrl+Home` waits for the first row: each page asks for the one before it, the
        // last one lets the view go there, a refused one lets it stay
        if w.ui.follow.beginning() {
            match thread.history_state() {
                HistoryState::Partial => {
                    let hs = read::<Hs, _>(cx);
                    cx.emit(&hs.load_history, thread.id().clone());
                }
                HistoryState::Complete => w.ui.follow.finish_beginning(),
                HistoryState::Failed => w.ui.follow.cancel_beginning(),
                HistoryState::Loading => {}
            }
        }
    }

    /// A plan with rows before the old first row is an older page (or the session heading) that
    /// joined: the list keeps the rows on the screen where they were. The first cell stood with no
    /// blank row above it and has one now: a reader at the top keeps its text where it was and
    /// the new blank row goes above the window.
    fn did_update_widget(&mut self, old: &Rows, w: &Rows, cx: &mut Cx<'_, Self>) {
        let can_remount = self.fitted(w)
            && w.plan.rows.len() > old.plan.rows.len() + 1
            && !w.ui.reader.area.has_selection()
            && w.ui.follow.held().is_none()
            && !w.ui.reader.activity.is_active();
        // a history that was replaced has no range that is the reader's, nor rows it holds
        if old.plan.replaced_by(&w.plan) {
            w.ui.reader.let_go();
            w.ui.follow.release();
        }
        // the other presentation is another list, read from where it was left
        if old.detailed != w.detailed {
            if can_remount {
                self.remount(w, cx);
            }
            if let Some(reading) = w.ui.modes.take_restored() {
                w.ui.follow.resume(reading);
            } else if !w.ui.modes.browsing() {
                switched(old, w);
            }
            return;
        }
        let first = old.plan.rows.first();
        let before = first.and_then(|first| w.plan.position(&first.key()));
        // a batch of rows that comes to a list laid out with its rows inside its window is laid
        // out as an update, and shows only the last of them: a list made again lays them out as
        // a first frame does. Never remount when prepending rows or holding a selection/focus.
        if can_remount && before.is_none_or(|n| n == 0) {
            self.remount(w, cx);
        }
        let Some(n) = before.filter(|n| *n > 0) else {
            return;
        };
        let list = w.ui.follow.list();
        if matches!(first, Some(Row::Cell { first: true, .. })) && w.ui.follow.pixels() == 0 {
            list.jump_to_index_rows(n, 1);
        } else {
            list.items_prepended(n);
        }
    }

    /// Follows the thread: the rows below are equal `RowView`s and do not rebuild; only the
    /// list's `region_text` reads the thread as it is now. The list is made again when rows are
    /// held or let go.
    fn build(&self, this: &Rows, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let seen = Seen::of(cx);
        let held = this.ui.follow.held_listenable();
        let rows = this.clone();
        let batches = self.batches;
        let list = ListenableBuilder::new(held, move |_, _| list(&rows, seen.clone(), batches));
        let scroll = SingleChildScrollView::new(list).controller(this.ui.follow.scroll());
        let (follow, send) = (this.ui.follow.clone(), self.send.clone());
        let (past, area) = (follow.clone(), this.ui.reader.area.clone());
        let scroll = NotificationListener::<ScrollNotification>::new(scroll).on_notification(
            move |scroll| {
                if scroll.depth() == 0 {
                    let metrics = scroll.metrics;
                    follow.viewed(metrics.max_scroll_extent.saturating_sub(metrics.pixels));
                    if metrics.pixels <= TOP_SLACK
                        && let Some(send) = &send
                    {
                        send(Msg::Top);
                    }
                    if !follow.away() {
                        follow.clear_unseen();
                    }
                }
                false
            },
        );
        // the wheel or a key past the last row
        let scroll = NotificationListener::<OverscrollNotification>::new(scroll).on_notification(
            move |over| {
                // the wheel against an end of the list supersedes the wait for the first row
                past.cancel_beginning();
                // a range still selected holds the rows it is read in
                if over.depth() == 0 && over.overscroll > 0 && !area.has_selection() {
                    past.overscrolled();
                }
                false
            },
        );
        let scroll = AnyWidget::from(scroll).with_key(&self.scroll_key);
        if this.shrink {
            return WheelPolicy { child: scroll }.into();
        }
        // a short thread sits at the bottom of the window (at the top: `starts_at_top`), a long
        // one fills it
        let at = if starts_at_top(cx, this.detailed) {
            Alignment::TOP_LEFT
        } else {
            Alignment::BOTTOM_LEFT
        };
        WheelPolicy {
            child: Align::new(at, scroll).into(),
        }
        .into()
    }
}

/// The reader leaves the presentation of `old` where it stood and goes to where it stood in
/// the other (the details begin at the last row): by the rows' keys, which an older page that
/// joined, or an entry that came, while the other was shown has not moved.
fn switched(old: &Rows, w: &Rows) {
    let follow = &w.ui.follow;
    let left = match follow.place() {
        Reading::At { item, rows } => old
            .plan
            .rows
            .get(item)
            .map(|row| Parked { row: row.key(), rows }),
        Reading::Tail => None,
    };
    let there = w.ui.modes.park(old.detailed, left);
    match there.and_then(|at| Some((w.plan.position(&at.row)?, at.rows))) {
        Some((item, rows)) => follow.resume(Reading::At { item, rows }),
        None => follow.resume(Reading::Tail),
    }
}

/// The wheel's rows per event, when the settings give one (`tui.wheel_rows_per_event`).
#[derive(Clone, PartialEq)]
struct WheelPolicy {
    child: AnyWidget,
}

impl_widget!(stateless eq WheelPolicy);

impl StatelessWidget for WheelPolicy {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let step = select::<TuiSettings, _, _>(cx, |settings| settings.wheel_rows_per_event);
        let Some(step) = step else {
            return self.child.clone();
        };
        // a finite step is kept inside what a wheel can scroll
        let step = (step as f32).clamp(f32::from_bits(1), (i32::MAX as f32).next_down());
        ScrollConfiguration::new(ScrollBehavior::fixed(step), self.child.clone()).into()
    }
}

/// The lazy list of the plan's rows, up to the one the reader holds if it holds rows. One item past
/// the rows, of no height: the list that sticks to its end shows the TOP of a last item taller than
/// the window, and the end of the one above this (`G-new-list-tall-last`).
fn list(w: &Rows, seen: Seen, batches: u32) -> AnyWidget {
    // a held row the plan no longer has holds nothing
    let shown =
        w.ui.follow
            .held()
            .and_then(|last| w.plan.position(&last))
            .map_or(w.plan.rows.len(), |at| at + 1);
    let (plan, open, detailed) = (w.plan.clone(), w.open.clone(), w.detailed);
    let found = w.plan.clone();
    let region = region_text(seen, &w.plan, &w.open, w.detailed);
    let list = ListView::builder(shown + 1, move |i| {
        let Some(row) = plan.rows.get(i).filter(|_| i < shown).cloned() else {
            return AnyWidget::from(SizedBox::new(None, Some(0), None)).with_key(Key::value("end"));
        };
        let key = row.key();
        AnyWidget::from(RowView {
            row,
            open: open.clone(),
            detailed,
            room: None,
        })
        .with_key(key)
    })
    .lazy_window()
    .controller(w.ui.follow.list())
    .find_item_index_callback(move |key| found.position(key))
    .region_text(region);
    AnyWidget::from(list).with_key(Key::value(batches))
}
