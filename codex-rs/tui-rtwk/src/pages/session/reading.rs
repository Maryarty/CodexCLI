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

use rtwk::binding::InputListener;
use rtwk::editing::{EditingKeys, TextEditingController};
use rtwk::focus::{
    Actions, AnyIntent, CallbackAction, Focus, FocusManager, FocusNode, Intent, KeyCombo,
    KeyHandler, KeyPress, KeyRepeat, Shortcuts, UnmatchedKeys,
};
use rtwk::foundation::{Listenable, ListenableBuilder, Listening};
use rtwk::gestures::{CaretMove, CaretSelection, MouseTracker};
use rtwk::input::InputEvent;
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize, SizedBox};
use rtwk::provider::{Provider, read, select, watch};
use rtwk::{AnyWidget, Cx, Rebuild, Sender, State, StatefulWidget, StatelessWidget, impl_widget};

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
use crate::keymap::press::{is_escape, is_suspend, yielding};
use crate::keymap::{
    COPY_KEYS, chords_of, fixed_presses, meaning, pressed, pressed_fixed, presses,
};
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
    FIELD_DELETE_BACKWARD, FIELD_DELETE_FORWARD, INTERRUPT_OR_QUIT, TRANSCRIPT_LATEST,
    TRANSCRIPT_LATEST_ALT, TRANSCRIPT_PAGE_DOWN, TRANSCRIPT_PAGE_UP, TRANSCRIPT_TOP,
    TRANSCRIPT_TOP_ALT,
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
        use crate::pages::session::cells::text::{DEFAULT_CONTENT_INSET, content_inset};
        let width = usize::try_from(self.modes.width.value())
            .unwrap_or(80)
            .max(1);
        let inset = match self.plan.rows.get(row) {
            Some(Row::Cell { at, .. }) => at
                .first()
                .and_then(|a| thread.transcript().get(a.index))
                .map_or(DEFAULT_CONTENT_INSET, |(_, item)| content_inset(item)),
            _ => DEFAULT_CONTENT_INSET,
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
    /// The prompt marked, the nth, that the list was asked to show: a tick of the mode that
    /// moves nothing (the details, Esc) asks nothing more of the list.
    shown: Option<usize>,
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
            shown: None,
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
        }
        Rebuild::No
    }

    fn build(&self, w: &ModeActions, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let reader = Reader::of(&w.ui, cx);
        let free = composer_free(cx, &w.ui, &reader.modes);
        let overlay = OverlayController::of(cx);
        let mouse = MouseTracker::of(cx);
        let paused_modes = reader.modes.clone();
        let paused_swallow_modes = reader.modes.clone();
        let held_range_modes = reader.modes.clone();
        let held_range_swallow = reader.modes.clone();
        let held_any_modes = reader.modes.clone();
        let held_any_mouse = mouse.clone();
        let held_any_swallow_modes = reader.modes.clone();
        let held_any_swallow_mouse = mouse.clone();
        let arrow_modes = reader.modes.clone();
        let arrow_mouse = mouse;
        Actions::new(w.child.clone())
            .action(CallbackAction::new(cx.callback_with::<FindIntent>(
                |s: &mut Self, _, cx| {
                    if let Some(reader) = s.reader(cx) {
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
                    if let Some(reader) = s.reader(cx) {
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
                    if let Some(reader) = s.reader(cx) {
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
            .action(when(
                CallbackAction::new(cx.callback_with::<ArrowExtendIntent>(
                    |s: &mut Self, intent, cx| {
                        if let Some(reader) = s.reader(cx) {
                            extend_selection_arrow(&reader, cx, intent.0);
                        }
                        Rebuild::No
                    },
                )),
                move || selection_live(&arrow_modes, arrow_mouse.as_ref()),
            ))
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
                        if let Some(reader) = s.reader(cx) {
                            begin_select(&reader, cx);
                        }
                        Rebuild::No
                    },
                )),
                free,
            ))
            .action(CallbackAction::new(cx.callback_with::<SelectVerbIntent>(
                |s: &mut Self, intent, cx| {
                    if let Some(reader) = s.reader(cx) {
                        s.select_beginning = run_select(&reader, cx, intent.0);
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(cx.callback_with::<CopyStepIntent>(
                |s: &mut Self, intent, cx| {
                    if let Some(reader) = s.reader(cx) {
                        run_copy(&reader, cx, intent.0);
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(
                cx.callback_with::<FocusActivityIntent>(|s: &mut Self, _, cx| {
                    if let Some(reader) = s.reader(cx) {
                        focus_activity(&reader);
                    }
                    Rebuild::No
                }),
            ))
            .action(CallbackAction::new(
                cx.callback_with::<InterruptPrimeIntent>(|s: &mut Self, _, _| {
                    s.ui.modes.interrupt();
                    Rebuild::No
                }),
            ))
            .action(CallbackAction::new(
                cx.callback_with::<DismissPresetsIntent>(move |_, _, _| {
                    dismiss_presets(&overlay);
                    Rebuild::No
                }),
            ))
            .action(CallbackAction::new(
                cx.callback_with::<LeaveBrowsingIntent>(|s: &mut Self, _, _| {
                    s.ui.modes.leave_browsing();
                    Rebuild::No
                }),
            ))
            .action(when(
                CallbackAction::new(cx.callback_with::<PausedSelectionIntent>(
                    |s: &mut Self, intent, cx| {
                        if let Some(reader) = s.reader(cx) {
                            selection(&reader.modes, cx, intent.0);
                        }
                        Rebuild::No
                    },
                )),
                move || paused_modes.find.paused(&paused_modes.area),
            ))
            .action(when(
                CallbackAction::new(cx.callback_with::<PausedSwallowIntent>(|_, _, _| Rebuild::No)),
                move || paused_swallow_modes.find.paused(&paused_swallow_modes.area),
            ))
            .action(when(
                CallbackAction::new(cx.callback_with::<HeldCopyIntent>(|s: &mut Self, _, cx| {
                    if let Some(reader) = s.reader(cx) {
                        selection(&reader.modes, cx, Held::Copy);
                    }
                    Rebuild::No
                })),
                move || held_range_modes.area.has_selection(),
            ))
            .action(when(
                CallbackAction::new(cx.callback_with::<HeldRangeSwallowIntent>(|_, _, _| {
                    Rebuild::No
                })),
                move || held_range_swallow.area.has_selection(),
            ))
            .action(when(
                CallbackAction::new(cx.callback_with::<HeldPointIntent>(
                    |s: &mut Self, intent, cx| {
                        if let Some(reader) = s.reader(cx) {
                            selection(&reader.modes, cx, intent.0);
                        }
                        Rebuild::No
                    },
                )),
                move || selection_live(&held_any_modes, held_any_mouse.as_ref()),
            ))
            .action(when(
                CallbackAction::new(cx.callback_with::<HeldAnySwallowIntent>(|_, _, _| {
                    Rebuild::No
                })),
                move || selection_live(&held_any_swallow_modes, held_any_swallow_mouse.as_ref()),
            ))
            .action(CallbackAction::new(cx.callback_with::<CloseDetailsIntent>(
                |_, _, cx| {
                    if cx.key_repeat() != KeyRepeat::Reported {
                        let _ = Actions::maybe_invoke(
                            cx,
                            &AnyIntent::new(crate::pages::session::intents::CloseTranscriptIntent),
                        );
                    }
                    Rebuild::No
                },
            )))
            .action(CallbackAction::new(
                cx.callback_with::<SwallowRepeatIntent>(|_, _, _| Rebuild::No),
            ))
            .into()
    }
}

/// Closes the presets overlay if it is currently open.
fn dismiss_presets(overlay: &OverlayController) {
    if overlay.value() == Overlay::Presets {
        overlay.set_value(Overlay::None);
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

/// Which surface a layer stands over.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// The composer's field: every mode that takes keys over it.
    Composer,
    /// Find's query while it is typed: Find's keys.
    Query,
    /// A page that only reads (`ReaderBody`): native `Focus` + `Shortcuts` layers, no text field.
    Reader,
}

/// The keys of the modes over a field or bare reader: native `Focus` + `Shortcuts` layers for
/// [`At::Reader`], and pure intent-raising `EditingKeys` layers over [`At::Composer`] /
/// [`At::Query`] where a text field would otherwise consume plain characters.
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

/// A side-effect requested by a fallthrough key, executed via `ModeActions` intents rather than
/// mutating state inside `EditingKeys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallthrough {
    InterruptPrime,
    DismissPresets,
    LeaveBrowsing,
    ClearSelection,
}

/// Messages delivered to [`ModeKeysState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModeKeyMsg {
    /// Passing focus hook: flushes any queued [`Fallthrough`] before a key reaches ancestors.
    Drain,
    /// Runs a fallthrough intent on `ModeActions`.
    Fallthrough(Fallthrough),
    /// Unmatched key while the presets overlay is open on a bare reader.
    PresetsOther,
    /// Unmatched key while browsing prompts on a bare reader.
    BrowseOther,
    /// Browsing, reader mode, overlay, or selection changed: sync focus between browsing and field.
    BrowseSync,
    /// Unmatched plain text while browsing: exit browsing, return focus to composer, and insert it.
    LeaveAndType(String),
    /// Unmatched editing key (Backspace/Delete) while browsing: exit browsing and focus composer.
    LeaveEditing,
}

/// Holds the channel used by `EditingKeys` fallthrough layers so state mutations always go
/// through `ModeActions` intents, plus the focus node and listener used when prompt browsing
/// routes keys through `Shortcuts`.
pub struct ModeKeysState {
    fallthrough: Option<Sender<Fallthrough>>,
    browse_focus: FocusNode,
    browse_watch: Option<Listening>,
}

impl StatefulWidget for ModeKeys {
    type State = ModeKeysState;

    fn create_state(&self) -> ModeKeysState {
        ModeKeysState {
            fallthrough: None,
            browse_focus: FocusNode::new(),
            browse_watch: None,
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
    fallthrough: Option<Sender<Fallthrough>>,
}

/// Whether prompt browsing owns keyboard routing (`Shortcuts` + `Actions`) above the composer.
fn browse_active(ui: &ThreadUi, modes: &TranscriptModes, overlay: &OverlayController) -> bool {
    ui.modes.browsing()
        && modes.mode.value() == Mode::Reading
        && overlay.value() == Overlay::None
        && !modes.area.has_selection()
        && modes.point.value().is_none()
}

/// Repeat policy for an `EditingKeys` key match (centralized in `mount`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Repeat {
    Allow,
    Once,
    /// Suppress only terminal-reported repeats so rapid `Ctrl+T` double-presses still toggle.
    IgnoreReported,
}

/// Pure outcome of inspecting a key in an `EditingKeys` layer.
enum KeyOutcome {
    Pass,
    PassWith { msg: Fallthrough, repeat: Repeat },
    Swallow,
    Invoke { intent: AnyIntent, repeat: Repeat },
}

/// One mode's `EditingKeys` layer: mounted while `on`, it returns a pure [`KeyOutcome`].
struct Layer {
    on: fn(&Env) -> bool,
    take: fn(&Env, &KeyPress) -> KeyOutcome,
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
        on: |env| browse_active(&env.ui, &env.modes, &env.overlay),
        take: take_browse_before_focus,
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

fn dispatch_fallthrough<S: 'static>(cx: &mut Cx<'_, S>, msg: Fallthrough) {
    match msg {
        Fallthrough::InterruptPrime => {
            let _ = Actions::maybe_invoke(cx, &AnyIntent::new(InterruptPrimeIntent));
        }
        Fallthrough::DismissPresets => {
            let _ = Actions::maybe_invoke(cx, &AnyIntent::new(DismissPresetsIntent));
        }
        Fallthrough::LeaveBrowsing => {
            let _ = Actions::maybe_invoke(cx, &AnyIntent::new(LeaveBrowsingIntent));
        }
        Fallthrough::ClearSelection => {
            let _ = Actions::maybe_invoke(cx, &AnyIntent::new(SelectionIntent(Held::Clear)));
        }
    }
}

impl ModeKeysState {
    fn browse_listenable<S: 'static>(ui: &Rc<ThreadUi>, cx: &mut Cx<'_, S>) -> Rc<dyn Listenable> {
        let modes = read::<TranscriptModes, _>(cx);
        let overlay = OverlayController::of(cx);
        merged([
            modes.mode.clone(),
            Rc::new(crate::pages::session::transcript::modes::Held(
                modes.area.clone(),
            )),
            modes.point.clone(),
            overlay.listenable(),
            ui.modes.listenable(),
        ])
    }

    fn sync_browse_focus(&self, w: &ModeKeys, cx: &mut Cx<'_, Self>) {
        if w.at != At::Composer {
            return;
        }
        let modes = read::<TranscriptModes, _>(cx);
        let overlay = OverlayController::of(cx);
        if browse_active(&w.ui, &modes, &overlay) {
            if !self.browse_focus.has_primary_focus() {
                self.browse_focus.request_focus();
            }
        } else if self.browse_focus.has_primary_focus() && modes.mode.value() != Mode::Find {
            w.ui.composer.node.request_focus();
        }
    }
}

/// Passing / swallowing key handlers constructed in `ModeKeysState::build` for `At::Reader`.
#[derive(Clone)]
struct ReaderHandlers {
    interrupt_prime: KeyHandler,
    presets_other: KeyHandler,
    browse_other: KeyHandler,
    selection_other: KeyHandler,
    copy_swallow: KeyHandler,
}

impl State for ModeKeysState {
    type Widget = ModeKeys;
    type Msg = ModeKeyMsg;

    fn init_state(&mut self, _: &ModeKeys, cx: &mut Cx<'_, Self>) {
        self.fallthrough = Some(cx.channel_with(|_, _, msg: Fallthrough, cx| {
            dispatch_fallthrough(cx, msg);
            Rebuild::No
        }));
    }

    fn did_change_dependencies(&mut self, w: &ModeKeys, cx: &mut Cx<'_, Self>) {
        if w.at == At::Composer && self.browse_watch.is_none() {
            let listen = Self::browse_listenable(&w.ui, cx);
            self.browse_watch = Some(Listening::new(cx, listen, ModeKeyMsg::BrowseSync));
        }
        self.sync_browse_focus(w, cx);
    }

    fn did_update_widget(&mut self, old: &ModeKeys, w: &ModeKeys, cx: &mut Cx<'_, Self>) {
        if !Rc::ptr_eq(&old.ui, &w.ui)
            && let Some(watch) = &mut self.browse_watch
        {
            let listen = Self::browse_listenable(&w.ui, cx);
            watch.set(&listen);
        }
        self.sync_browse_focus(w, cx);
    }

    fn dispose(&mut self) {
        if let Some(watch) = self.browse_watch.take() {
            watch.cancel();
        }
        self.browse_focus.dispose();
    }

    fn update(&mut self, msg: ModeKeyMsg, w: &ModeKeys, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            ModeKeyMsg::Drain => {}
            ModeKeyMsg::Fallthrough(f) => dispatch_fallthrough(cx, f),
            ModeKeyMsg::PresetsOther => {
                if !cx.key_repeat().is_repeat() {
                    dispatch_fallthrough(cx, Fallthrough::DismissPresets);
                }
            }
            ModeKeyMsg::BrowseOther => {
                if !cx.key_repeat().is_repeat() {
                    dispatch_fallthrough(cx, Fallthrough::LeaveBrowsing);
                }
            }
            ModeKeyMsg::BrowseSync => {
                if let Some(watch) = &self.browse_watch {
                    watch.handled();
                }
                self.sync_browse_focus(w, cx);
            }
            ModeKeyMsg::LeaveAndType(text) => {
                if !cx.key_repeat().is_repeat() {
                    dispatch_fallthrough(cx, Fallthrough::LeaveBrowsing);
                    w.ui.composer.node.request_focus();
                    w.ui.composer.text.insert(&text);
                }
            }
            ModeKeyMsg::LeaveEditing => {
                if !cx.key_repeat().is_repeat() {
                    dispatch_fallthrough(cx, Fallthrough::LeaveBrowsing);
                    w.ui.composer.node.request_focus();
                }
            }
        }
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
        let keymap = crate::keymap::keymap(cx);
        let env = Env {
            at: w.at,
            ui: w.ui.clone(),
            modes: modes.as_ref().clone(),
            overlay: OverlayController::of(cx),
            keymap: keymap.clone(),
            focus: cx.focus_manager(),
            mouse: MouseTracker::of(cx),
            offline,
            fallthrough: self.fallthrough.clone(),
        };
        let at = w.at;
        let drain_key = cx.keys(|_| Some(ModeKeyMsg::Drain)).passing();
        let reader_handlers = (at == At::Reader).then(|| {
            let browse_km = keymap.clone();
            let sel_km = keymap.clone();
            let sel_text = w.ui.composer.text.clone();
            ReaderHandlers {
                interrupt_prime: cx
                    .keys(|k| {
                        (!is_escape(&k))
                            .then_some(ModeKeyMsg::Fallthrough(Fallthrough::InterruptPrime))
                    })
                    .passing(),
                presets_other: cx.keys(|_| Some(ModeKeyMsg::PresetsOther)).passing(),
                browse_other: cx
                    .keys(move |k| {
                        (!is_browse_chord_prefix(&browse_km, &k)).then_some(ModeKeyMsg::BrowseOther)
                    })
                    .passing(),
                selection_other: cx
                    .keys(move |k| {
                        let select_prefix = chords_of(&sel_km, GLOBAL_SELECT_TRANSCRIPT)
                            .iter()
                            .any(|(prefix, _)| prefix.accepts_press(&k));
                        (!select_prefix
                            && jump_of(&k).is_none()
                            && pager_key(&k, &sel_text).is_none())
                        .then_some(ModeKeyMsg::Fallthrough(Fallthrough::ClearSelection))
                    })
                    .passing(),
                copy_swallow: cx.keys(|k| (!is_suspend(&k)).then_some(ModeKeyMsg::Drain)),
            }
        });
        let listen = merged([
            modes.mode.clone(),
            modes.find.phase.clone(),
            modes.find.manual_selection.clone(),
            Rc::new(crate::pages::session::transcript::modes::Held(
                modes.area.clone(),
            )),
            modes.point.clone(),
            env.overlay.listenable(),
            w.ui.modes.listenable(),
        ]);
        let (workspace, field) = (w.workspace, w.child.clone());
        let browse_focus = self.browse_focus.clone();
        let exit_focus = self.browse_focus.clone();
        let browse_exit = cx.keys(move |key: KeyPress| {
            if !exit_focus.has_primary_focus() {
                return None;
            }
            if !crate::keymap::holds_ctrl_or_alt(&key)
                && !crate::keymap::holds_command_mod(&key)
                && let Some(text) = key.text()
            {
                return Some(ModeKeyMsg::LeaveAndType(text.to_owned()));
            }
            if pressed_fixed(FIELD_DELETE_BACKWARD, &key)
                || pressed_fixed(FIELD_DELETE_FORWARD, &key)
            {
                return Some(ModeKeyMsg::LeaveEditing);
            }
            None
        });
        let stack = ListenableBuilder::new(listen, move |_, field| {
            let field = field.cloned().unwrap_or_else(|| field_of(&env));
            if let Some(handlers) = &reader_handlers {
                let layered = reader_layers(&env, handlers, field);
                return mount_chords(&env, layered);
            }
            let layers = match at {
                At::Composer => &COMPOSER[..],
                At::Query => &QUERY[..],
                At::Reader => unreachable!(),
            };
            let inside = match at {
                At::Composer => mount(&env, first, field),
                At::Query => field,
                At::Reader => unreachable!(),
            };
            let layered = layers
                .iter()
                .filter(|layer| (layer.on)(&env))
                .fold(inside, |inner, layer| mount(&env, layer.take, inner));
            let layered = if at == At::Composer && workspace {
                mount(&env, take_workspace, layered)
            } else {
                layered
            };
            // Flush any queued fallthrough intent before an unconsumed key reaches ancestor
            // Shortcuts (`chat_keys` / `leader` / `session-page`).
            let layered: AnyWidget = if at == At::Composer {
                Focus::new(layered)
                    .skip_traversal(true)
                    .on_key(drain_key.clone())
                    .into()
            } else {
                layered
            };
            if at == At::Query {
                return layered;
            }
            let focused: AnyWidget = Focus::new(layered)
                .focus_node(browse_focus.clone())
                .skip_traversal(true)
                .can_request_focus(true)
                .into();
            let browsing = browse_active(&env.ui, &env.modes, &env.overlay);
            let (once_singles, repeat_singles) = if browsing {
                browse_singles(&env.keymap)
            } else {
                (Vec::new(), Vec::new())
            };
            let with_chords = mount_chords(&env, focused);
            let with_once = Shortcuts::new(once_singles, with_chords)
                .include_repeats(false)
                .debug_label("browse-once");
            let with_scroll =
                Shortcuts::new(repeat_singles, with_once).debug_label("browse-scroll");
            Focus::new(with_scroll)
                .skip_traversal(true)
                .can_request_focus(false)
                .on_key(browse_exit.clone())
                .into()
        })
        .child(field);
        if at != At::Composer {
            return stack.into();
        }
        let paste_ui = w.ui.clone();
        let paste_focus = self.browse_focus.clone();
        InputListener::new(stack, move |event| {
            if paste_focus.has_primary_focus()
                && let InputEvent::Paste(paste) = event
            {
                paste_ui.modes.leave_browsing();
                paste_ui.composer.node.request_focus();
                if !paste_ui.composer.draft.paste(&paste.text) {
                    paste_ui.composer.text.insert(&paste.text);
                }
                return true;
            }
            false
        })
        .into()
    }
}

fn mount_chords(env: &Env, child: AnyWidget) -> AnyWidget {
    let browsing = browse_active(&env.ui, &env.modes, &env.overlay);
    let (chords, hints, label) = if env.modes.mode.value() == Mode::Select {
        (
            select_chords(&env.keymap),
            Vec::new(),
            "select-leader-chords",
        )
    } else if browsing {
        let (c, h) = browse_chords(&env.keymap);
        (c, h, "browse-leader-chords")
    } else {
        (Vec::new(), Vec::new(), "select-leader-chords")
    };
    let shortcuts = Shortcuts::new(chords, child)
        .hints(hints)
        .sequence_timeout(None)
        .unmatched(UnmatchedKeys::Drop)
        .include_repeats(false)
        .debug_label(label);
    Actions::new(shortcuts)
        .action(crate::pages::session::composer::chords::Cancel)
        .into()
}

/// Never reached: the builder always has its child.
fn field_of(_: &Env) -> AnyWidget {
    rtwk::layout::SizedBox::shrink().into()
}

/// `take` as a door of the field (not in a read-only field): enforces the layer's [`Repeat`]
/// policy in one place and routes fallthroughs through `ModeKeysState`'s channel.
fn mount(
    env: &Env,
    take: fn(&Env, &KeyPress) -> KeyOutcome,
    child: AnyWidget,
) -> AnyWidget {
    let controller = match env.at {
        At::Composer | At::Reader => env.ui.composer.text.clone(),
        At::Query => env.modes.find.query.clone(),
    };
    let env = env.clone();
    EditingKeys::new(
        yielding(move |_: &TextEditingController, key: &KeyPress, kcx| {
            if kcx.read_only {
                return false;
            }
            let repeat_state = env.focus.key_repeat();
            let allowed = |policy: Repeat| match policy {
                Repeat::Allow => true,
                Repeat::Once => !repeat_state.is_repeat(),
                Repeat::IgnoreReported => repeat_state != KeyRepeat::Reported,
            };
            match take(&env, key) {
                KeyOutcome::Pass => false,
                KeyOutcome::PassWith { msg, repeat } => {
                    if !allowed(repeat) {
                        return true;
                    }
                    if let Some(tx) = &env.fallthrough {
                        let _ = tx.send(msg);
                    }
                    false
                }
                KeyOutcome::Swallow => true,
                KeyOutcome::Invoke { intent, repeat } => {
                    if allowed(repeat) {
                        kcx.invoke(intent);
                    }
                    true
                }
            }
        }),
        child,
    )
    .controller(controller)
    .into()
}

type ComboBindings = Vec<(KeyCombo, AnyIntent)>;

/// Deduplicates `(KeyCombo, AnyIntent, once)` preserving first-seen priority, then splits into
/// `(repeating, once)` for native `Shortcuts` + `Shortcuts::include_repeats(false)` layers.
fn split_combos(entries: Vec<(KeyCombo, AnyIntent, bool)>) -> (ComboBindings, ComboBindings) {
    let mut seen = Vec::new();
    let mut repeating = Vec::new();
    let mut once = Vec::new();
    for (combo, intent, is_once) in entries {
        if !seen.contains(&combo) {
            seen.push(combo);
            if is_once {
                once.push((combo, intent));
            } else {
                repeating.push((combo, intent));
            }
        }
    }
    (repeating, once)
}

/// Wraps `child` with repeating `Shortcuts`, non-repeating `Shortcuts::include_repeats(false)`,
/// and an outer repeat-absorbing `Shortcuts` so held repeats of one-shot keys never bubble past
/// the mode to outer repeating layers (`session-page`).
fn mount_reader_shortcuts(
    repeating: Vec<(KeyCombo, AnyIntent)>,
    once: Vec<(KeyCombo, AnyIntent)>,
    swallow_intent: AnyIntent,
    label_rep: &'static str,
    label_once: &'static str,
    mut child: AnyWidget,
) -> AnyWidget {
    if !repeating.is_empty() {
        child = Shortcuts::combos(repeating, child)
            .debug_label(label_rep)
            .into();
    }
    if !once.is_empty() {
        let swallow: Vec<(KeyCombo, AnyIntent)> = once
            .iter()
            .map(|(combo, _)| (*combo, swallow_intent.clone()))
            .collect();
        child = Shortcuts::combos(once, child)
            .include_repeats(false)
            .debug_label(label_once)
            .into();
        child = Shortcuts::combos(swallow, child)
            .debug_label(label_once)
            .into();
    }
    child
}

fn parsed_combos(names: &[&str]) -> Vec<KeyCombo> {
    names
        .iter()
        .filter_map(|name| KeyCombo::parse(name).ok())
        .collect()
}

fn reader_presets_bindings() -> Vec<(KeyCombo, AnyIntent, bool)> {
    use codex_tui_core::keymap::fixed;
    let mut out = Vec::new();
    for (id, step) in [
        (fixed::DISMISS, hud::Step::Close),
        (fixed::ENTER, hud::Step::Hold),
        (fixed::QUICK_NEW, hud::Step::New),
        (fixed::QUICK_SETTINGS, hud::Step::Settings),
        (fixed::QUICK_EDIT, hud::Step::Edit),
        (fixed::QUICK_DELETE, hud::Step::Delete),
    ] {
        for press in fixed_presses(id) {
            out.push((KeyCombo::of(press), AnyIntent::new(PresetsIntent(step)), true));
        }
    }
    for (slot, press) in fixed_presses(fixed::QUICK_SLOT).into_iter().enumerate() {
        if let Ok(slot) = u8::try_from(slot) {
            out.push((
                KeyCombo::of(press),
                AnyIntent::new(PresetsIntent(hud::Step::Slot(slot))),
                true,
            ));
        }
    }
    out
}

fn is_browse_once(step: &browse::Browse) -> bool {
    matches!(
        step,
        browse::Browse::Confirm
            | browse::Browse::Cancel
            | browse::Browse::Details
            | browse::Browse::Pager(pager::Msg::Close | pager::Msg::Action)
    )
}

fn reader_browse_bindings(keymap: &Keymap) -> Vec<(KeyCombo, AnyIntent, bool)> {
    browse::singles(keymap)
        .into_iter()
        .filter_map(|(name, step)| {
            let combo = KeyCombo::parse(&name).ok()?;
            (!is_browse_chord_prefix(keymap, &combo.press())).then(|| {
                let once = is_browse_once(&step);
                (combo, AnyIntent::new(BrowseIntent(step)), once)
            })
        })
        .collect()
}

/// Native `Focus` + `Shortcuts::include_repeats(false)` layers for `At::Reader` (no dummy
/// `TextArea` or `EditingKeys`).
fn reader_layers(env: &Env, handlers: &ReaderHandlers, child: AnyWidget) -> AnyWidget {
    let mut layer: AnyWidget = Focus::new(child)
        .skip_traversal(true)
        .on_key(handlers.interrupt_prime.clone())
        .into();

    if env.overlay.value() == Overlay::Presets {
        let (rep, once) = split_combos(reader_presets_bindings());
        layer = mount_reader_shortcuts(
            rep,
            once,
            AnyIntent::new(SwallowRepeatIntent),
            "reader-presets",
            "reader-presets-once",
            layer,
        );
        layer = Focus::new(layer)
            .skip_traversal(true)
            .on_key(handlers.presets_other.clone())
            .into();
    }

    if env.modes.mode.value() == Mode::Find {
        let mut paused = Vec::new();
        for &(names, held) in PAUSED_HELD {
            for combo in parsed_combos(names) {
                paused.push((combo, AnyIntent::new(PausedSelectionIntent(held)), true));
            }
        }
        let (rep, once) = split_combos(paused);
        layer = mount_reader_shortcuts(
            rep,
            once,
            AnyIntent::new(PausedSwallowIntent),
            "reader-paused",
            "reader-paused-once",
            layer,
        );
    }

    if env.modes.mode.value() == Mode::Find
        && env.modes.find.phase.value() == find::Phase::Reading
    {
        let mut entries = Vec::new();
        for &(id, verb) in find::KEYS {
            let once = matches!(verb, find::Verb::Accept | find::Verb::Cancel);
            for press in fixed_presses(id) {
                entries.push((KeyCombo::of(press), AnyIntent::new(FindVerbIntent(verb)), once));
            }
        }
        let (rep, once) = split_combos(entries);
        layer = mount_reader_shortcuts(
            rep,
            once,
            AnyIntent::new(SwallowRepeatIntent),
            "reader-find",
            "reader-find-once",
            layer,
        );
    }

    if env.modes.mode.value() == Mode::Copy {
        let mut entries = Vec::new();
        for &(names, step) in copy::KEYS {
            if step == copy::Step::Page {
                for (name, dir) in [("pageup", -1), ("pagedown", 1)] {
                    if let Ok(combo) = KeyCombo::parse(name) {
                        entries.push((
                            combo,
                            AnyIntent::new(ScrollIntent(Scroll::Page(dir))),
                            false,
                        ));
                    }
                }
            } else {
                let once = matches!(step, copy::Step::Copy | copy::Step::Leave);
                for combo in parsed_combos(names) {
                    entries.push((combo, AnyIntent::new(CopyStepIntent(step)), once));
                }
            }
        }
        let (rep, once) = split_combos(entries);
        layer = mount_reader_shortcuts(
            rep,
            once,
            AnyIntent::new(SwallowRepeatIntent),
            "reader-copy",
            "reader-copy-once",
            layer,
        );
        layer = Focus::new(layer)
            .skip_traversal(true)
            .on_key(handlers.copy_swallow.clone())
            .into();
    }

    if env.modes.mode.value() == Mode::Select {
        let mut entries = Vec::new();
        for press in presses(&env.keymap, PAGER_FIND) {
            entries.push((
                KeyCombo::of(press),
                AnyIntent::new(SelectVerbIntent(select::Verb::Find)),
                true,
            ));
        }
        for &(names, verb) in select::KEYS.iter().chain(REPEAT_FIND.iter()) {
            if verb == select::Verb::Find {
                continue;
            }
            let once = !matches!(verb, select::Verb::Go(..) | select::Verb::RepeatFind(_));
            for combo in parsed_combos(names) {
                entries.push((combo, AnyIntent::new(SelectVerbIntent(verb)), once));
            }
        }
        for (press, msg) in pager::bindings(&env.keymap, false) {
            if let Some(verb) = pager_msg_to_select_verb(&msg) {
                entries.push((KeyCombo::of(press), AnyIntent::new(SelectVerbIntent(verb)), false));
            }
        }
        let (rep, once) = split_combos(entries);
        layer = mount_reader_shortcuts(
            rep,
            once,
            AnyIntent::new(SwallowRepeatIntent),
            "reader-select",
            "reader-select-once",
            layer,
        );
    }

    if browse_active(&env.ui, &env.modes, &env.overlay) {
        let (rep, once) = split_combos(reader_browse_bindings(&env.keymap));
        layer = mount_reader_shortcuts(
            rep,
            once,
            AnyIntent::new(SwallowRepeatIntent),
            "reader-browse",
            "reader-browse-once",
            layer,
        );
        layer = Focus::new(layer)
            .skip_traversal(true)
            .on_key(handlers.browse_other.clone())
            .into();
    }

    if env.modes.mode.value() == Mode::Reading
        && (env.modes.area.has_selection() || env.modes.point.value().is_some())
    {
        let mut arrows = Vec::new();
        for &(names, dir) in SELECTION_ARROWS {
            for combo in parsed_combos(names) {
                arrows.push((combo, AnyIntent::new(ArrowExtendIntent(dir))));
            }
        }
        let copy_once: Vec<(KeyCombo, AnyIntent)> = parsed_combos(COPY_KEYS)
            .into_iter()
            .map(|combo| (combo, AnyIntent::new(HeldCopyIntent)))
            .collect();
        let point_once: Vec<(KeyCombo, AnyIntent)> = [
            ("enter", Held::CopyAndFollow),
            ("escape", Held::Clear),
        ]
        .into_iter()
        .filter_map(|(name, held)| {
            Some((KeyCombo::parse(name).ok()?, AnyIntent::new(HeldPointIntent(held))))
        })
        .collect();
        layer = mount_reader_shortcuts(
            Vec::new(),
            copy_once,
            AnyIntent::new(HeldRangeSwallowIntent),
            "reader-sel-copy",
            "reader-sel-copy-once",
            layer,
        );
        layer = mount_reader_shortcuts(
            arrows,
            point_once,
            AnyIntent::new(HeldAnySwallowIntent),
            "reader-sel-arrows",
            "reader-sel-point-once",
            layer,
        );
        layer = Focus::new(layer)
            .skip_traversal(true)
            .on_key(handlers.selection_other.clone())
            .into();
    }

    if env.ui.modes.detailed() {
        let close: Vec<(KeyCombo, AnyIntent)> = presses(&env.keymap, PAGER_CLOSE_TRANSCRIPT)
            .into_iter()
            .filter(|press| !is_escape(press))
            .map(|press| (KeyCombo::of(press), AnyIntent::new(CloseDetailsIntent)))
            .collect();
        if !close.is_empty() {
            layer = Shortcuts::combos(close, layer)
                .debug_label("reader-close-details")
                .into();
        }
    }

    // Reader's own bindings (Find, jumps, pager navigation).
    let mut own = Vec::new();
    for press in presses(&env.keymap, GLOBAL_FIND_TRANSCRIPT) {
        own.push((KeyCombo::of(press), AnyIntent::new(FindIntent), true));
    }
    for press in presses(&env.keymap, PAGER_FIND) {
        own.push((KeyCombo::of(press), AnyIntent::new(BareFindIntent), true));
    }
    for (id, to) in [
        (TRANSCRIPT_TOP, Scroll::Top),
        (TRANSCRIPT_TOP_ALT, Scroll::Top),
        (TRANSCRIPT_LATEST, Scroll::Latest),
        (TRANSCRIPT_LATEST_ALT, Scroll::Latest),
    ] {
        for press in fixed_presses(id) {
            own.push((KeyCombo::of(press), AnyIntent::new(ScrollIntent(to)), false));
        }
    }
    let in_find = env.modes.mode.value() == Mode::Find;
    for (press, msg) in pager::bindings(&env.keymap, false) {
        if in_find && let pager::Msg::Pages(pages) = msg {
            own.push((
                KeyCombo::of(press),
                AnyIntent::new(FindPageIntent(i32::try_from(pages).unwrap_or(0))),
                false,
            ));
        } else {
            let once = matches!(msg, pager::Msg::Close | pager::Msg::Action);
            own.push((KeyCombo::of(press), AnyIntent::new(PagerIntent(msg)), once));
        }
    }
    let (rep, once) = split_combos(own);
    mount_reader_shortcuts(
        rep,
        once,
        AnyIntent::new(SwallowRepeatIntent),
        "reader-own",
        "reader-own-once",
        layer,
    )
}

/// Whether the reader currently holds a selection range or a live clicked point.
fn selection_live(modes: &TranscriptModes, mouse: Option<&MouseTracker>) -> bool {
    modes.area.has_selection()
        || modes
            .point
            .value()
            .is_some_and(|press| mouse.map(MouseTracker::presses) == Some(press))
}

/// The first layer: any other key between the two Escs ends the pair; never takes the key.
fn first(_: &Env, key: &KeyPress) -> KeyOutcome {
    if !is_escape(key) {
        KeyOutcome::PassWith {
            msg: Fallthrough::InterruptPrime,
            repeat: Repeat::Allow,
        }
    } else {
        KeyOutcome::Pass
    }
}

/// Local intent for bare pager `/` Find (keeps the unseen query bar in `ReaderBody`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BareFindIntent;
impl Intent for BareFindIntent {}

/// Local intent for extending a held mouse selection or clicked point with plain/shifted arrows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ArrowExtendIntent(CaretMove);
impl Intent for ArrowExtendIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InterruptPrimeIntent;
impl Intent for InterruptPrimeIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DismissPresetsIntent;
impl Intent for DismissPresetsIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LeaveBrowsingIntent;
impl Intent for LeaveBrowsingIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PausedSelectionIntent(Held);
impl Intent for PausedSelectionIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PausedSwallowIntent;
impl Intent for PausedSwallowIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldCopyIntent;
impl Intent for HeldCopyIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldRangeSwallowIntent;
impl Intent for HeldRangeSwallowIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldPointIntent(Held);
impl Intent for HeldPointIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldAnySwallowIntent;
impl Intent for HeldAnySwallowIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CloseDetailsIntent;
impl Intent for CloseDetailsIntent {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SwallowRepeatIntent;
impl Intent for SwallowRepeatIntent {}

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
fn take_find_page(env: &Env, key: &KeyPress) -> KeyOutcome {
    if pressed(&env.keymap, GLOBAL_OPEN_TRANSCRIPT, key) {
        return KeyOutcome::Swallow;
    }
    let dir = if pressed_fixed(TRANSCRIPT_PAGE_UP, key) {
        -1
    } else if pressed_fixed(TRANSCRIPT_PAGE_DOWN, key) {
        1
    } else {
        return KeyOutcome::Pass;
    };
    KeyOutcome::Invoke {
        intent: AnyIntent::new(FindPageIntent(dir)),
        repeat: Repeat::Allow,
    }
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
fn take_workspace(env: &Env, key: &KeyPress) -> KeyOutcome {
    let Some(msg) = side_pane::single(&env.keymap, key) else {
        return KeyOutcome::Pass;
    };
    KeyOutcome::Invoke {
        intent: AnyIntent::new(WorkspaceIntent(msg)),
        repeat: Repeat::Once,
    }
}

/// The detailed transcript (Ctrl+T) closes on its close key, Esc aside (Esc is the page's ladder).
fn take_close_details(env: &Env, key: &KeyPress) -> KeyOutcome {
    if is_escape(key) || !pressed(&env.keymap, PAGER_CLOSE_TRANSCRIPT, key) {
        return KeyOutcome::Pass;
    }
    // Only suppress terminal-reported repeats here: two Ctrl+T presses within one frame
    // (`pager_nav::two_ctrl_t_presses_before_the_next_frame_keep_the_compact_position`) arrive
    // 1 ms apart as `KeyRepeat::Guessed` and must still toggle back to compact mode.
    KeyOutcome::Invoke {
        intent: AnyIntent::new(crate::pages::session::intents::CloseTranscriptIntent),
        repeat: Repeat::IgnoreReported,
    }
}

/// The presets menu takes its keys; any other closes it and goes on (`hud::Step::Other`).
fn take_presets(_: &Env, key: &KeyPress) -> KeyOutcome {
    let step = hud::Step::of(key);
    if step.is_taken() {
        KeyOutcome::Invoke {
            intent: AnyIntent::new(PresetsIntent(step)),
            repeat: Repeat::Once,
        }
    } else {
        KeyOutcome::PassWith {
            msg: Fallthrough::DismissPresets,
            repeat: Repeat::Once,
        }
    }
}

fn is_browse_chord_prefix(keymap: &Keymap, key: &KeyPress) -> bool {
    [GLOBAL_OPEN_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT]
        .into_iter()
        .chain(pager::chord_actions(keymap).into_iter().map(|(id, _, _)| id))
        .any(|id| {
            chords_of(keymap, id)
                .iter()
                .any(|(prefix, _)| prefix.accepts_press(key))
        })
}

/// Same-frame fallback while focus is still moving from the composer field to `browse_focus`
/// (e.g. `esc esc left` arriving in one burst): yields chord prefixes to `Shortcuts` and runs
/// single browse keys via `BrowseIntent`.
fn take_browse_before_focus(env: &Env, key: &KeyPress) -> KeyOutcome {
    if is_browse_chord_prefix(&env.keymap, key) {
        return KeyOutcome::Pass;
    }
    for (name, step) in browse::singles(&env.keymap) {
        if KeyCombo::parse(&name).is_ok_and(|combo| combo.accepts_press(key)) {
            let repeat = if is_browse_once(&step) {
                Repeat::Once
            } else {
                Repeat::Allow
            };
            return KeyOutcome::Invoke {
                intent: AnyIntent::new(BrowseIntent(step)),
                repeat,
            };
        }
    }
    KeyOutcome::PassWith {
        msg: Fallthrough::LeaveBrowsing,
        repeat: Repeat::Once,
    }
}

/// While offline with no active modal/selection, Ctrl+C quits/interrupts directly instead of
/// clearing the saved composer draft (`offline_find_closes_before_the_next_ctrl_c_quits`).
fn take_offline_interrupt(env: &Env, key: &KeyPress) -> KeyOutcome {
    if !pressed(&env.keymap, INTERRUPT_OR_QUIT, key) {
        return KeyOutcome::Pass;
    }
    KeyOutcome::Invoke {
        intent: AnyIntent::new(InterruptIntent),
        repeat: Repeat::Once,
    }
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
fn take_paused(env: &Env, key: &KeyPress) -> KeyOutcome {
    if !env.modes.find.paused(&env.modes.area) {
        return KeyOutcome::Pass;
    }
    let Some(held) = meaning(PAUSED_HELD, key) else {
        return KeyOutcome::Pass;
    };
    KeyOutcome::Invoke {
        intent: AnyIntent::new(SelectionIntent(held)),
        repeat: Repeat::Once,
    }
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
fn take_selection(env: &Env, key: &KeyPress) -> KeyOutcome {
    let range = env.modes.area.has_selection();
    let live = range || selection_live(&env.modes, env.mouse.as_ref());
    if live {
        match meaning(HELD, key) {
            Some(Held::Copy) if !range => {}
            Some(held) => {
                return KeyOutcome::Invoke {
                    intent: AnyIntent::new(SelectionIntent(held)),
                    repeat: Repeat::Once,
                };
            }
            None => {}
        }
        if let Some(dir) = meaning(SELECTION_ARROWS, key) {
            return KeyOutcome::Invoke {
                intent: AnyIntent::new(ArrowExtendIntent(dir)),
                repeat: Repeat::Allow,
            };
        }
    }
    let select_prefix = chords_of(&env.keymap, GLOBAL_SELECT_TRANSCRIPT)
        .iter()
        .any(|(prefix, _)| prefix.accepts_press(key));
    if !select_prefix
        && jump_of(key).is_none()
        && pager_key(key, &env.ui.composer.text).is_none()
    {
        return KeyOutcome::PassWith {
            msg: Fallthrough::ClearSelection,
            repeat: Repeat::Allow,
        };
    }
    KeyOutcome::Pass
}

/// F3 once a match is read, or while the query is typed.
fn take_find(_: &Env, key: &KeyPress) -> KeyOutcome {
    let Some(verb) = find::command_of(key) else {
        return KeyOutcome::Pass;
    };
    let repeat = if matches!(verb, find::Verb::Accept | find::Verb::Cancel) {
        Repeat::Once
    } else {
        Repeat::Allow
    };
    KeyOutcome::Invoke {
        intent: AnyIntent::new(FindVerbIntent(verb)),
        repeat,
    }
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

type ShortcutList = Vec<(String, AnyIntent)>;

/// Single-key browsing bindings partitioned into one-shot (`include_repeats(false)`) and repeating
/// navigation actions, deduplicated in `browse::singles` priority order.
fn browse_singles(keymap: &Keymap) -> (ShortcutList, ShortcutList) {
    let mut once = Vec::new();
    let mut repeat = Vec::new();
    for (name, step) in browse::singles(keymap) {
        let is_once = is_browse_once(&step);
        let entry = (name, AnyIntent::new(BrowseIntent(step)));
        if is_once {
            once.push(entry);
        } else {
            repeat.push(entry);
        }
    }
    (once, repeat)
}

/// `leader [`: the caret over the transcript; a key of the mode ends here.
fn take_select(env: &Env, key: &KeyPress) -> KeyOutcome {
    if pressed(&env.keymap, PAGER_FIND, key) {
        return KeyOutcome::Invoke {
            intent: AnyIntent::new(SelectVerbIntent(select::Verb::Find)),
            repeat: Repeat::Once,
        };
    }
    let verb = meaning(select::KEYS, key)
        .filter(|v| *v != select::Verb::Find)
        .or_else(|| meaning(REPEAT_FIND, key))
        .or_else(|| pager_select_verb(&env.keymap, key));
    let Some(verb) = verb else {
        return KeyOutcome::Pass;
    };
    let repeat = if matches!(verb, select::Verb::Go(..) | select::Verb::RepeatFind(_)) {
        Repeat::Allow
    } else {
        Repeat::Once
    };
    KeyOutcome::Invoke {
        intent: AnyIntent::new(SelectVerbIntent(verb)),
        repeat,
    }
}

fn pager_msg_to_select_verb(msg: &pager::Msg) -> Option<select::Verb> {
    let motion = match *msg {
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

/// Maps configured `pager.*` navigation keys to select-mode caret motions.
fn pager_select_verb(keymap: &Keymap, key: &KeyPress) -> Option<select::Verb> {
    let (_, msg) = pager::bindings(keymap, false)
        .into_iter()
        .find(|(bound, _)| bound == key)?;
    pager_msg_to_select_verb(&msg)
}

/// `/copy`: the mode's keys while it is on; PageUp and PageDown turn the transcript. Every other
/// key is the mode's and does nothing, so no text reaches the composer.
fn take_copy(env: &Env, key: &KeyPress) -> KeyOutcome {
    let Some(step) = meaning(copy::KEYS, key) else {
        return KeyOutcome::Swallow;
    };
    if step == copy::Step::Page {
        let Some(pages) = pager_key(key, &env.ui.composer.text) else {
            return KeyOutcome::Pass;
        };
        return KeyOutcome::Invoke {
            intent: AnyIntent::new(ScrollIntent(Scroll::Page(pages))),
            repeat: Repeat::Allow,
        };
    }
    let repeat = if matches!(step, copy::Step::Copy | copy::Step::Leave) {
        Repeat::Once
    } else {
        Repeat::Allow
    };
    KeyOutcome::Invoke {
        intent: AnyIntent::new(CopyStepIntent(step)),
        repeat,
    }
}

// ------------------------------------------------------------------------- the reader --

/// What stands where the bottom pane does when the page only reads (`Presentation::Reader`: the
/// transcript alone, as the oracle's `transcript_view` tests drive it): the modes' footers and a
/// native `Focus` node wrapped by [`ModeKeys`] `Shortcuts` layers (no dummy text field).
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
        let focus = Focus::new(SizedBox::shrink())
            .focus_node(self.ui.composer.node.clone())
            .autofocus();
        let host = ModeKeys {
            ui: self.ui.clone(),
            at: At::Reader,
            workspace: false,
            child: focus.into(),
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
            .child(host)
            .child(bottom)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use codex_tui_core::keymap::KeymapSpec;

    use super::*;

    #[test]
    fn reader_browse_bindings_include_close_transcript_and_skip_chord_prefixes() {
        let spec = KeymapSpec::default()
            .with("pager", "close_transcript", &["ctrl-w"])
            .with("global", "open_transcript", &["ctrl-g x"])
            .with("pager", "jump_top", &["ctrl-g"]);
        let keymap = Keymap::resolve_unchecked(&spec);
        let entries = reader_browse_bindings(&keymap);

        let close_combo = KeyCombo::parse("ctrl+w").unwrap_or_else(|_| unreachable!());
        let close = entries.iter().find(|(combo, _, _)| *combo == close_combo);
        let Some((_, intent, once)) = close else {
            panic!("expected single-key pager.close_transcript in reader_browse_bindings");
        };
        assert!(*once);
        assert_eq!(
            intent.downcast_ref::<BrowseIntent>(),
            Some(&BrowseIntent(browse::Browse::Details))
        );

        let prefix_combo = KeyCombo::parse("ctrl+g").unwrap_or_else(|_| unreachable!());
        assert!(
            entries.iter().all(|(combo, _, _)| *combo != prefix_combo),
            "browse chord prefix must bubble to mount_chords"
        );
    }

    #[test]
    fn browse_active_yields_to_held_point_or_overlay() {
        use codex_tui_core::kit::backtrack::Targets;

        let ui = ThreadUi::new(crate::l10n::Lang::En);
        let modes = TranscriptModes::new(FocusNode::new());
        let overlay = OverlayController::default();

        ui.modes.esc(
            None,
            Targets {
                count: 1,
                older_history: false,
            },
        );
        assert!(ui.modes.browsing());
        assert!(browse_active(&ui, &modes, &overlay));

        modes.point.set_value(Some(1));
        assert!(!browse_active(&ui, &modes, &overlay));

        modes.point.set_value(None);
        assert!(browse_active(&ui, &modes, &overlay));

        overlay.set_value(Overlay::Presets);
        assert!(!browse_active(&ui, &modes, &overlay));
    }
}
