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

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::foundation::{ChangeNotifier, Listenable, ListenableBuilder, Listening};
use rtwk::layout::{Align, Alignment, Positioned, SizedBox, Stack, StackFit, UNBOUNDED};
use rtwk::provider::{read, select, watch};
use rtwk::scroll::{
    ListView, OverscrollNotification, ScrollBehavior, ScrollConfiguration, ScrollNotification,
    SingleChildScrollView,
};
use rtwk::{
    AnyWidget, Cx, Key, LayoutBuilder, NotificationListener, Rebuild, State, StatefulWidget,
    StatelessWidget, impl_widget,
};

use codex_tui_core::app::SessionSlice;
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{HistoryState, Item, ItemKey, ThreadModel};

use super::inline::Inline;
use super::modes::{OpenSet, TranscriptModes};
use super::plan::{Plan, Row, starts_at_top};
use super::prompt_header::PromptHeader;
use super::rows::{LiveThread, RowView, Seen, region_text};
use super::selection::Selectable;
use crate::app::view::Hs;
use crate::pages::session::blossom;
use crate::pages::session::thread_ui::{Follow, Modes, Parked, Reading, SwitchTarget, ThreadUi};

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
        let action_allows = select::<SessionSlice, bool, _>(cx, |s| {
            blossom::action_allows(s.launching)
        });
        let welcome = select::<ScreenStates, bool, _>(cx, |s| {
            blossom::welcome_enabled(s.chat.status.animations, s.chat.status.empty_state)
                && !s.chat.raw_output
        });
        if self.blossom && !self.detailed && startup && action_allows && welcome {
            // Loose constraints so an unshown blossom (`AnyWidget::default()` = `RenderEmpty`,
            // opaque to hit tests) lays out to zero width instead of expanding to cover the
            // transcript and swallowing pointer events on startup links, while factors of 1 keep
            // `inline_draft` from expanding to the full screen height.
            stack = stack.child(
                Align::new(Alignment::TOP_LEFT, blossom::welcome())
                    .width_factor(1)
                    .height_factor(1),
            );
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
            live: LiveThread::default(),
            top: Rc::new(ChangeNotifier::new()),
            top_listening: None,
            follow: self.ui.follow.clone(),
            modes: self.ui.modes.clone(),
            last_reading: Reading::Tail,
            place_listening: None,
        }
    }
}

struct RowsState {
    /// Lazy handle to the current thread, kept fresh by `TailObserver` so `RowsState` never
    /// subscribes to streamed deltas directly.
    live: LiveThread,
    /// Notified when a scroll notification reaches the first row (`TOP_SLACK`).
    top: Rc<ChangeNotifier>,
    top_listening: Option<Listening>,
    /// The thread's scroll and mode controllers, kept so `dispose` can park the last reading
    /// position after child scrollables have already detached.
    follow: Follow,
    modes: Modes,
    /// Latest settled reading position observed while mounted.
    last_reading: Reading,
    /// Listener on `visible_items_listenable` + `scroll` keeping `last_reading` current.
    place_listening: Option<Listening>,
}

/// Zero-size sibling observer that watches `ThreadModel` deltas to keep [`LiveThread`] fresh,
/// report new tail activity, and advance `Ctrl+Home` history paging without rebuilding `ListView`.
#[derive(Clone)]
struct TailObserver {
    ui: Rc<ThreadUi>,
    live: LiveThread,
    plan: Rc<Plan>,
}

impl PartialEq for TailObserver {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.live == other.live
            && Rc::ptr_eq(&self.plan, &other.plan)
    }
}

impl_widget!(stateful eq TailObserver);

impl StatefulWidget for TailObserver {
    type State = TailObserverState;

    fn create_state(&self) -> TailObserverState {
        TailObserverState { tail: None }
    }
}

struct TailObserverState {
    tail: Option<(ThreadId, ItemKey, u64)>,
}

impl State for TailObserverState {
    type Widget = TailObserver;
    type Msg = ();

    /// The thread moved: news at its end is news for a reader that is away (ignoring empty agent
    /// tails and tail updates already fully visible on screen), and a view waiting for the first
    /// row goes on.
    fn did_change_dependencies(&mut self, w: &TailObserver, cx: &mut Cx<'_, Self>) {
        let thread = read::<ThreadModel, _>(cx);
        w.live.set(Rc::clone(&thread));
        let items = thread.transcript();
        let tail = items
            .item_keys()
            .iter()
            .enumerate()
            .rev()
            .find_map(|(idx, key)| {
                let (_, item) = items.get(idx)?;
                if matches!(item, Item::Agent { text, .. } if text.trim().is_empty()) {
                    return None;
                }
                Some((thread.id().clone(), key.clone(), items.item_revision(key)?))
            });
        if let (Some(before), Some(now)) = (&self.tail, &tail)
            && before.0 == now.0
            && before != now
        {
            let visible_tail = w
                .plan
                .position(&Key::value(now.1.clone()))
                .is_some_and(|row| {
                    w.ui
                        .follow
                        .list()
                        .visible_items()
                        .is_some_and(|seen| seen.contains(row) && seen.last_rows_below == 0)
                });
            if !visible_tail {
                w.ui.follow.note_activity();
            }
        }
        self.tail = tail;
        // `Ctrl+Home` waits for the first row: each page asks for the one before it, the
        // last one lets the view go there, a refused one lets it stay.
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

    fn update(&mut self, (): (), _: &TailObserver, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, _: &TailObserver, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let _ = watch::<ThreadModel, _>(cx);
        SizedBox::shrink().into()
    }
}

/// What the list's scroll tells the list.
#[derive(Clone, PartialEq)]
enum Msg {
    /// The reader is at the first row: an older page, when there is one.
    Top,
    /// Visible items or scroll offset moved: record the current reading position.
    Place,
}

/// The cells from the first row that count as being at it.
const TOP_SLACK: i64 = 3;

impl RowsState {
    fn place_source(follow: &Follow) -> Rc<dyn Listenable> {
        Rc::new(<dyn Listenable>::merge([
            Some(follow.list().visible_items_listenable()),
            Some(Rc::new(follow.scroll()) as Rc<dyn Listenable>),
        ]))
    }

    fn park_current(&self) {
        let reading = if self.follow.scroll().try_position().is_ok() {
            self.follow.place()
        } else {
            self.last_reading
        };
        self.modes.park_unmounted(self.follow.moves(), reading);
    }

    fn resume_parked(&mut self, ui: &ThreadUi) {
        if let Some(parked) = ui.modes.take_unmounted(ui.follow.moves()) {
            self.last_reading = parked;
            if matches!(parked, Reading::At { .. }) {
                ui.follow.resume(parked);
            }
        } else {
            self.last_reading = Reading::Tail;
        }
    }
}

impl State for RowsState {
    type Widget = Rows;
    type Msg = Msg;

    fn init_state(&mut self, w: &Rows, cx: &mut Cx<'_, Self>) {
        self.top_listening = Some(Listening::new(cx, self.top.clone(), Msg::Top));
        self.follow = w.ui.follow.clone();
        self.modes = w.ui.modes.clone();
        self.resume_parked(&w.ui);
        self.place_listening = Some(Listening::new(
            cx,
            Self::place_source(&w.ui.follow),
            Msg::Place,
        ));
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.top_listening {
            listening.cancel();
        }
        if let Some(listening) = &self.place_listening {
            listening.cancel();
        }
        self.park_current();
    }

    fn update(&mut self, msg: Msg, w: &Rows, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Top => {
                if let Some(listening) = &self.top_listening {
                    listening.handled();
                }
                let thread = read::<ThreadModel, _>(cx);
                if thread.can_load_history() && thread.history_state() != HistoryState::Loading {
                    let hs = read::<Hs, _>(cx);
                    cx.emit(&hs.load_history, thread.id().clone());
                }
            }
            Msg::Place => {
                if let Some(listening) = &self.place_listening {
                    listening.handled();
                }
                self.last_reading = w.ui.follow.place();
            }
        }
        Rebuild::No
    }

    fn did_change_dependencies(&mut self, _w: &Rows, cx: &mut Cx<'_, Self>) {
        self.live.set(read::<ThreadModel, _>(cx));
    }

    /// A plan with rows before the old first row is an older page (or the session heading) that
    /// joined: the list keeps the rows on the screen where they were. The first cell stood with no
    /// blank row above it and has one now: a reader at the top keeps its text where it was and
    /// the new blank row goes above the window.
    fn did_update_widget(&mut self, old: &Rows, w: &Rows, _: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            self.park_current();
            self.follow = w.ui.follow.clone();
            self.modes = w.ui.modes.clone();
            self.resume_parked(&w.ui);
            if let Some(listening) = &mut self.place_listening {
                listening.set(&Self::place_source(&w.ui.follow));
            }
        }
        // a history that was replaced has no range that is the reader's, nor rows it holds
        if old.plan.replaced_by(&w.plan) {
            w.ui.reader.let_go();
            w.ui.follow.release();
        }
        // the other presentation is another list, read from where it was left
        if old.detailed != w.detailed {
            switched(old, w);
            return;
        }
        let first = old.plan.rows.first();
        let before = first.and_then(|first| w.plan.position(&first.key()));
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

    /// Does not subscribe to `ThreadModel`: the rows below select their own items and `region_text`
    /// reads the thread lazily via [`LiveThread`]. The list is rebuilt only when the plan,
    /// `TextGeneration`, or held rows change.
    fn build(&self, this: &Rows, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let seen = Seen::of_live(cx, self.live.clone());
        let held = this.ui.follow.held_listenable();
        let rows = this.clone();
        let list = ListenableBuilder::new(held, move |_, _| list(&rows, seen.clone()));
        let scroll = SingleChildScrollView::new(list).controller(this.ui.follow.scroll());
        let (follow, top) = (this.ui.follow.clone(), self.top.clone());
        let (past, area) = (follow.clone(), this.ui.reader.area.clone());
        let scroll = NotificationListener::<ScrollNotification>::new(scroll).on_notification(
            move |scroll| {
                if scroll.depth() == 0 {
                    let metrics = scroll.metrics;
                    follow.viewed(metrics.max_scroll_extent.saturating_sub(metrics.pixels));
                    if metrics.pixels <= TOP_SLACK {
                        top.notify_listeners();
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
        let scroll = AnyWidget::from(scroll).with_key(this.ui.follow.scroll_key());
        // Preserve the paused reading anchor (item + in-item row offset) across any viewport
        // width change — both terminal resize and pane-only width changes (e.g. opening or
        // resizing a side pane). Height-only changes (composer/footer/Find bar) do not re-wrap
        // items and must not override pending scroll jumps.
        let anchored = this.ui.follow.clone();
        let modes = this.ui.reader.clone();
        let scroll: AnyWidget = LayoutBuilder::new(move |_, constraints| {
            ResizeAnchor {
                width: constraints.max_width,
                follow: anchored.clone(),
                modes: modes.clone(),
                child: scroll.clone(),
            }
            .into()
        })
        .into();
        let observer = Positioned::new(TailObserver {
            ui: this.ui.clone(),
            live: self.live.clone(),
            plan: this.plan.clone(),
        })
        .top(0)
        .left(0);
        let scroll: AnyWidget = Stack::new()
            .fit(StackFit::Passthrough)
            .child(scroll)
            .child(observer)
            .into();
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

/// Re-anchors a paused reading position (`Reading::At { item, rows }`) in `did_update_widget`
/// whenever the surrounding `LayoutBuilder` reports a new viewport width (terminal resize or
/// pane-only width change), before the child list lays out at the new constraints, and defers
/// reporting the new width into `modes.set_width` outside the layout sub-build.
#[derive(Clone)]
struct ResizeAnchor {
    width: i32,
    follow: Follow,
    modes: TranscriptModes,
    child: AnyWidget,
}

impl PartialEq for ResizeAnchor {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.follow == other.follow
            && self.modes == other.modes
            && self.child == other.child
    }
}

struct ResizeAnchorState;

impl StatefulWidget for ResizeAnchor {
    type State = ResizeAnchorState;

    fn create_state(&self) -> ResizeAnchorState {
        ResizeAnchorState
    }
}

impl_widget!(stateful eq ResizeAnchor);

impl State for ResizeAnchorState {
    type Widget = ResizeAnchor;
    type Msg = ();

    fn init_state(&mut self, w: &ResizeAnchor, cx: &mut Cx<'_, Self>) {
        if w.width > 0 && w.width < UNBOUNDED {
            let tx = cx.channel_with(|_, w: &ResizeAnchor, width: i32, _| {
                w.modes.set_width(width);
                Rebuild::No
            });
            let _ = tx.send(w.width);
        }
    }

    fn did_update_widget(&mut self, old: &ResizeAnchor, w: &ResizeAnchor, cx: &mut Cx<'_, Self>) {
        if old.width != w.width && w.width > 0 && w.width < UNBOUNDED {
            if old.follow == w.follow
                && let Reading::At { item, rows } = w.follow.place()
            {
                w.follow.list().jump_to_index_rows(item, rows);
            }
            let tx = cx.channel_with(|_, w: &ResizeAnchor, width: i32, _| {
                w.modes.set_width(width);
                Rebuild::No
            });
            let _ = tx.send(w.width);
        }
    }

    fn update(&mut self, (): (), _: &ResizeAnchor, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ResizeAnchor, _: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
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
    match w.ui.modes.switch_presentation(old.detailed, left) {
        SwitchTarget::Browsing => {}
        SwitchTarget::Restore(reading) => follow.resume(reading),
        SwitchTarget::Parked(there) => {
            match there.and_then(|at| Some((w.plan.position(&at.row)?, at.rows))) {
                Some((item, rows)) => follow.resume(Reading::At { item, rows }),
                None => follow.resume(Reading::Tail),
            }
        }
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

/// The lazy list of the plan's rows, up to the one the reader holds if it holds rows.
fn list(w: &Rows, seen: Seen) -> AnyWidget {
    // a held row the plan no longer has holds nothing
    let shown =
        w.ui.follow
            .held()
            .and_then(|last| w.plan.position(&last))
            .map_or(w.plan.rows.len(), |at| at + 1);
    let (plan, open, detailed) = (w.plan.clone(), w.open.clone(), w.detailed);
    let found = w.plan.clone();
    let region = region_text(seen, &w.plan, &w.open, w.detailed);
    ListView::builder(shown, move |i| {
        let row = plan.rows[i].clone();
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
    .region_text(region)
    .into()
}
