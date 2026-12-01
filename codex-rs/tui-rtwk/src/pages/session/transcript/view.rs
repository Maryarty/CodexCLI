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

use std::cell::Cell;
use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::foundation::{ChangeNotifier, Listenable, ListenableBuilder, Listening, VoidCallback};
use rtwk::gestures::{Listener, PointerEvent, SelectionAreaController, SelectionPoint};
use rtwk::layout::{Align, Alignment, Positioned, Stack, StackFit};
use rtwk::provider::{read, select, watch};
use rtwk::scroll::{
    ListView, OverscrollNotification, ScrollBehavior, ScrollConfiguration, ScrollNotification,
    SingleChildScrollView,
};
use rtwk::text::segmenter_of;
use rtwk::{
    AnyWidget, Cx, GlobalKey, LayoutBuilder, NotificationListener, Rebuild, State, StatefulWidget,
    StatelessWidget, impl_widget, map_static,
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
use crate::pages::session::thread_ui::{Follow, Parked, Reading, ThreadUi};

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
            top: Rc::new(ChangeNotifier::new()),
            top_listening: None,
            follow: self.ui.follow.clone(),
            visible_listener: None,
            drag_origin: Rc::new(Cell::new(None)),
            backwards_drag: Rc::new(Cell::new(None)),
            caret_listener: None,
        }
    }
}

struct RowsState {
    /// The last item of the thread as the reader last saw it: its thread, key and revision.
    tail: Option<(ThreadId, ItemKey, u64)>,
    /// The scroll view keeps its place when a wheel speed comes or goes above it (`WheelPolicy`).
    scroll_key: GlobalKey,
    /// Notified when a scroll notification reaches the first row (`TOP_SLACK`).
    top: Rc<ChangeNotifier>,
    top_listening: Option<Listening>,
    /// The thread's scroll controller, kept so `dispose` can park the last reading position after
    /// child scrollables have already detached.
    follow: Follow,
    /// Listener on `ListController::visible_items_listenable` keeping the last reading current.
    visible_listener: Option<(Rc<dyn Listenable>, VoidCallback)>,
    /// Screen `(x, y)` where the latest primary mouse drag began.
    drag_origin: Rc<Cell<Option<(i32, i32)>>>,
    /// Endpoints `(start, end)` of a backwards mouse drag so the first keyboard arrow extension
    /// moves the release endpoint (`start`) instead of `end`.
    backwards_drag: Rc<Cell<Option<(SelectionPoint, SelectionPoint)>>>,
    /// Caret listener on `SelectionAreaController` that redirects the first arrow step after a
    /// backwards mouse drag to the release endpoint.
    caret_listener: Option<(SelectionAreaController, Rc<dyn Fn()>)>,
}

/// What the list's scroll tells the list.
#[derive(Clone, PartialEq)]
enum Msg {
    /// The reader is at the first row: an older page, when there is one.
    Top,
    PointerDown(PointerEvent),
    PointerUp(PointerEvent),
}

/// The cells from the first row that count as being at it.
const TOP_SLACK: i64 = 3;

impl RowsState {
    fn attach_visible_listener(&mut self, follow: &Follow) {
        if let Some((source, cb)) = self.visible_listener.take() {
            source.remove_listener(&cb);
        }
        let source = follow.list().visible_items_listenable();
        let tracked = follow.clone();
        let cb: VoidCallback = Rc::new(move || {
            tracked.note_place();
        });
        source.add_listener(cb.clone());
        self.visible_listener = Some((source, cb));
    }

    fn attach_caret_listener(&mut self, area: &SelectionAreaController) {
        if let Some((old, cb)) = self.caret_listener.take() {
            old.remove_caret_listener(&cb);
        }
        let tracked = area.clone();
        let backwards = self.backwards_drag.clone();
        let cb: Rc<dyn Fn()> = Rc::new(move || {
            let Some((orig_start, orig_end)) = backwards.get() else {
                return;
            };
            let Some(now_caret) = tracked.caret() else {
                return;
            };
            // Only rewrite when `enter_caret` + `move_caret` anchored at `orig_start` instead of
            // the backwards release endpoint (`orig_start` as focus, `orig_end` as anchor).
            if tracked.anchor() != Some(orig_start) {
                backwards.set(None);
                return;
            }
            if now_caret == orig_end {
                return;
            }
            backwards.set(None);
            let moved_left = now_caret.object == orig_end.object
                && now_caret.offset < orig_end.offset;
            let next_offset = if moved_left {
                orig_start.offset.saturating_sub(1)
            } else {
                let step = tracked.text().chars().next().map_or(1, char::len_utf8);
                orig_start.offset.saturating_add(step)
            };
            tracked.select_between(
                orig_end,
                SelectionPoint {
                    object: orig_start.object,
                    offset: next_offset,
                },
            );
        });
        area.add_caret_listener(cb.clone());
        self.caret_listener = Some((area.clone(), cb));
    }

    fn resume_parked(&mut self, follow: &Follow) {
        if let Some(parked) = follow.take_parked()
            && matches!(parked, Reading::At { .. })
        {
            follow.resume(parked);
        }
    }
}

impl State for RowsState {
    type Widget = Rows;
    type Msg = Msg;

    fn init_state(&mut self, w: &Rows, cx: &mut Cx<'_, Self>) {
        self.top_listening = Some(Listening::new(cx, self.top.clone(), Msg::Top));
        self.follow = w.ui.follow.clone();
        self.resume_parked(&w.ui.follow);
        self.attach_visible_listener(&w.ui.follow);
        self.attach_caret_listener(&w.ui.reader.area);
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.top_listening {
            listening.cancel();
        }
        if let Some((source, cb)) = self.visible_listener.take() {
            source.remove_listener(&cb);
        }
        if let Some((area, cb)) = self.caret_listener.take() {
            area.remove_caret_listener(&cb);
        }
        self.follow.park_last();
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
            Msg::PointerDown(press) => {
                if press.button == 0 {
                    self.drag_origin.set(Some((press.screen_x, press.screen_y)));
                    self.backwards_drag.set(None);
                }
            }
            Msg::PointerUp(release) => {
                if release.button == 0
                    && let Some((ox, oy)) = self.drag_origin.take()
                {
                    let backwards = (release.screen_y, release.screen_x) < (oy, ox);
                    if backwards
                        && let (Some(start), Some(end)) =
                            (w.ui.reader.area.start(), w.ui.reader.area.end())
                    {
                        self.backwards_drag.set(Some((start, end)));
                    } else {
                        self.backwards_drag.set(None);
                    }
                }
            }
        }
        Rebuild::No
    }

    /// The thread moved: news at its end is news for a reader that is away, and a view waiting for
    /// the first row goes on.
    fn did_change_dependencies(&mut self, w: &Rows, cx: &mut Cx<'_, Self>) {
        let thread = read::<ThreadModel, _>(cx);
        let items = thread.transcript();
        w.ui.reader.copy.sync_revisions(items);
        let tail = items
            .item_keys()
            .last()
            .and_then(|key| Some((thread.id().clone(), key.clone(), items.item_revision(key)?)));
        if let (Some(before), Some(now)) = (&self.tail, &tail)
            && before.0 == now.0
            && before != now
        {
            w.ui.follow.note_activity();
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
    fn did_update_widget(&mut self, old: &Rows, w: &Rows, _: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            self.follow.park_last();
            self.follow = w.ui.follow.clone();
            self.backwards_drag.set(None);
            self.resume_parked(&w.ui.follow);
            self.attach_visible_listener(&w.ui.follow);
            self.attach_caret_listener(&w.ui.reader.area);
        }
        // a history that was replaced has no range that is the reader's, nor rows it holds
        if old.plan.replaced_by(&w.plan) {
            w.ui.reader.let_go();
            w.ui.follow.release();
        }
        // the other presentation is another list, read from where it was left
        if old.detailed != w.detailed {
            if let Some(reading) = w.ui.modes.take_restored() {
                w.ui.follow.resume(reading);
            } else if !w.ui.modes.browsing() {
                switched(old, w);
            }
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

    /// Follows the thread: the rows below are equal `RowView`s and do not rebuild; only the
    /// list's `region_text` reads the thread as it is now. The list is made again when rows are
    /// held or let go.
    fn build(&self, this: &Rows, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let seen = Seen::of(cx);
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
        let scroll = AnyWidget::from(scroll).with_key(&self.scroll_key);
        let copy = this.ui.reader.copy.clone();
        let sized: AnyWidget = LayoutBuilder::new(move |cx, room| {
            copy.set_viewport(room.max_width, room.max_height, segmenter_of(cx));
            scroll.clone()
        })
        .into();
        let tracked: AnyWidget = Listener::new()
            .on_pointer_down(map_static!(cx, PointerEvent => Msg, Msg::PointerDown))
            .on_pointer_up(map_static!(cx, PointerEvent => Msg, Msg::PointerUp))
            .child(sized)
            .into();
        if this.shrink {
            return WheelPolicy { child: tracked }.into();
        }
        // a short thread sits at the bottom of the window (at the top: `starts_at_top`), a long
        // one fills it
        let at = if starts_at_top(cx, this.detailed) {
            Alignment::TOP_LEFT
        } else {
            Alignment::BOTTOM_LEFT
        };
        WheelPolicy {
            child: Align::new(at, tracked).into(),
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
