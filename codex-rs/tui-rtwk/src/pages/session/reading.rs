//! The reader's modes at the page: Find, select, copy and F4. Their controllers are
//! `transcript::TranscriptModes` (methods, no key dispatcher); this file is what ties them to the
//! page, in two widgets below the page's `PlanScope` (every mode reads the one plan):
//!
//! - [`ModeActions`] holds the `Actions` that begin a mode and run a verb of it (`FindIntent`,
//!   `FindVerbIntent`, `SelectVerbIntent`, `CopyStepIntent`, `FocusActivityIntent`), with the
//!   rows as they are now (the plan, the thread's text) in a [`Reader`]. It listens to Find's
//!   query and to the plan, and searches again when they move.
//! - [`ModeKeys`] are the keys of the modes as layers of a field (the composer's, or Find's
//!   query): `EditingKeys` that turn a key of a mode's table (`find::KEYS`, `select::KEYS`,
//!   `copy::KEYS`) into the verb's intent. A layer is mounted while its mode is on; the field keeps
//!   its state through that (its `GlobalKey`). Nothing here writes in a build.
//!
//! The verbs reach the page the way the composer's keys do (`Actions::maybe_invoke` of the nearest
//! `Actions`, here `ModeActions`; what it does not take goes on to the page's).

use std::cell::Cell;
use std::rc::Rc;

use rtwk::editing::{EditingKeys, KeyCx, TextArea, TextEditingController};
use rtwk::focus::{
    Actions, AnyIntent, CallbackAction, FocusManager, Intent, KeyPress, KeyRepeat, Shortcuts,
    UnmatchedKeys,
};
use rtwk::foundation::{Listenable, ListenableBuilder, Listening};
use rtwk::gestures::{CaretMove, CaretSelection, MouseTracker};
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize, SizedBox};
use rtwk::provider::{Provider, read, select, watch};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::app::effects::{CopyDestination, CopyFormat};
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::app::{ConnectionState, SessionSlice};
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    GLOBAL_FIND_TRANSCRIPT, GLOBAL_OPEN_TRANSCRIPT, GLOBAL_SELECT_TRANSCRIPT,
    PAGER_CLOSE_TRANSCRIPT, PAGER_FIND,
};
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::backtrack::nth_user;
use codex_tui_core::ids::BackendId;
use codex_tui_core::threads::{HistoryState, ThreadModel};

use crate::app::copy::CopyJob;
use crate::keymap::press::{is_escape, yielding};
use crate::keymap::{COPY_KEYS, chords_of, meaning, pressed, pressed_fixed};
use crate::pages::session::action_table::{composer_free, when};
use crate::pages::session::cells::strings::Strings as CellStrings;
use crate::pages::session::intents::{
    BrowseIntent, CopyStepIntent, FindIntent, FindVerbIntent, FocusActivityIntent, Held,
    InterruptIntent, PagerIntent, PresetsIntent, Scroll, ScrollIntent, SelectTranscriptIntent,
    SelectVerbIntent, SelectionIntent, WorkspaceIntent,
};
use crate::pages::session::live::browse;
use crate::pages::session::page_actions::hs;
use crate::pages::session::side_pane;
use crate::pages::session::strings::Strings as Chat;
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi, merged};
use crate::pages::session::transcript::follow::pager_key;
use crate::pages::session::transcript::modes::{Mode, TranscriptModes};
use crate::pages::session::transcript::pager;
use crate::pages::session::transcript::plan::{Plan, Row};
use crate::pages::session::transcript::rows::{
    Reading, row_mutable_items, row_table, scan_plan, text_of,
};
use crate::pages::session::transcript::strings::Strings as FoldStrings;
use crate::pages::session::transcript::{copy, find, history, select};
use crate::sheets::select::hud;
use codex_tui_core::keymap::fixed::{
    INTERRUPT_OR_QUIT, TRANSCRIPT_LATEST, TRANSCRIPT_LATEST_ALT, TRANSCRIPT_PAGE_DOWN,
    TRANSCRIPT_PAGE_UP, TRANSCRIPT_TOP, TRANSCRIPT_TOP_ALT,
};

// ------------------------------------------------------------------------- the reader --

/// The rows as they are now: what Find, select and copy run over. Made where the modes' actions
/// are built (a new plan, a new language), it reads the thread when a verb runs.
#[derive(Clone)]
struct Reader {
    ui: Rc<ThreadUi>,
    modes: TranscriptModes,
    plan: Rc<Plan>,
    cells: &'static CellStrings,
    chat: &'static Chat,
    fold: &'static FoldStrings,
    clock: crate::pages::session::cells::separator::Viewer,
    seg: crate::widgets::measure::Measure,
}

impl Reader {
    /// Watches the plan and locale tables: only for `build` and `did_change_dependencies`.
    fn of<S: 'static>(ui: &Rc<ThreadUi>, cx: &mut Cx<'_, S>) -> Reader {
        Reader {
            ui: ui.clone(),
            modes: read::<TranscriptModes, _>(cx).as_ref().clone(),
            plan: watch::<Plan, _>(cx),
            cells: crate::pages::session::cells::strings::of(cx),
            chat: crate::pages::session::strings::of(cx),
            fold: crate::pages::session::transcript::strings::of(cx),
            clock: crate::pages::session::cells::separator::Viewer::of(&read::<
                codex_tui_core::screens::ScreenStates,
                _,
            >(cx)),
            seg: rtwk::text::segmenter_of(cx),
        }
    }

    /// Reads the current plan without registering inherited dependencies: for `update` and
    /// callbacks, using the locale tables captured in `did_change_dependencies`.
    fn read<S: 'static>(
        ui: &Rc<ThreadUi>,
        cx: &mut Cx<'_, S>,
        cells: &'static CellStrings,
        chat: &'static Chat,
        fold: &'static FoldStrings,
    ) -> Reader {
        Reader {
            ui: ui.clone(),
            modes: read::<TranscriptModes, _>(cx).as_ref().clone(),
            plan: read::<Plan, _>(cx),
            cells,
            chat,
            fold,
            clock: crate::pages::session::cells::separator::Viewer::of(&read::<
                codex_tui_core::screens::ScreenStates,
                _,
            >(cx)),
            seg: rtwk::text::segmenter_of(cx),
        }
    }

    fn reading(&self) -> Reading<'_> {
        Reading {
            cells: self.cells,
            chat: self.chat,
            fold: self.fold,
            detailed: self.ui.modes.detailed(),
            clock: self.clock,
            open: &self.modes.open,
            modes: &self.modes,
            width: self.modes.width.value(),
        }
    }

    /// The text of row `row` as the area selects it.
    fn text(&self, thread: &ThreadModel, row: usize) -> String {
        let with = self.reading();
        self.plan
            .rows
            .get(row)
            .map(|row| text_of(thread, row, &with))
            .unwrap_or_default()
    }

    fn chrome(&self, thread: &ThreadModel, row: usize) -> (usize, usize) {
        match self.plan.rows.get(row) {
            Some(Row::Cell {
                joins, first, end, ..
            }) => {
                let lead = usize::from(!first && !joins);
                let tail = if end.and_then(|e| thread.transcript().timing_after(e)).is_some() {
                    2
                } else {
                    0
                };
                (lead, tail)
            }
            _ => (0, 0),
        }
    }

    fn row_content_width(&self, thread: &ThreadModel, row: usize) -> usize {
        let width = usize::try_from(self.modes.width.value())
            .unwrap_or(80)
            .max(1);
        let inset = match self.plan.rows.get(row) {
            Some(Row::Cell { at, .. }) => at
                .first()
                .and_then(|a| thread.transcript().get(a.index))
                .map_or(2, |(_, item)| match item {
                    codex_tui_core::threads::Item::Agent { .. } => 3,
                    codex_tui_core::threads::Item::Tool(_) => 4,
                    _ => 2,
                }),
            _ => 2,
        };
        width.saturating_sub(inset).max(1)
    }

    fn row_layout(
        &self,
        thread: &ThreadModel,
        row: usize,
    ) -> (usize, usize, Vec<std::ops::RangeInclusive<usize>>) {
        let text = self.text(thread, row);
        let (lead, tail) = self.chrome(thread, row);
        let width = self.row_content_width(thread, row);
        let mut spans = Vec::new();
        let mut cur_byte = 0usize;
        for part in text.split('\n') {
            if part.trim().is_empty() {
                spans.push(cur_byte..=(cur_byte + part.len()));
            } else {
                let wrapped = crate::widgets::measure::rows(self.seg, part, width);
                let mut pos = 0usize;
                for line in wrapped {
                    let rel = part[pos..].find(&line).unwrap_or(0);
                    let start = pos + rel;
                    let end = start + line.len();
                    spans.push((cur_byte + start)..=(cur_byte + end));
                    pos = end;
                }
            }
            cur_byte = cur_byte.saturating_add(part.len() + 1);
        }
        (lead, tail, spans)
    }

    /// Runs `f` over the rows of `thread`.
    fn doc<R>(&self, thread: &ThreadModel, f: impl FnOnce(&select::Doc) -> R) -> R {
        let list = self.ui.follow.list();
        let page = self
            .ui
            .follow
            .scroll()
            .try_position()
            .map_or(20, |position| position.viewport_dimension().max(1));
        let text = |row| self.text(thread, row);
        let chrome = |row: usize| self.chrome(thread, row);
        f(&select::Doc {
            area: &self.modes.area,
            list: &list,
            rows: self.plan.rows.len(),
            page: usize::try_from(page).unwrap_or(20),
            text: &text,
            chrome: &chrome,
        })
    }

    /// Runs `f` over Find's host; true when the search asked the thread for older history.
    fn host<R>(&self, thread: &ThreadModel, f: impl FnOnce(&find::Host) -> R) -> (R, bool) {
        let asked = Cell::new(false);
        let plan = self.plan.clone();
        let key = move |row: usize| plan.rows[row].key();
        let position = |k: &rtwk::Key| self.plan.position(k);
        let at_tail = self.ui.follow.at_tail();
        let jump_to_latest = || self.ui.follow.jump_to_latest();
        let is_first = |row: usize| {
            matches!(self.plan.rows.get(row), Some(Row::Cell { first: true, .. }))
        };
        let scan = |query: &str| {
            let with = self.reading();
            scan_plan(thread, &self.plan, &with, query)
        };
        let older = || asked.set(true);
        let disclose = |disclosure: &find::Disclosure| {
            let (open, member) = disclosure.into_sets();
            self.modes.set_found_disclosure(open, member);
        };
        let retain = |row: usize, disclosure: &find::Disclosure| {
            if let Some(plan_row) = self.plan.rows.get(row) {
                let items = row_mutable_items(thread, plan_row, disclosure);
                if !items.is_empty() {
                    let existing = self.modes.retained.value();
                    let keep_existing = !existing.is_empty()
                        && items.iter().all(|(id, _)| existing.contains_key(id));
                    if !keep_existing {
                        self.modes.retain(items);
                    }
                    if self.ui.follow.at_tail() && self.ui.follow.held().is_none() {
                        self.ui.follow.hold(plan_row.key());
                    }
                }
            }
        };
        let release_retained = || {
            self.modes.clear_retained();
            self.ui.follow.release();
        };
        let row_span = |row: usize, range: &std::ops::Range<usize>| {
            let (lead, _, spans) = self.row_layout(thread, row);
            let row_of = |byte: usize| {
                spans
                    .iter()
                    .position(|r| byte <= *r.end())
                    .unwrap_or_else(|| spans.len().saturating_sub(1))
            };
            let start = lead + row_of(range.start);
            let end = lead + row_of(range.end.saturating_sub(1).max(range.start));
            (start, end)
        };
        let row_height = |row: usize| {
            let (lead, tail, spans) = self.row_layout(thread, row);
            lead + spans.len().max(1) + tail
        };
        let result = self.doc(thread, |doc| {
            f(&find::Host {
                doc,
                history: thread.history_state(),
                key: &key,
                position: &position,
                at_tail,
                jump_to_latest: &jump_to_latest,
                is_first: &is_first,
                scan: &scan,
                older: &older,
                disclose: &disclose,
                retain: &retain,
                release_retained: &release_retained,
                row_span: &row_span,
                row_height: &row_height,
            })
        });
        (result, asked.get())
    }
}

// ----------------------------------------------------------------------------- actions --

/// The actions of the modes over `child`.
#[derive(Clone)]
pub struct ModeActions {
    pub ui: Rc<ThreadUi>,
    pub child: AnyWidget,
}

impl PartialEq for ModeActions {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.child == other.child
    }
}

impl_widget!(stateful eq ModeActions);

/// What was heard.
#[derive(Clone, Copy)]
pub enum Heard {
    /// Find's query moved.
    Query,
    /// `/copy` asked for copy mode over this transcript.
    Copy,
    /// The browsing mode moved: the prompt it marks is shown.
    Mark,
    /// The list laid out a new row count after the plan changed.
    Laid,
    /// The transcript viewport width changed (after layout).
    Resized,
    /// Disclosures, folded-run reveals, or retained snapshots finished layout.
    TextLaid,
    /// `Follow` changed (e.g. `note_activity`); suppress `New activity` for empty or visible tails.
    Follow,
}

/// The listening on Find's query.
pub struct ModeActionsState {
    ui: Rc<ThreadUi>,
    query: Option<Listening>,
    wish: Option<Listening>,
    mark: Option<Listening>,
    laid: Option<Listening>,
    resized: Option<Listening>,
    text_laid: Option<Listening>,
    follow: Option<Listening>,
    /// The prompt marked, the nth, that the list was asked to show: a tick of the mode that
    /// moves nothing (the details, Esc) asks nothing more of the list.
    shown: Option<usize>,
    /// Last non-empty tail item `(thread, key, revision)` observed for `New activity` filtering.
    non_empty_tail: Option<(
        codex_tui_core::ids::ThreadId,
        codex_tui_core::threads::ItemKey,
        u64,
    )>,
    /// Whether `ui.follow.unseen()` was already true before the latest `Heard::Follow` tick.
    was_unseen: bool,
    /// A plan with a different row count is waiting for the list below to finish updating its
    /// items before Find/mark queries `ListController` (`selection_point` / `ensure_index_visible`).
    plan_dirty: bool,
    /// Select mode `g` / `Ctrl+Home` is waiting for older history pages to finish loading before
    /// landing the caret on the first grapheme of the first row.
    select_beginning: bool,
    /// The locale tables captured in `did_change_dependencies` so callbacks and `update` read
    /// without registering inherited dependencies.
    cells: Option<&'static CellStrings>,
    chat: Option<&'static Chat>,
    fold: Option<&'static FoldStrings>,
}

impl ModeActionsState {
    fn reader(&self, cx: &mut Cx<'_, Self>) -> Option<Reader> {
        let ((cells, chat), fold) = self.cells.zip(self.chat).zip(self.fold)?;
        Some(Reader::read(&self.ui, cx, cells, chat, fold))
    }

    fn schedule_reapply(&self, cx: &mut Cx<'_, Self>, resized: bool) {
        self.schedule_reapply_attempts(cx, resized, 3);
    }

    fn schedule_reapply_attempts(&self, cx: &mut Cx<'_, Self>, resized: bool, attempts: u8) {
        let _ = cx.request_viewport(
            |viewport| viewport.has_current_layout_size(),
            cx.callback_with(move |s: &mut Self, _: bool, cx| {
                if let Some(reader) = s.reader(cx) {
                    let thread = read::<ThreadModel, _>(cx);
                    let _ = reader.host(&thread, |host| {
                        reader.modes.find.reapply(host, resized, false)
                    });
                    if attempts > 1 && reader.modes.find.needs_reapply() {
                        s.schedule_reapply_attempts(cx, false, attempts - 1);
                    }
                }
                Rebuild::No
            }),
        );
    }

    fn schedule_select_land(&self, cx: &mut Cx<'_, Self>, attempts: u8) {
        let _ = cx.request_viewport(
            |viewport| viewport.has_current_layout_size(),
            cx.callback_with(move |s: &mut Self, _: bool, cx| {
                if let Some(reader) = s.reader(cx) {
                    let thread = read::<ThreadModel, _>(cx);
                    reader.doc(&thread, |doc| reader.modes.select.retry_land(doc));
                    if attempts > 1 && reader.modes.select.needs_land() {
                        s.schedule_select_land(cx, attempts - 1);
                    }
                }
                Rebuild::No
            }),
        );
    }

    fn sync_modes(&mut self, reader: &Reader, cx: &mut Cx<'_, Self>) {
        if self.ui.modes.browsing() {
            let marked = self.ui.modes.selected();
            self.shown = marked;
            if let Some(nth) = marked {
                show_mark(reader, cx, nth);
            }
        }
        if reader.modes.find.phase.value() != find::Phase::Closed {
            refresh(reader, cx);
            if reader.modes.find.needs_reapply() {
                self.schedule_reapply(cx, false);
            }
        }
        if self.select_beginning {
            if reader.modes.mode.value() != Mode::Select {
                self.select_beginning = false;
            } else {
                let thread = read::<ThreadModel, _>(cx);
                match thread.history_state() {
                    HistoryState::Complete => {
                        self.select_beginning = false;
                        reader.doc(&thread, |doc| {
                            if let Some(first) =
                                (0..doc.rows).find(|&r| !(doc.text)(r).is_empty())
                            {
                                reader
                                    .modes
                                    .select
                                    .land(doc, select::Caret { row: first, byte: 0 });
                            }
                        });
                    }
                    HistoryState::Failed => {
                        self.select_beginning = false;
                    }
                    HistoryState::Partial | HistoryState::Loading => {}
                }
            }
        }
    }
}

impl StatefulWidget for ModeActions {
    type State = ModeActionsState;

    fn create_state(&self) -> ModeActionsState {
        ModeActionsState {
            ui: self.ui.clone(),
            query: None,
            wish: None,
            mark: None,
            laid: None,
            resized: None,
            text_laid: None,
            follow: None,
            shown: None,
            non_empty_tail: None,
            was_unseen: false,
            plan_dirty: false,
            select_beginning: false,
            cells: None,
            chat: None,
            fold: None,
        }
    }
}

impl State for ModeActionsState {
    type Widget = ModeActions;
    type Msg = Heard;

    /// The plan moved (rows came, a fold was planned): the marked prompt is shown in its new row
    /// and an active Find search scans the new rows. When the row count changed, the list below
    /// has not rebuilt its items yet (`items_prepended` / `region_text`), so sync waits for its
    /// `visible_items_listenable` notification instead of a post-frame callback.
    fn did_change_dependencies(&mut self, w: &ModeActions, cx: &mut Cx<'_, Self>) {
        let reader = Reader::of(&w.ui, cx);
        self.cells = Some(reader.cells);
        self.chat = Some(reader.chat);
        self.fold = Some(reader.fold);
        if self.query.is_none() {
            let query: Rc<dyn Listenable> = Rc::new(reader.modes.find.query.listenable());
            self.query = Some(Listening::new(cx, query, Heard::Query));
            w.ui.copy_wish.attach(true);
            self.wish = Some(Listening::new(cx, w.ui.copy_wish.listenable(), Heard::Copy));
            let browsing: Rc<dyn Listenable> = w.ui.modes.listenable();
            self.mark = Some(Listening::new(cx, browsing, Heard::Mark));
            let laid = w.ui.follow.list().visible_items_listenable();
            self.laid = Some(Listening::new(cx, laid, Heard::Laid));
            let resized: Rc<dyn Listenable> = reader.modes.width.clone();
            self.resized = Some(Listening::new(cx, resized, Heard::Resized));
            let text_laid: Rc<dyn Listenable> = reader.modes.text_laid.clone();
            self.text_laid = Some(Listening::new(cx, text_laid, Heard::TextLaid));
            self.follow = Some(Listening::new(cx, w.ui.follow.listenable(), Heard::Follow));
            let thread = read::<ThreadModel, _>(cx);
            self.non_empty_tail = last_non_empty_tail(&thread);
            self.was_unseen = w.ui.follow.unseen();
        }
        // the plan the mark is in moved (browsing began over the details, which it closes): the
        // prompt is shown again, in its new row
        self.shown = None;
        let active = w.ui.modes.browsing()
            || reader.modes.find.phase.value() != find::Phase::Closed
            || self.select_beginning;
        if !active {
            self.plan_dirty = false;
            return;
        }
        let list_stale = w
            .ui
            .follow
            .list()
            .visible_items()
            .is_some_and(|seen| seen.count != reader.plan.rows.len());
        if list_stale {
            self.plan_dirty = true;
        } else {
            self.plan_dirty = false;
            self.sync_modes(&reader, cx);
        }
    }

    fn did_update_widget(&mut self, old: &ModeActions, w: &ModeActions, _: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui) {
            self.ui = w.ui.clone();
            self.shown = None;
            self.plan_dirty = false;
            old.ui.copy_wish.attach(false);
            w.ui.copy_wish.attach(true);
            if let Some(wish) = &mut self.wish {
                wish.set(&w.ui.copy_wish.listenable());
            }
            if let Some(mark) = &mut self.mark {
                let browsing: Rc<dyn Listenable> = w.ui.modes.listenable();
                mark.set(&browsing);
            }
            if let Some(laid) = &mut self.laid {
                laid.set(&w.ui.follow.list().visible_items_listenable());
            }
            if let Some(follow) = &mut self.follow {
                follow.set(&w.ui.follow.listenable());
            }
            self.non_empty_tail = None;
            self.was_unseen = w.ui.follow.unseen();
        }
    }

    fn dispose(&mut self) {
        if self.wish.is_some() {
            self.ui.copy_wish.attach(false);
        }
        for listening in [
            &self.query,
            &self.wish,
            &self.mark,
            &self.laid,
            &self.resized,
            &self.text_laid,
            &self.follow,
        ]
        .into_iter()
        .flatten()
        {
            listening.cancel();
        }
    }

    fn update(&mut self, heard: Heard, w: &ModeActions, cx: &mut Cx<'_, Self>) -> Rebuild {
        let Some(reader) = self.reader(cx) else {
            return Rebuild::No;
        };
        match heard {
            Heard::Query => {
                if let Some(query) = &self.query {
                    query.handled();
                }
                refresh(&reader, cx);
                if reader.modes.find.needs_reapply() {
                    self.schedule_reapply(cx, false);
                }
            }
            Heard::Copy => {
                if let Some(wish) = &self.wish {
                    wish.handled();
                }
                if let Some(cutter) = w.ui.copy_wish.take() {
                    begin_copy(&reader, cx, cutter);
                }
            }
            Heard::Mark => {
                if let Some(mark) = &self.mark {
                    mark.handled();
                }
                let marked = w.ui.modes.selected().filter(|_| w.ui.modes.browsing());
                if marked != self.shown {
                    self.shown = marked;
                    if let Some(nth) = marked {
                        show_mark(&reader, cx, nth);
                    }
                }
            }
            Heard::Laid => {
                if let Some(laid) = &self.laid {
                    laid.handled();
                }
                if self.plan_dirty {
                    self.plan_dirty = false;
                    self.sync_modes(&reader, cx);
                } else if reader.modes.find.needs_reapply() {
                    let thread = read::<ThreadModel, _>(cx);
                    let _ = reader.host(&thread, |host| {
                        reader.modes.find.reapply(host, false, false)
                    });
                }
            }
            Heard::Resized => {
                if let Some(resized) = &self.resized {
                    resized.handled();
                }
                if reader.modes.find.phase.value() != find::Phase::Closed {
                    self.schedule_reapply(cx, true);
                }
            }
            Heard::TextLaid => {
                if let Some(text_laid) = &self.text_laid {
                    text_laid.handled();
                }
                if reader.modes.find.phase.value() != find::Phase::Closed {
                    let thread = read::<ThreadModel, _>(cx);
                    let _ = reader.host(&thread, |host| {
                        reader.modes.find.reapply(host, false, true)
                    });
                }
            }
            Heard::Follow => {
                if let Some(follow) = &self.follow {
                    follow.handled();
                }
                let unseen_now = w.ui.follow.unseen();
                let became_unseen = unseen_now && !self.was_unseen;
                let thread = read::<ThreadModel, _>(cx);
                let now = last_non_empty_tail(&thread);
                if became_unseen && w.ui.follow.held().is_none() {
                    let items = thread.transcript();
                    let tail_is_empty = items
                        .len()
                        .checked_sub(1)
                        .and_then(|idx| items.get(idx))
                        .is_some_and(|(_, item)| {
                            matches!(item, codex_tui_core::threads::Item::Agent { text, .. } if text.trim().is_empty())
                        });
                    let same_non_empty = self
                        .non_empty_tail
                        .as_ref()
                        .is_some_and(|before| now.as_ref().is_some_and(|now| before == now));
                    let visible_tail = now.as_ref().is_some_and(|(_, key, _)| {
                        reader
                            .plan
                            .position(&rtwk::Key::value(key.clone()))
                            .is_some_and(|row| {
                                w.ui
                                    .follow
                                    .list()
                                    .visible_items()
                                    .is_some_and(|seen| seen.contains(row) && seen.last_rows_below == 0)
                            })
                    });
                    if (tail_is_empty && same_non_empty) || visible_tail {
                        w.ui.follow.clear_unseen();
                    }
                }
                self.was_unseen = w.ui.follow.unseen();
                self.non_empty_tail = now;
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &ModeActions, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let reader = Reader::of(&w.ui, cx);
        let free = composer_free(cx, &w.ui, &reader.modes);
        Actions::new(w.child.clone())
            .action(CallbackAction::new(cx.callback_with::<FindIntent>(
                |s: &mut Self, _, cx| {
                    if !cx.key_repeat().is_repeat()
                        && let Some(reader) = s.reader(cx)
                    {
                        begin_find(&reader, cx, true);
                        if reader.modes.find.needs_reapply() {
                            s.schedule_reapply(cx, false);
                        }
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(cx.callback_with::<BareFindIntent>(
                |s: &mut Self, _, cx| {
                    if !cx.key_repeat().is_repeat()
                        && let Some(reader) = s.reader(cx)
                    {
                        begin_find(&reader, cx, false);
                        if reader.modes.find.needs_reapply() {
                            s.schedule_reapply(cx, false);
                        }
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(cx.callback_with::<FindVerbIntent>(
                |s: &mut Self, intent, cx| {
                    let once = matches!(intent.0, find::Verb::Accept | find::Verb::Cancel);
                    if (!once || !cx.key_repeat().is_repeat())
                        && let Some(reader) = s.reader(cx)
                    {
                        run_find(&reader, cx, intent.0);
                        if reader.modes.find.needs_reapply() {
                            s.schedule_reapply(cx, false);
                        }
                        if reader.modes.select.needs_land() {
                            s.schedule_select_land(cx, 5);
                        }
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(cx.callback_with::<ArrowExtendIntent>(
                |s: &mut Self, intent, cx| {
                    if let Some(reader) = s.reader(cx) {
                        extend_selection_arrow(&reader, cx, intent.0);
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(cx.callback_with::<FindPageIntent>(
                |s: &mut Self, intent, cx| {
                    if let Some(reader) = s.reader(cx) {
                        reader.modes.clear_retained();
                        reader.ui.follow.release();
                        let dir = intent.0;
                        if dir < 0 {
                            let at_top = reader
                                .ui
                                .follow
                                .scroll()
                                .try_position()
                                .map_or(true, |p| p.pixels() <= 3);
                            if at_top {
                                let thread = read::<ThreadModel, _>(cx);
                                if thread.can_load_history()
                                    && thread.history_state() != HistoryState::Loading
                                {
                                    let hs = hs(cx);
                                    cx.emit(&hs.load_history, thread.id().clone());
                                }
                            }
                        }
                        reader.ui.follow.page(i64::from(dir));
                    }
                    Rebuild::No
                },
            )))
            .action(when(
                CallbackAction::new(cx.callback_with::<SelectTranscriptIntent>(
                    |s: &mut Self, _, cx| {
                        if !cx.key_repeat().is_repeat()
                            && let Some(reader) = s.reader(cx)
                        {
                            begin_select(&reader, cx);
                        }
                        Rebuild::No
                    },
                )),
                free,
            ))
            .action(CallbackAction::new(cx.callback_with::<SelectVerbIntent>(
                |s: &mut Self, intent, cx| {
                    let once = !matches!(intent.0, select::Verb::Go(..) | select::Verb::RepeatFind(_));
                    if (!once || !cx.key_repeat().is_repeat())
                        && let Some(reader) = s.reader(cx)
                    {
                        s.select_beginning = run_select(&reader, cx, intent.0);
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(cx.callback_with::<CopyStepIntent>(
                |s: &mut Self, intent, cx| {
                    let once = matches!(intent.0, copy::Step::Copy | copy::Step::Leave);
                    if (!once || !cx.key_repeat().is_repeat())
                        && let Some(reader) = s.reader(cx)
                    {
                        run_copy(&reader, cx, intent.0);
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(
                cx.callback_with::<FocusActivityIntent>(|s: &mut Self, _, cx| {
                    if !cx.key_repeat().is_repeat()
                        && let Some(reader) = s.reader(cx)
                    {
                        focus_activity(&reader);
                    }
                    Rebuild::No
                }),
            ))
            .into()
    }
}

/// Searches again over the rows as they are now.
fn refresh<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>) {
    if reader.modes.find.phase.value() == find::Phase::Closed {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    let ((), older) = reader.host(&thread, |host| reader.modes.find.refresh(host));
    if older {
        let id = thread.id().clone();
        let hs = hs(cx);
        cx.emit(&hs.load_history, id);
    }
}

/// F3 / `/`: Find opens over the rows the reader sees; what was in focus lets go.
fn begin_find<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>, global: bool) {
    let thread = read::<ThreadModel, _>(cx);
    if reader.modes.mode.value() == Mode::Select && !reader.modes.select.in_find() {
        reader.doc(&thread, |doc| reader.modes.select.enter_find(doc));
    }
    let from_select = reader.modes.select.in_find();
    let reopening = reader.modes.find.phase.value() != find::Phase::Closed;
    if !reopening && !from_select {
        reader.modes.enter(Mode::Find);
    } else {
        reader.modes.mode.set_value(Mode::Find);
    }
    if global || from_select {
        reader.modes.find.show_footer.set_value(true);
    } else if !reopening {
        reader.modes.find.show_footer.set_value(false);
    }
    let ((), older) = reader.host(&thread, |host| reader.modes.find.begin(host));
    if older {
        let id = thread.id().clone();
        let hs = hs(cx);
        cx.emit(&hs.load_history, id);
    }
}

/// Syncs the parsed Markdown table grid (if any) for Select mode's current caret row.
fn sync_select_table<S: 'static>(reader: &Reader, thread: &ThreadModel, cx: &mut Cx<'_, S>) {
    let rendering = read::<TuiSettings, _>(cx).rendering;
    let width = usize::try_from(reader.modes.width.value()).unwrap_or(80);
    let seg = rtwk::text::segmenter_of(cx);
    reader.doc(thread, |doc| {
        let row = reader.modes.select.current_caret(doc).row;
        let grid = reader.plan.rows.get(row).and_then(|plan_row| {
            row_table(thread, row, plan_row, reader.cells, rendering, width, seg)
        });
        reader.modes.select.sync_row_table(doc, grid);
    });
}

fn match_land_byte(text: &str, start: usize) -> usize {
    if text.as_bytes().get(start) == Some(&b'\n') && start + 1 < text.len() {
        start + 1
    } else {
        start
    }
}

fn run_find<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>, verb: find::Verb) {
    let thread = read::<ThreadModel, _>(cx);
    if reader.modes.select.in_find() {
        match verb {
            find::Verb::Accept => {
                let ((), older) = reader.host(&thread, |host| {
                    if reader.modes.find.query.text().is_empty()
                        && let Some(prev) = reader.modes.select.last_query()
                    {
                        reader.modes.find.query.set_text(&prev);
                        reader.modes.find.refresh(host);
                    }
                    if let Some(m) = reader.modes.find.current_match() {
                        let query = reader.modes.find.query.text().to_string();
                        reader.modes.pin_found_disclosure();
                        let row_text = (host.doc.text)(m.row);
                        let byte = match_land_byte(&row_text, m.range.start);
                        reader.modes.select.set_last_query(query);
                        reader.modes.find.finish(host, false, false);
                        reader.modes.mode.set_value(Mode::Select);
                        reader
                            .modes
                            .select
                            .accept_find(host.doc, select::Caret { row: m.row, byte });
                        reader.ui.composer.node.request_focus();
                    }
                });
                if reader.modes.mode.value() == Mode::Select {
                    sync_select_table(reader, &thread, cx);
                }
                if older {
                    let hs = hs(cx);
                    cx.emit(&hs.load_history, thread.id().clone());
                }
                return;
            }
            find::Verb::Cancel => {
                let saved_retained = reader.modes.retained.value();
                let saved_held = reader.ui.follow.held();
                let _ = reader.host(&thread, |host| {
                    reader.modes.find.finish(host, true, false);
                    if !saved_retained.is_empty() {
                        reader.modes.retain(saved_retained);
                    }
                    if let Some(held) = saved_held {
                        reader.ui.follow.hold(held);
                    }
                    reader.modes.mode.set_value(Mode::Select);
                    reader.modes.select.cancel_find(host.doc);
                });
                sync_select_table(reader, &thread, cx);
                reader.ui.composer.node.request_focus();
                return;
            }
            find::Verb::Older | find::Verb::Newer => {}
        }
    }
    let (step, older) = reader.host(&thread, |host| reader.modes.find.run(host, verb));
    if let find::Step::Leave { latest } = step {
        reader.modes.leave();
        if latest {
            reader.ui.follow.jump_to_latest();
        }
        reader.ui.composer.node.request_focus();
    }
    if older {
        let id = thread.id().clone();
        let hs = hs(cx);
        cx.emit(&hs.load_history, id);
    }
}

/// `leader [`: the caret goes over the last line of the rows (not while Find is open).
fn begin_select<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>) {
    if reader.modes.find.phase.value() != find::Phase::Closed {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    let unit = reader.modes.select.mouse_unit.value();
    reader.modes.enter(Mode::Select);
    if !reader.doc(&thread, |doc| reader.modes.select.begin_with_unit(doc, unit)) {
        reader.modes.leave();
        return;
    }
    sync_select_table(reader, &thread, cx);
    // Retain any in-progress/mutable item at the caret row so live updates or opening Find from
    // select mode keep the selected revision stable.
    let row = reader.modes.select.caret.value().row;
    if let Some(plan_row) = reader.plan.rows.get(row) {
        let items = row_mutable_items(&thread, plan_row, &find::Disclosure::default());
        if !items.is_empty() {
            reader.modes.retain(items);
            if reader.ui.follow.at_tail() && reader.ui.follow.held().is_none() {
                reader.ui.follow.hold(plan_row.key());
            }
        }
    }
}

/// Runs a select-mode verb; returns `true` if `g`/`Ctrl+Home` is waiting for older history pages
/// to finish loading before landing on the first grapheme of the first row.
fn run_select<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>, verb: select::Verb) -> bool {
    let thread = read::<ThreadModel, _>(cx);
    if verb == select::Verb::Go(select::Motion::First, false)
        && thread.history_state() != HistoryState::Complete
    {
        history::to_beginning(cx, &reader.ui.follow);
        return true;
    }
    if verb == select::Verb::MarkTable {
        sync_select_table(reader, &thread, cx);
    }
    match reader.doc(&thread, |doc| reader.modes.select.run(doc, verb)) {
        select::Step::Moved => {
            sync_select_table(reader, &thread, cx);
        }
        select::Step::Copy {
            text,
            markdown,
            latest,
        } => {
            let held = reader.modes.area.has_selection();
            let settings = read::<TuiSettings, _>(cx);
            let mut job = CopyJob::selected(text, true, &settings, held);
            if let Some(md) = markdown {
                job = job.markdown(md);
            }
            copy(
                cx,
                &reader.modes,
                if latest { job.following() } else { job },
            );
            if latest {
                reader.modes.leave();
            } else if reader.modes.select.table_mark.value().is_none() {
                reader.modes.select.clear_mark(&reader.modes.area);
            }
        }
        select::Step::Leave => reader.modes.leave(),
        select::Step::Find => {
            // the caret and the mark stay held while Find opens over them
            reader.doc(&thread, |doc| reader.modes.select.enter_find(doc));
            reader.modes.mode.set_value(Mode::Find);
            reader.modes.find.show_footer.set_value(true);
            let ((), older) = reader.host(&thread, |host| reader.modes.find.begin(host));
            if older {
                let hs = hs(cx);
                cx.emit(&hs.load_history, thread.id().clone());
            }
        }
        select::Step::RepeatFind(newer) => {
            if let Some(query) = reader.modes.select.last_query() {
                reader.doc(&thread, |doc| {
                    let texts: Vec<String> = (0..doc.rows).map(|r| (doc.text)(r)).collect();
                    let found = find::scan(&texts, &query);
                    let cur = reader.modes.select.current_caret(doc);
                    let next = if newer {
                        found
                            .iter()
                            .find(|m| (m.row, m.range.start) > (cur.row, cur.byte))
                    } else {
                        found
                            .iter()
                            .rev()
                            .find(|m| (m.row, m.range.end) <= (cur.row, cur.byte))
                    };
                    if let Some(m) = next {
                        let byte = match_land_byte(&texts[m.row], m.range.start);
                        reader
                            .modes
                            .select
                            .land(doc, select::Caret { row: m.row, byte });
                    }
                });
            }
        }
    }
    false
}

/// Browsing marks the nth prompt: the list shows its row, the least that does (the reader does not
/// jump to the top of the list).
fn show_mark<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>, nth: usize) {
    let thread = read::<ThreadModel, _>(cx);
    let Some((key, _)) = nth_user(thread.transcript(), nth) else {
        return;
    };
    if let Some(row) = reader.plan.position(&rtwk::Key::value(key.clone())) {
        reader.ui.follow.list().ensure_index_visible(row);
    }
}

/// `/copy`: copy mode begins over the rows, a cursor on the last response (not while another
/// mode holds the keys).
fn begin_copy<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>, cutter: copy::Cutter) {
    if reader.modes.mode.value() != Mode::Reading {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    let list = reader.ui.follow.list();
    let doc = copy::Doc {
        transcript: thread.transcript(),
        plan: &reader.plan,
        list: &list,
        cwd: thread.screen_slots().chat.cwd.as_deref().unwrap_or(""),
    };
    reader.modes.enter(Mode::Copy);
    reader.modes.copy.begin(cutter, &doc);
    reader.ui.follow.jump_to_latest();
}

fn run_copy<S: State + 'static>(reader: &Reader, cx: &mut Cx<'_, S>, step: copy::Step) {
    let thread = read::<ThreadModel, _>(cx);
    let list = reader.ui.follow.list();
    let doc = copy::Doc {
        transcript: thread.transcript(),
        plan: &reader.plan,
        list: &list,
        cwd: thread.screen_slots().chat.cwd.as_deref().unwrap_or(""),
    };
    let keyed = reader.modes.copy.run(&doc, step);
    match keyed {
        copy::Keyed::Pass => {}
        copy::Keyed::Taken => reveal_copy_block(reader, &thread, cx),
        copy::Keyed::Copy { payload, whole } => {
            let settings = read::<TuiSettings, _>(cx);
            let job = CopyJob::selected(payload, true, &settings, false).following();
            let job = if whole { job.markdown_source() } else { job };
            copy(cx, &reader.modes, job);
            reader.modes.leave();
        }
        copy::Keyed::Leave => {
            reader.modes.leave();
            reader.ui.follow.jump_to_latest();
        }
    }
}

/// Positions a `Fill::Block` copy target inside the viewport's context band using the scroll
/// view's live dimensions (`ScrollController::try_position` + `request_viewport` render width).
fn reveal_copy_block<S: State + 'static>(
    reader: &Reader,
    thread: &ThreadModel,
    cx: &mut Cx<'_, S>,
) {
    let Some(target) = reader.modes.copy.current() else {
        return;
    };
    let copy::Fill::Block(block_idx) = target.fill else {
        return;
    };
    let Some(item) = target.item.as_ref() else {
        return;
    };
    let Some(row) = reader.plan.position(&rtwk::Key::value(item.clone())) else {
        return;
    };
    let list = reader.ui.follow.list();
    let height = reader
        .ui
        .follow
        .scroll()
        .try_position()
        .ok()
        .and_then(|p| usize::try_from(p.viewport_dimension()).ok())
        .unwrap_or(0);
    let Some(scroll_eid) = cx.global_key_element(&reader.ui.follow.scroll_key()) else {
        copy::reveal_row(&list, row);
        return;
    };
    let Some(metrics) = copy::block_metrics(thread.transcript(), &reader.plan, row) else {
        copy::reveal_row(&list, row);
        return;
    };
    if height == 0 {
        copy::reveal_row(&list, row);
        return;
    }
    let seg = rtwk::text::segmenter_of(cx);
    let _ = cx.request_viewport(
        move |viewport| {
            let width = viewport
                .render_object_of(scroll_eid)
                .map(|ro| usize::try_from(viewport.render_tree().size(ro).w).unwrap_or(0))
                .unwrap_or(0);
            if width > 0
                && let Some((first_row, last_row)) = metrics.span(block_idx, width, seg)
            {
                copy::reveal_block(&list, row, first_row, last_row, height);
            } else {
                copy::reveal_row(&list, row);
            }
            true
        },
        cx.callback_with(|_, _, _| Rebuild::No),
    );
}

/// What a key does to the selection the reader holds (oracle `handle_selection_key`): copy it (and
/// go back to the last row once it is delivered), or let it go.
pub(in crate::pages::session) fn selection<S: 'static>(
    modes: &TranscriptModes,
    cx: &mut Cx<'_, S>,
    key: Held,
) {
    if key == Held::Clear {
        modes.let_go();
        return;
    }
    let text = modes.area.text();
    if text.is_empty() {
        return;
    }
    let job = CopyJob::selected(text, true, &read::<TuiSettings, _>(cx), true);
    copy(
        cx,
        modes,
        if key == Held::CopyAndFollow {
            job.following()
        } else {
            job
        },
    );
}

/// Asks the host to copy what the reader selected: a selection of Markdown also offers the
/// words with their formatting (`markdown_copy::marked`); a PRIMARY publication is plain.
pub(in crate::pages::session) fn copy<S: 'static>(
    cx: &mut Cx<'_, S>,
    modes: &TranscriptModes,
    job: CopyJob,
) {
    let job = job.at(modes.epoch());
    let job = if matches!(job.destination, CopyDestination::Primary(_))
        || job.format != CopyFormat::PlainText
    {
        job
    } else {
        crate::pages::session::transcript::markdown_copy::marked(cx, &modes.area, job)
    };
    let hs = hs(cx);
    cx.emit(&hs.copy, job);
}

/// F4: the focus goes to the last fold of the plan, or leaves it. The details of the Ctrl+T
/// transcript are all open, nothing to fold there.
fn focus_activity(reader: &Reader) {
    if reader.ui.modes.detailed() {
        return;
    }
    reader
        .modes
        .activity
        .toggle(&reader.plan, &reader.ui.follow.list());
}

// -------------------------------------------------------------------------- the keys --

/// Which field a layer stands over.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// The composer's field: every mode that takes keys over it.
    Composer,
    /// Find's query while it is typed: Find's keys.
    Query,
    /// The field of a page that only reads (`ReaderBody`): the composer's layers, and the
    /// transcript's ends, which the field would take for its caret.
    Reader,
}

/// The keys of the modes over a field: each layer is an `EditingKeys` that raises its intent with
/// `KeyCx::invoke` when it takes a key.
#[derive(Clone)]
pub struct ModeKeys {
    pub ui: Rc<ThreadUi>,
    pub at: At,
    /// The chat is a pane of a workspace: its single keys come after every mode's.
    pub workspace: bool,
    pub child: AnyWidget,
}

impl PartialEq for ModeKeys {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.at == other.at
            && self.workspace == other.workspace
            && self.child == other.child
    }
}

impl_widget!(stateful eq ModeKeys);

/// Holds pending field-key browse-chord prefix state (`ValueNotifier`, no `Cell`).
pub struct ModeKeysState {
    pending_browse_chord: Rc<rtwk::foundation::ValueNotifier<Option<KeyPress>>>,
}

impl StatefulWidget for ModeKeys {
    type State = ModeKeysState;

    fn create_state(&self) -> ModeKeysState {
        ModeKeysState {
            pending_browse_chord: Rc::new(rtwk::foundation::ValueNotifier::new(None)),
        }
    }
}

/// What a layer reads.
#[derive(Clone)]
struct Env {
    at: At,
    ui: Rc<ThreadUi>,
    modes: TranscriptModes,
    overlay: OverlayController,
    keymap: Rc<Keymap>,
    focus: FocusManager,
    mouse: Option<MouseTracker>,
    offline: bool,
    pending_browse_chord: Rc<rtwk::foundation::ValueNotifier<Option<KeyPress>>>,
}

/// One mode's layer: mounted while `on`, it answers `take`.
struct Layer {
    on: fn(&Env) -> bool,
    take: fn(&Env, &KeyPress, KeyCx<'_>) -> bool,
}

/// The layers over the composer's field, nearest first.
const COMPOSER: [Layer; 9] = [
    Layer {
        on: |env| env.overlay.value() == Overlay::Presets,
        take: take_presets,
    },
    Layer {
        on: |env| env.modes.mode.value() == Mode::Find,
        take: take_paused,
    },
    Layer {
        on: |env| {
            env.modes.mode.value() == Mode::Find
                && env.modes.find.phase.value() == find::Phase::Reading
        },
        take: take_find,
    },
    Layer {
        on: |env| env.modes.mode.value() == Mode::Copy,
        take: take_copy,
    },
    Layer {
        on: |env| env.modes.mode.value() == Mode::Select,
        take: take_select,
    },
    Layer {
        on: |env| env.ui.modes.browsing(),
        take: take_browse,
    },
    Layer {
        on: |env| {
            env.modes.mode.value() == Mode::Reading
                && (env.modes.area.has_selection() || env.modes.point.value().is_some())
        },
        take: take_selection,
    },
    Layer {
        on: |env| env.ui.modes.detailed(),
        take: take_close_details,
    },
    Layer {
        on: |env| {
            env.at == At::Composer
                && env.offline
                && env.modes.mode.value() == Mode::Reading
                && !env.modes.area.has_selection()
        },
        take: take_offline_interrupt,
    },
];

/// The layers over Find's query while it is typed.
const QUERY: [Layer; 3] = [
    Layer {
        on: |_| true,
        take: take_paused,
    },
    Layer {
        on: |_| true,
        take: take_find,
    },
    Layer {
        on: |_| true,
        take: take_find_page,
    },
];

impl State for ModeKeysState {
    type Widget = ModeKeys;
    type Msg = ();

    fn update(&mut self, (): (), _: &ModeKeys, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &ModeKeys, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let modes = read::<TranscriptModes, _>(cx);
        let offline = if w.at == At::Composer
            && Provider::<SessionSlice>::maybe_of(cx, false).is_some()
            && Provider::<ScreenStates>::maybe_of(cx, false).is_some()
            && Provider::<ThreadModel>::maybe_of(cx, false).is_some()
        {
            let id = read::<ThreadModel, _>(cx).id().as_str().to_owned();
            let backend =
                select::<ScreenStates, BackendId, _>(cx, move |states| states.agents.owner_of(&id));
            select::<SessionSlice, bool, _>(cx, move |session| {
                matches!(
                    session.connections.get(&backend),
                    Some(ConnectionState::Reconnecting | ConnectionState::Disconnected)
                )
            })
        } else {
            false
        };
        let env = Env {
            at: w.at,
            ui: w.ui.clone(),
            modes: modes.as_ref().clone(),
            overlay: OverlayController::of(cx),
            keymap: crate::keymap::keymap(cx),
            focus: cx.focus_manager(),
            mouse: MouseTracker::of(cx),
            offline,
            pending_browse_chord: self.pending_browse_chord.clone(),
        };
        let at = w.at;
        let layers = match at {
            At::Composer | At::Reader => &COMPOSER[..],
            At::Query => &QUERY[..],
        };
        let listen = merged([
            modes.mode.clone(),
            modes.find.phase.clone(),
            Rc::new(crate::pages::session::transcript::modes::Held(
                modes.area.clone(),
            )),
            modes.point.clone(),
            env.overlay.listenable(),
            w.ui.modes.listenable(),
        ]);
        let (workspace, field) = (w.workspace, w.child.clone());
        let stack = ListenableBuilder::new(listen, move |_, field| {
            let field = field.cloned().unwrap_or_else(|| field_of(&env));
            let inside = match at {
                At::Composer | At::Reader => mount(&env, first, field),
                At::Query => field,
            };
            let layered = layers
                .iter()
                .filter(|layer| (layer.on)(&env))
                .fold(inside, |inner, layer| mount(&env, layer.take, inner));
            let layered = match at {
                // a page that only reads: the pager's own keys come after every mode's (a held
                // selection copies on Ctrl+C, which closes a pager)
                At::Reader => mount(&env, take_reader, layered),
                At::Composer if workspace => mount(&env, take_workspace, layered),
                At::Composer | At::Query => layered,
            };
            if at == At::Query {
                return layered;
            }
            let (chords, hints, label) = if env.modes.mode.value() == Mode::Select {
                (select_chords(&env.keymap), Vec::new(), "select-leader-chords")
            } else if env.ui.modes.browsing() {
                let (c, h) = browse_chords(&env.keymap);
                (c, h, "browse-leader-chords")
            } else {
                (Vec::new(), Vec::new(), "select-leader-chords")
            };
            let shortcuts = Shortcuts::new(chords, layered)
                .hints(hints)
                .sequence_timeout(None)
                .unmatched(UnmatchedKeys::Drop)
                .debug_label(label);
            Actions::new(shortcuts)
                .action(crate::pages::session::composer::chords::Cancel)
                .into()
        })
        .child(field);
        stack.into()
    }
}

/// Never reached: the builder always has its child.
fn field_of(_: &Env) -> AnyWidget {
    rtwk::layout::SizedBox::shrink().into()
}

/// `take` as a door of the field (not in a read-only field).
fn mount(
    env: &Env,
    take: fn(&Env, &KeyPress, KeyCx<'_>) -> bool,
    child: AnyWidget,
) -> AnyWidget {
    let controller = match env.at {
        At::Composer | At::Reader => env.ui.composer.text.clone(),
        At::Query => env.modes.find.query.clone(),
    };
    let env = env.clone();
    EditingKeys::new(
        yielding(move |_: &TextEditingController, key: &KeyPress, kcx| {
            !kcx.read_only && take(&env, key, kcx)
        }),
        child,
    )
    .controller(controller)
    .into()
}

/// The first layer: any other key between the two Escs ends the pair; never takes the key.
fn first(env: &Env, key: &KeyPress, _: KeyCx<'_>) -> bool {
    if !is_escape(key) {
        env.ui.modes.interrupt();
    }
    false
}

/// Local intent for bare pager `/` Find (keeps the unseen query bar in `ReaderBody`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BareFindIntent;
impl Intent for BareFindIntent {}

/// Local intent for extending a held mouse selection or clicked point with plain/shifted arrows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ArrowExtendIntent(CaretMove);
impl Intent for ArrowExtendIntent {}

/// Extends a held mouse selection or clicked transcript point by one arrow step, preserving the
/// display goal column across short lines.
fn extend_selection_arrow<S: 'static>(reader: &Reader, cx: &mut Cx<'_, S>, dir: CaretMove) {
    let backwards = reader.modes.take_backwards_drag();
    reader.modes.retire();
    let area = &reader.modes.area;
    if area.caret_selection() != CaretSelection::Exclusive {
        area.set_caret_selection(CaretSelection::Exclusive);
    }
    if area.caret().is_none() {
        area.enter_caret();
    }
    if backwards {
        area.swap_ends();
    }
    if !backwards && matches!(dir, CaretMove::Up | CaretMove::Down) {
        let thread = read::<ThreadModel, _>(cx);
        let segmenter = rtwk::text::segmenter_of(cx);
        let moved = reader.doc(&thread, |doc| {
            let anchor_pt = doc.area.anchor()?;
            let caret_pt = doc.area.caret()?;
            let (row, byte) = doc.list.item_of(caret_pt)?;
            let text = (doc.text)(row);
            let mut lines: Vec<(usize, usize)> = Vec::new();
            let mut start = 0;
            for (idx, ch) in text.char_indices() {
                if ch == '\n' {
                    lines.push((start, idx));
                    start = idx + 1;
                }
            }
            lines.push((start, text.len()));
            let line_idx = lines
                .iter()
                .position(|&(s, e)| byte >= s && byte <= e)
                .unwrap_or(0);
            let (l_start, l_end) = lines[line_idx];
            let clamped = byte.clamp(l_start, l_end);
            let cur_col = segmenter.width(&text[l_start..clamped]);
            let goal = reader.modes.select.arrow_goal.value().unwrap_or(cur_col);
            reader.modes.select.arrow_goal.set_value(Some(goal));
            let target_idx = if dir == CaretMove::Up {
                line_idx.checked_sub(1)?
            } else {
                (line_idx + 1 < lines.len()).then_some(line_idx + 1)?
            };
            let (t_start, t_end) = lines[target_idx];
            let target_byte = byte_at_column(&text[t_start..t_end], goal, segmenter) + t_start;
            let target_pt = doc.list.selection_point(row, target_byte)?;
            doc.area.select_between(anchor_pt, target_pt);
            Some(())
        });
        if moved.is_some() {
            return;
        }
    } else if !matches!(dir, CaretMove::Up | CaretMove::Down) {
        reader.modes.select.arrow_goal.set_value(None);
    }
    area.move_caret(dir, true);
}

/// Byte offset within `line` at display column `goal` (snapped to grapheme boundary, clamped to
/// `line.len()` when `line` is shorter than `goal`).
fn byte_at_column(line: &str, goal: usize, segmenter: crate::widgets::measure::Measure) -> usize {
    let buf = rtwk::editing::TextBuffer::new(line);
    let mut offset = 0;
    let mut col = 0;
    while offset < line.len() {
        if col >= goal {
            return offset;
        }
        let next = buf.character_end_after(offset);
        if next <= offset {
            break;
        }
        let w = segmenter.width(&line[offset..next]);
        if col + w > goal {
            return offset;
        }
        col += w;
        offset = next;
    }
    line.len()
}

/// Local intent for paging while Find is open: scrolls, releases any retained live revision, and
/// asks for older history when paging up at the top of a partial history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FindPageIntent(i32);
impl Intent for FindPageIntent {}

/// PageUp / PageDown while Find's query is being edited: scrolls the transcript and releases any
/// retained live revision without restarting or closing Find.
fn take_find_page(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if pressed(&env.keymap, GLOBAL_OPEN_TRANSCRIPT, key) {
        return true;
    }
    let dir = if pressed_fixed(TRANSCRIPT_PAGE_UP, key) {
        -1
    } else if pressed_fixed(TRANSCRIPT_PAGE_DOWN, key) {
        1
    } else {
        return false;
    };
    kcx.invoke(FindPageIntent(dir));
    true
}

/// The keys of a page that only reads: the transcript's ends, Ctrl+Home and Ctrl+End (the
/// composer's own keys do this where there is a composer), the pager's own keys (a composer
/// types them) and its Find key (`/`).
fn take_reader(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if pressed(&env.keymap, GLOBAL_FIND_TRANSCRIPT, key) {
        if !env.focus.key_repeat().is_repeat() {
            kcx.invoke(FindIntent);
        }
        return true;
    }
    if pressed(&env.keymap, PAGER_FIND, key) {
        if !env.focus.key_repeat().is_repeat() {
            kcx.invoke(BareFindIntent);
        }
        return true;
    }
    if let Some(to) = jump_of(key) {
        kcx.invoke(ScrollIntent(to));
        return true;
    }
    // the pager's own keys: the page has no composer to take them
    let Some((_, msg)) = pager::bindings(&env.keymap, false)
        .into_iter()
        .find(|(bound, _)| bound == key)
    else {
        return false;
    };
    if env.modes.mode.value() == Mode::Find
        && let pager::Msg::Pages(pages) = msg
    {
        kcx.invoke(FindPageIntent(i32::try_from(pages).unwrap_or(0)));
        return true;
    }
    let once = matches!(msg, pager::Msg::Close | pager::Msg::Action);
    if !once || !env.focus.key_repeat().is_repeat() {
        kcx.invoke(PagerIntent(msg));
    }
    true
}

/// The jump keys of the transcript: its beginning and its latest row.
fn jump_of(key: &KeyPress) -> Option<Scroll> {
    let any = |ids: [_; 2]| ids.into_iter().any(|id| pressed_fixed(id, key));
    if any([TRANSCRIPT_TOP, TRANSCRIPT_TOP_ALT]) {
        Some(Scroll::Top)
    } else if any([TRANSCRIPT_LATEST, TRANSCRIPT_LATEST_ALT]) {
        Some(Scroll::Latest)
    } else {
        None
    }
}

/// A workspace pane's single key, after every mode's.
fn take_workspace(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    let Some(msg) = side_pane::single(&env.keymap, key) else {
        return false;
    };
    if !env.focus.key_repeat().is_repeat() {
        kcx.invoke(WorkspaceIntent(msg));
    }
    true
}

/// The detailed transcript (Ctrl+T) closes on its close key, Esc aside (Esc is the page's ladder).
fn take_close_details(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if is_escape(key) || !pressed(&env.keymap, PAGER_CLOSE_TRANSCRIPT, key) {
        return false;
    }
    // Only suppress terminal-reported repeats here: two Ctrl+T presses within one frame
    // (`pager_nav::two_ctrl_t_presses_before_the_next_frame_keep_the_compact_position`) arrive
    // 1 ms apart as `KeyRepeat::Guessed` and must still toggle back to compact mode.
    if env.focus.key_repeat() != KeyRepeat::Reported {
        kcx.invoke(crate::pages::session::intents::CloseTranscriptIntent);
    }
    true
}

/// The presets menu takes its keys; any other closes it and goes on (`hud::Step::Other`).
fn take_presets(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if env.focus.key_repeat().is_repeat() {
        return true;
    }
    let step = hud::Step::of(key);
    if step.is_taken() {
        kcx.invoke(PresetsIntent(step));
        true
    } else {
        env.overlay.set_value(Overlay::None);
        false
    }
}

/// Esc Esc: the prompts are browsed; another key ends browsing and goes on to the composer.
fn take_browse(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if let Some(prefix) = env.pending_browse_chord.value() {
        env.pending_browse_chord.set_value(None);
        if let Some(step) = match_browse_chord(&env.keymap, &prefix, key) {
            if !env.focus.key_repeat().is_repeat() {
                kcx.invoke(BrowseIntent(step));
            }
            return true;
        }
        if is_escape(key) || *key == prefix {
            return true;
        }
    }
    if env
        .focus
        .key_path()
        .first()
        .is_some_and(rtwk::focus::FocusNode::holds_keys)
    {
        return false;
    }
    // prefixes of browsing/pager chords go on to `browse-leader-chords` without cancelling preview
    if browse_chord_prefixes(&env.keymap)
        .iter()
        .any(|prefix| prefix.accepts_press(key))
    {
        if is_field_chord_prefix(key) {
            env.pending_browse_chord.set_value(Some(key.clone()));
            return true;
        }
        return false;
    }
    match browse::key(&env.keymap, key) {
        Some(step) => {
            let once = matches!(
                step,
                browse::Browse::Confirm
                    | browse::Browse::Cancel
                    | browse::Browse::Details
                    | browse::Browse::Pager(pager::Msg::Close | pager::Msg::Action)
            );
            if !once || !env.focus.key_repeat().is_repeat() {
                kcx.invoke(BrowseIntent(step));
            }
            true
        }
        None => {
            if env.focus.key_repeat().is_repeat() {
                return true;
            }
            env.ui.modes.leave_browsing();
            false
        }
    }
}

/// While offline with no active modal/selection, Ctrl+C quits/interrupts directly instead of
/// clearing the saved composer draft (`offline_find_closes_before_the_next_ctrl_c_quits`).
fn take_offline_interrupt(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if !pressed(&env.keymap, INTERRUPT_OR_QUIT, key) {
        return false;
    }
    if !env.focus.key_repeat().is_repeat() {
        kcx.invoke(InterruptIntent);
    }
    true
}

/// What a key does to the selection the reader holds.
const HELD: &[(&[&str], Held)] = &[
    (COPY_KEYS, Held::Copy),
    (&["enter"], Held::CopyAndFollow),
    (&["escape"], Held::Clear),
];

/// What a key does to a manual selection held over Find's match: copy keys only, so Esc still
/// reaches Find (`Verb::Cancel`) and restores Find's match highlight.
const PAUSED_HELD: &[(&[&str], Held)] = &[
    (COPY_KEYS, Held::Copy),
    (&["enter"], Held::CopyAndFollow),
];

/// The reader's own range over Find's match (`FindController::paused`): its copy keys come before
/// Find's. Asked when the key comes: the area applies what it was asked for after the build that
/// mounted this layer, so the layers cannot say it when they are built.
fn take_paused(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if !env.modes.find.paused(&env.modes.area) {
        return false;
    }
    let Some(held) = meaning(PAUSED_HELD, key) else {
        return false;
    };
    if !env.focus.key_repeat().is_repeat() {
        kcx.invoke(SelectionIntent(held));
    }
    true
}

/// Plain or shifted arrow keys extend a held mouse selection or clicked transcript point.
const SELECTION_ARROWS: &[(&[&str], CaretMove)] = &[
    (&["left", "shift+left"], CaretMove::Left),
    (&["right", "shift+right"], CaretMove::Right),
    (&["up", "shift+up"], CaretMove::Up),
    (&["down", "shift+down"], CaretMove::Down),
];

/// What the reader holds while it reads, a range or the point of a click: its copy keys and Esc
/// (a point has nothing to copy: Ctrl+C goes on, Enter stays here, neither copied nor sent); plain
/// or shifted arrows extend it; a key that turns the transcript keeps it, any other lets it go and
/// goes on to the field (oracle `handle_selection_key`, `take_point`).
fn take_selection(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    let range = env.modes.area.has_selection();
    let point = env
        .modes
        .point
        .value()
        .is_some_and(|press| env.mouse.as_ref().map(MouseTracker::presses) == Some(press));
    if range || point {
        match meaning(HELD, key) {
            Some(Held::Copy) if !range => {}
            Some(held) => {
                if !env.focus.key_repeat().is_repeat() {
                    kcx.invoke(SelectionIntent(held));
                }
                return true;
            }
            None => {}
        }
        if let Some(dir) = meaning(SELECTION_ARROWS, key) {
            kcx.invoke(ArrowExtendIntent(dir));
            return true;
        }
    }
    let select_prefix = chords_of(&env.keymap, GLOBAL_SELECT_TRANSCRIPT)
        .iter()
        .any(|(prefix, _)| prefix.accepts_press(key));
    if !select_prefix
        && jump_of(key).is_none()
        && pager_key(key, &env.ui.composer.text).is_none()
    {
        env.modes.let_go();
    }
    false
}

/// F3 once a match is read, or while the query is typed.
fn take_find(_: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    let Some(verb) = find::command_of(key) else {
        return false;
    };
    kcx.invoke(FindVerbIntent(verb));
    true
}

/// `n` / `N` in select mode: repeats the last search accepted from Find inside select mode.
/// Kept separate from `select::KEYS` because repeating Find is the page's coordination of Find
/// and Select, not `SelectController`'s own key table.
const REPEAT_FIND: &[(&[&str], select::Verb)] = &[
    (&["n"], select::Verb::RepeatFind(false)),
    (&["shift+n"], select::Verb::RepeatFind(true)),
];

/// Leader chord bindings active in Select mode (`leader v` marks table cells).
fn select_chords(keymap: &Keymap) -> Vec<(String, AnyIntent)> {
    let mut pairs = Vec::new();
    let mut seen = Vec::new();
    for binding in keymap.bindings(GLOBAL_SELECT_TRANSCRIPT) {
        let codex_tui_core::keymap::Binding::Chord { prefix, .. } = binding else {
            continue;
        };
        let Some(prefix_name) =
            crate::keymap::name_of_binding(&codex_tui_core::keymap::Binding::Single(prefix))
        else {
            continue;
        };
        if seen.contains(&prefix_name) {
            continue;
        }
        seen.push(prefix_name.clone());
        let label = crate::keymap::stroke_label(&prefix);
        pairs.push((
            [prefix_name.as_str(), "v"].join(" "),
            AnyIntent::new(SelectVerbIntent(select::Verb::MarkTable)),
        ));
        pairs.push((
            [prefix_name.as_str(), "escape"].join(" "),
            AnyIntent::new(crate::pages::session::composer::chords::CancelChord {
                prefix_label: label.clone(),
            }),
        ));
        pairs.push((
            [prefix_name.as_str(), prefix_name.as_str()].join(" "),
            AnyIntent::new(crate::pages::session::composer::chords::CancelChord {
                prefix_label: label,
            }),
        ));
    }
    pairs
}

type BrowseChords = (Vec<(String, AnyIntent)>, Vec<(String, String)>);

/// Multi-key chords active while browsing prompts (`open_transcript`, `close_transcript`, and all
/// `pager.*` chords) with guide labels so holding a prefix reveals the pending completions.
fn browse_chords(keymap: &Keymap) -> BrowseChords {
    use crate::keymap::first_of_each;
    use crate::pages::session::composer::chords::{CancelChord, title};
    let mut pairs: Vec<(String, AnyIntent)> = Vec::new();
    let mut hints: Vec<(String, String)> = Vec::new();
    let mut prefixes: Vec<(String, String)> = Vec::new();
    let mut record_prefix = |binding: &codex_tui_core::keymap::Binding| {
        let codex_tui_core::keymap::Binding::Chord { prefix, .. } = *binding else {
            return;
        };
        let Some(prefix_name) =
            crate::keymap::name_of_binding(&codex_tui_core::keymap::Binding::Single(prefix))
        else {
            return;
        };
        if prefixes.iter().all(|(name, _)| *name != prefix_name) {
            prefixes.push((prefix_name, crate::keymap::stroke_label(&prefix)));
        }
    };
    for id in [GLOBAL_OPEN_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT] {
        for binding in keymap.bindings(id) {
            let codex_tui_core::keymap::Binding::Chord { .. } = binding else {
                continue;
            };
            let Some(seq) = crate::keymap::name_of_binding(&binding) else {
                continue;
            };
            record_prefix(&binding);
            hints.push((seq.clone(), title(id)));
            pairs.push((seq, AnyIntent::new(BrowseIntent(browse::Browse::Details))));
        }
    }
    for (id, seq, msg) in pager::chord_actions(keymap) {
        for binding in keymap.bindings(id) {
            record_prefix(&binding);
        }
        hints.push((seq.clone(), title(id)));
        pairs.push((seq, AnyIntent::new(BrowseIntent(browse::Browse::Pager(msg)))));
    }
    for (prefix_name, label) in prefixes {
        pairs.push((
            [prefix_name.as_str(), "escape"].join(" "),
            AnyIntent::new(CancelChord {
                prefix_label: label.clone(),
            }),
        ));
        pairs.push((
            [prefix_name.as_str(), prefix_name.as_str()].join(" "),
            AnyIntent::new(CancelChord {
                prefix_label: label,
            }),
        ));
    }
    (first_of_each(pairs), first_of_each(hints))
}

fn browse_chord_prefixes(keymap: &Keymap) -> Vec<rtwk::focus::KeyCombo> {
    let mut out = Vec::new();
    let mut add = |id: codex_tui_core::keymap::ActionId| {
        for (prefix, _) in chords_of(keymap, id) {
            if !out.contains(&prefix) {
                out.push(prefix);
            }
        }
    };
    add(GLOBAL_OPEN_TRANSCRIPT);
    add(PAGER_CLOSE_TRANSCRIPT);
    for (id, _, _) in pager::chord_actions(keymap) {
        add(id);
    }
    out
}

fn is_field_chord_prefix(key: &KeyPress) -> bool {
    !crate::keymap::holds_ctrl_or_alt(key) && !crate::keymap::holds_command_mod(key)
}

/// Owned fullscreen page height provided by `bottom_pane/page.rs`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::pages::session) struct PageHeight(pub i32);

/// Caps an open composer popup (`slash`/`mentions`) in an owned fullscreen transcript to the rows
/// left above the composer and bottom line so opening `/m` never shifts the composer caret.
pub(in crate::pages::session) fn cap_popup<S: 'static>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    status_on: bool,
    slot: AnyWidget,
) -> AnyWidget {
    use codex_tui_core::app::facts::TuiSettings;
    use codex_tui_core::app::{Session, SessionSlice};
    use rtwk::layout::{BoxConstraints, ConstrainedBox, UNBOUNDED};
    let Some(page_height) = Provider::<PageHeight>::maybe_of(cx, true) else {
        return slot;
    };
    let owned = select::<TuiSettings, bool, _>(cx, |s| s.transcript_owned);
    let starting = select::<SessionSlice, bool, _>(cx, |s| s.status == Session::Starting);
    let has_status =
        !starting && (status_on || read::<ThreadModel, _>(cx).screen_slots().chat.cwd.is_some());
    let popup_cap = (page_height.0 - 1 - i32::from(has_status)).max(3);
    let slash = ui.composer.slash.clone();
    let mentions = ui.composer.mentions.clone();
    let listen = Rc::new(<dyn Listenable>::merge([
        Some(slash.shown().clone() as Rc<dyn Listenable>),
        Some(mentions.session().clone() as Rc<dyn Listenable>),
    ]));
    ListenableBuilder::new(listen, move |_, child| {
        let Some(child) = child else {
            return SizedBox::shrink().into();
        };
        let max_height = if owned && (slash.is_open() || mentions.is_open()) {
            popup_cap
        } else {
            UNBOUNDED
        };
        ConstrainedBox::new(BoxConstraints::new(0, UNBOUNDED, 0, max_height), child.clone()).into()
    })
    .child(slot)
    .into()
}

fn match_browse_chord(
    keymap: &Keymap,
    prefix: &KeyPress,
    second: &KeyPress,
) -> Option<browse::Browse> {
    let matches_action = |id: codex_tui_core::keymap::ActionId| {
        chords_of(keymap, id)
            .into_iter()
            .any(|(p, c)| p.accepts_press(prefix) && c.accepts_press(second))
    };
    if matches_action(GLOBAL_OPEN_TRANSCRIPT) || matches_action(PAGER_CLOSE_TRANSCRIPT) {
        return Some(browse::Browse::Details);
    }
    for (id, _, msg) in pager::chord_actions(keymap) {
        if matches_action(id) {
            return Some(browse::Browse::Pager(msg));
        }
    }
    None
}

fn last_non_empty_tail(
    thread: &ThreadModel,
) -> Option<(
    codex_tui_core::ids::ThreadId,
    codex_tui_core::threads::ItemKey,
    u64,
)> {
    let items = thread.transcript();
    items
        .item_keys()
        .iter()
        .enumerate()
        .rev()
        .find_map(|(idx, key)| {
            let (_, item) = items.get(idx)?;
            if matches!(item, codex_tui_core::threads::Item::Agent { text, .. } if text.trim().is_empty())
            {
                return None;
            }
            Some((thread.id().clone(), key.clone(), items.item_revision(key)?))
        })
}

/// `leader [`: the caret over the transcript; a key of the mode ends here.
fn take_select(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    if pressed(&env.keymap, PAGER_FIND, key) {
        kcx.invoke(SelectVerbIntent(select::Verb::Find));
        return true;
    }
    let verb = meaning(select::KEYS, key)
        .filter(|v| *v != select::Verb::Find)
        .or_else(|| meaning(REPEAT_FIND, key))
        .or_else(|| pager_select_verb(&env.keymap, key));
    let Some(verb) = verb else {
        return false;
    };
    kcx.invoke(SelectVerbIntent(verb));
    true
}

/// Maps configured `pager.*` navigation keys to select-mode caret motions.
fn pager_select_verb(keymap: &Keymap, key: &KeyPress) -> Option<select::Verb> {
    let (_, msg) = pager::bindings(keymap, false)
        .into_iter()
        .find(|(bound, _)| bound == key)?;
    let motion = match msg {
        pager::Msg::Pages(n) if n < 0 => select::Motion::PageUp,
        pager::Msg::Pages(n) if n > 0 => select::Motion::PageDown,
        pager::Msg::HalfPages(n) if n < 0 => select::Motion::HalfUp,
        pager::Msg::HalfPages(n) if n > 0 => select::Motion::HalfDown,
        pager::Msg::Rows(n) if n < 0 => select::Motion::Up,
        pager::Msg::Rows(n) if n > 0 => select::Motion::Down,
        pager::Msg::Top => select::Motion::First,
        pager::Msg::Bottom => select::Motion::Last,
        _ => return None,
    };
    Some(select::Verb::Go(motion, false))
}

/// `/copy`: the mode's keys while it is on; PageUp and PageDown turn the transcript. Every other
/// key is the mode's and does nothing, so no text reaches the composer.
fn take_copy(env: &Env, key: &KeyPress, kcx: KeyCx<'_>) -> bool {
    let Some(step) = meaning(copy::KEYS, key) else {
        return true;
    };
    if step == copy::Step::Page {
        let Some(pages) = pager_key(key, &env.ui.composer.text) else {
            return false;
        };
        kcx.invoke(ScrollIntent(Scroll::Page(pages)));
        return true;
    }
    kcx.invoke(CopyStepIntent(step));
    true
}

// ------------------------------------------------------------------------- the reader --

/// What stands where the bottom pane does when the page only reads (`Presentation::Reader`: the
/// transcript alone, as the oracle's `transcript_view` tests drive it): the modes' footers, and a
/// field of no height that holds the focus, so the modes' keys have the field they are layers of.
#[derive(Clone)]
pub struct ReaderBody {
    pub ui: Rc<ThreadUi>,
}

impl PartialEq for ReaderBody {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
    }
}

impl_widget!(stateless eq ReaderBody);

impl StatelessWidget for ReaderBody {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let field = TextArea::new()
            .controller(self.ui.composer.text.clone())
            .focus_node(self.ui.composer.node.clone())
            .autofocus(true);
        let host = ModeKeys {
            ui: self.ui.clone(),
            at: At::Reader,
            workspace: false,
            child: field.into(),
        };
        let unseen: AnyWidget = crate::pages::session::transcript::footers::UnseenFindQuery {
            ui: Some(self.ui.clone()),
        }
        .into();
        let seen = crate::pages::session::transcript::footers::in_modes_with_margin(
            cx,
            SizedBox::shrink().into(),
            Some(self.ui.clone()),
            0,
        );
        let modes = read::<TranscriptModes, _>(cx);
        let history_state = select::<ThreadModel, HistoryState, _>(cx, ThreadModel::history_state);
        let history_row = history::pending(history_state).then(|| {
            crate::pages::session::transcript::footers::find_reading_history_row(cx, history_state)
        });
        let mode = modes.mode.clone();
        let show_footer = modes.find.show_footer.clone();
        let phase = modes.find.phase.clone();
        let listen = merged([mode.clone(), show_footer.clone(), phase.clone()]);
        let bottom = ListenableBuilder::new(listen, move |_, _| {
            let current = mode.value();
            if matches!(current, Mode::Select | Mode::Copy)
                || (current == Mode::Find && show_footer.value())
            {
                seen.clone()
            } else if current == Mode::Find
                && phase.value() == find::Phase::Reading
                && let Some(row) = &history_row
            {
                row.clone()
            } else {
                unseen.clone()
            }
        });
        let bottom = crate::pages::session::transcript::activity::ActivityFooter {
            activity: modes.activity.clone(),
            open: modes.open.clone(),
            margin: 0,
            normal: bottom.into(),
        };
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(SizedBox::new(None, Some(0), Some(host.into())))
            .child(bottom)
            .into()
    }
}
