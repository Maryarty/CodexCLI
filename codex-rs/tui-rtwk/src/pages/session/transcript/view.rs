//! The transcript viewport node (`session-page-tree.md` §1a): one always-reverse `ListView::builder`
//! inside `SelectionArea` (`SelectionHost`), composed in a `Stack` with `PinnedPromptHeader`,
//! `StartupHeader` and `Blossom`. Compact vs detailed (Ctrl+T) is a policy of the same list.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use rtwk::app::ViewportCx;
use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::foundation::{Listenable, VoidCallback};
use rtwk::graphics::GraphicsScope;
use rtwk::layout::{
    Align, Alignment, Column, CrossAxisAlignment, MainAxisSize, Positioned, SizedBox, Stack,
};
use rtwk::navigation::Route;
use rtwk::provider::{read, select, watch};
use rtwk::scroll::{
    ItemText, ListView, OverscrollNotification, ScrollBehavior, ScrollConfiguration,
    ScrollController, ScrollNotification,
};
use rtwk::style::{Attrs, Style};
use rtwk::text::segmenter_of;
use rtwk::{
    AnyWidget, BuildCx, Cx, Eid, GlobalKey, Key, LayoutBuilder, NotificationListener, Rebuild,
    State, StatefulWidget, StatelessWidget, impl_widget,
};
use rtwk_render::objects::list::{ListParentData, RenderList};
use rtwk_render::objects::stack::StackFit;

use codex_tui_core::app::SessionSlice;
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{ThreadId, TurnId};
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::backtrack::nth_user;
use codex_tui_core::threads::{HistoryState, Item, ItemKey, ThreadModel, TurnState};

use crate::app::theme;
use crate::app::view::Hs;
use crate::features::{ArtifactInterest, ArtifactReceipt};
use crate::l10n::strings as l10n;
use crate::pages::session::blossom;
use crate::pages::session::cells::disclosure::tile;
use crate::pages::session::cells::strings as cells_strings;
use crate::pages::session::cells::text::{Env, Room};
use crate::pages::session::cells::{CellEnv, Place, cell, separator, status, user};
use crate::pages::session::strings as chat_strings;
use crate::pages::session::transcript_activity::{ActivityStamp, has_control};
use crate::pages::session::transcript_header;
use crate::widgets::finder::{Finder, More};
use crate::widgets::thread_scope::thread_scope;
use crate::widgets::thread_ui::{Follow, SavedPosition, ThreadUi};

use super::activity_focus::{Activity, Stop, Walk};
use super::copy::{self as copying, Targets};
use super::find::{Hit, RowTexts};
use super::item_text::{Reading, body_nodes, mounted_parts};
use super::prompt_header;
use super::row_text::RowTextCache;
use super::select::Pos;
use super::selection::SelectionHost;
use super::strings as transcript_strings;
use super::turn_details::{
    Anchor, FoldRow, Kind, Plan, PromptFold, Row, Words, arrow, prompt_label, reveal,
};

/// Whether the transcript carries the live session chrome (`StartupHeader` before the session
/// starts, `Blossom` over an empty chat, compact/detailed switched by `ui.modes`) or a fixed
/// presentation for standalone transcript harnesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranscriptChrome {
    Live {
        inline_draft: bool,
        allow_blossom: bool,
    },
    Fixed {
        detailed: bool,
    },
}

/// The transcript node (`session-page-tree.md` §1a).
#[derive(Clone, PartialEq)]
pub struct Transcript {
    pub ui: ThreadUi,
    /// Only the active session page exports settled history to terminal scrollback.
    pub inline_history: bool,
    pub chrome: TranscriptChrome,
}

impl Transcript {
    pub fn live(ui: ThreadUi, inline_draft: bool, allow_blossom: bool) -> Self {
        Self {
            ui,
            inline_history: true,
            chrome: TranscriptChrome::Live {
                inline_draft,
                allow_blossom,
            },
        }
    }

    pub fn standalone(ui: ThreadUi, detailed: bool) -> Self {
        Self {
            ui,
            inline_history: false,
            chrome: TranscriptChrome::Fixed { detailed },
        }
    }

    fn detailed(&self) -> bool {
        match self.chrome {
            TranscriptChrome::Live { .. } => self.ui.modes.detailed(),
            TranscriptChrome::Fixed { detailed } => detailed,
        }
    }
}

/// The list's keyed rows in render order. The transcript list is always `reverse(true)`, so
/// `ListController` counts from the newest item while `RenderList` counts from the oldest.
pub(super) struct ListRows {
    pub keys: Rc<Vec<ItemKey>>,
    pub rows: Rc<[Row]>,
    pub prompts: Option<Rc<[usize]>>,
    pub lead: usize,
}

impl ListRows {
    fn key_at(&self, logical: usize) -> Option<Key> {
        if self.lead == 1 && logical == 0 {
            return Some(Key::value("session header"));
        }
        let row = self.rows.get(logical.checked_sub(self.lead)?)?;
        self.keys.get(row.range.start).cloned().map(Key::value)
    }

    pub(super) fn logical_index(&self, key: &Key) -> Option<usize> {
        (0..self.rows.len() + self.lead).find(|&index| self.key_at(index).as_ref() == Some(key))
    }

    pub(super) fn list_index(&self, logical: usize) -> usize {
        self.rows.len() + self.lead - 1 - logical
    }
}

pub(super) fn with_render_list<R>(
    viewport: &ViewportCx<'_>,
    element: Eid,
    read: impl FnOnce(&rtwk_render::RenderTree, rtwk_render::RenderId, &RenderList) -> Option<R>,
) -> Option<R> {
    if !viewport.is_active(element) {
        return None;
    }
    let tree = viewport.render_tree();
    let mut node = viewport.render_object_of(element)?;
    loop {
        if let Some(list) = tree.get::<RenderList>(node) {
            return read(tree, node, list);
        }
        node = tree.first_child(node)?;
    }
}

fn visible_top(viewport: &ViewportCx<'_>, element: Eid, rows: &ListRows) -> Option<(Key, usize)> {
    with_render_list(viewport, element, |tree, id, list| {
        let viewport_h = i64::from(tree.size(id).h);
        tree.children(id).find_map(|child| {
            let index = tree.parent_data::<ListParentData>(child)?.index;
            let (offset, height) = list.item_place(index)?;
            if height <= 0 || offset >= viewport_h || offset + i64::from(height) <= 0 {
                return None;
            }
            let key = rows.key_at(index)?;
            let inset = usize::try_from((-offset).max(0)).unwrap_or(0);
            Some((key, inset))
        })
    })
}

/// The item of `key` belongs to the turn currently running.
pub(super) fn in_running_turn(thread: &ThreadModel, key: &ItemKey) -> bool {
    matches!(thread.turn(), TurnState::Running(running) if running.turn == key.turn)
}

/// State of the `Transcript` viewport (R14: caches, keys, and controller subscriptions only).
pub struct ViewState {
    layout: Option<RowLayout>,
    held_layout: Option<RowLayout>,
    activity: Option<ActivityLayout>,
    /// The prompt the list was last scrolled to show.
    shown_mark: Option<ItemKey>,
    /// Actual constraints of the pane, supplied by its layout builder.
    width: Option<i32>,
    inline_layout: Option<InlineLayout>,
    revealed_rows: Option<RevealedRows>,
    scan_first: Option<(ThreadId, ItemKey, usize)>,
    scan_match: Option<(ItemKey, String)>,
    /// Where each thread's reader stood when left scrolled up.
    left: Vec<(Follow, i64)>,
    /// Queued scroll restore once the switched-to list reports extents.
    restoring: Option<Restore>,
    /// Merged listener over `ui.{modes, find, activity, select, selection, follow.moves}`.
    watching: Option<(Rc<dyn Listenable>, VoidCallback)>,
    /// The thread and layout revision whose Markdown bodies `ui.marks` currently holds.
    marked: Option<(ThreadId, u64)>,
    /// Cached selectable row texts while mounted rows remain unchanged.
    texts: Option<Rc<RowTexts>>,
    row_text_cache: RowTextCache,
    /// Item count from the last sync, used to defer reveal until newly added items lay out.
    counted: usize,
    list_key: GlobalKey,
    list_rows: Option<Rc<ListRows>>,
    /// Cached copy-mode targets while row texts stay identical.
    targets: Option<(Rc<RowTexts>, Rc<Targets>)>,
    /// Pure snapshot prepared by `sync()` and rendered by `build()`.
    prepared: Option<Prepared>,
    /// Generation counter for `ModeSelectionSync`.
    selection_sync_gen: u64,
    /// Last generation applied by `ModeSelectionSync`.
    applied_sync_gen: Rc<Cell<u64>>,
    /// First displayed item key and whether a header preceded it, to skip a newly added top
    /// separator when older history prepends above the top visible item.
    leading_item: Option<(ThreadId, ItemKey, bool)>,
    /// Last scroll generation and width captured for top-row anchor tracking.
    captured_scroll: Option<(ThreadId, u64, Option<i32>)>,
}

/// One-shot listener restoring a thread's scroll offset once its list reports extents.
struct Restore {
    controller: ScrollController,
    listener: VoidCallback,
}

impl Restore {
    fn arm(controller: ScrollController, pixels: i64) -> Restore {
        let slot: Rc<RefCell<Option<VoidCallback>>> = Rc::default();
        let listener: VoidCallback = {
            let (controller, slot) = (controller.clone(), slot.clone());
            Rc::new(move || {
                let Ok(position) = controller.try_position() else {
                    return;
                };
                if !position.has_extents() {
                    return;
                }
                controller.jump_to(pixels);
                if let Some(this) = slot.borrow_mut().take() {
                    controller.remove_listener(&this);
                }
            })
        };
        *slot.borrow_mut() = Some(listener.clone());
        controller.add_listener(listener.clone());
        Restore {
            controller,
            listener,
        }
    }

    fn disarm(self) {
        self.controller.remove_listener(&self.listener);
    }
}

struct RowLayout {
    thread: ThreadId,
    revision: u64,
    detailed: bool,
    collapse: bool,
    opened: u64,
    shown: Shown,
}

struct ActivityLayout {
    rows: Rc<[Row]>,
    stamp: ActivityStamp,
    walk: Rc<Walk>,
}

/// Inputs that can change the height measured by the inline host.
#[derive(PartialEq, Eq)]
struct InlineLayout {
    thread: ThreadId,
    reset: u64,
    rows: u64,
    activity: u64,
    folds: u64,
    count: usize,
    room: Room,
    detailed: bool,
    raw: bool,
}

struct RevealedRows {
    base: Rc<[Row]>,
    keys: Vec<ItemKey>,
    rows: Rc<[Row]>,
}

#[derive(Clone)]
struct Shown {
    rows: Rc<[Row]>,
    plan: Rc<Plan>,
}

#[derive(PartialEq)]
struct SyncStamp {
    thread: ThreadId,
    layout_revision: u64,
    reset_revision: u64,
    activity_stamp: ActivityStamp,
    can_load: bool,
    history_state: HistoryState,
    read_only: bool,
    raw: bool,
    headerless: bool,
    collapse: bool,
    owned: bool,
    detailed: bool,
    mark: Option<usize>,
    width: Option<i32>,
    reads: bool,
    has_header: bool,
    last_ended: Option<TurnId>,
    blocker_settled: Option<bool>,
}

#[derive(Clone)]
struct SelectionPlan {
    revision: u64,
    row_count: usize,
    texts: Option<Rc<RowTexts>>,
    find_hit: Option<Hit>,
    find_scroll_index: Option<usize>,
    defer_reveal: bool,
    copy_active: bool,
    caret_active: bool,
    caret_extending: bool,
}

struct Prepared {
    stamp: SyncStamp,
    rows: Rc<[Row]>,
    plan: Rc<Plan>,
    list_rows: Rc<ListRows>,
    texts: Option<Rc<RowTexts>>,
    selection_plan: SelectionPlan,
    tail: Option<ItemKey>,
    waiting: Option<ArtifactInterest>,
    has_header_before_commit: bool,
    show_header: bool,
    start_at_top: bool,
    uses_snapshot: bool,
    prompt_context: bool,
}

pub enum Msg {
    Room(i32),
    Load(ThreadId),
    Beginning(ThreadId, HistoryState),
    Toggle(Vec<ItemKey>),
    Sync,
    RestoreFind,
    CaptureVisible,
    SkipPrependedSeparator(Follow, u64, Key),
    RestorePosition(Follow, u64, bool, SavedPosition),
    AlignPosition(Follow, u64, bool, Key, usize),
}

fn is_terminal_interaction(item: &Item) -> bool {
    matches!(item, Item::Notice(notice) if notice.detailed_only())
}

fn shown_hit(hit: Hit, scan: &[Row], shown: &[Row], lead: usize) -> Option<Hit> {
    let item = scan.get(hit.row.checked_sub(lead)?)?.range.start;
    let row = shown.iter().position(|row| row.range.start == item)?;
    Some(Hit {
        row: lead + row,
        ..hit
    })
}

fn fold_of(row: &Row, transcript: &codex_tui_core::threads::Transcript) -> Option<Vec<ItemKey>> {
    match &row.kind {
        Kind::Prompt(prompt) => Some(vec![prompt.id.clone()]),
        Kind::Tools(group) if !group.is_lone_search(transcript) => Some(group.ids.clone()),
        _ => None,
    }
}

fn stop_of(
    row: &Row,
    transcript: &codex_tui_core::threads::Transcript,
    strings: &cells_strings::Strings,
    room: Room,
    inline: bool,
) -> Option<Stop> {
    if let Some(fold) = fold_of(row, transcript) {
        return Some(Stop::fold(fold));
    }
    let (key, item) = transcript.get(row.range.start)?;
    let has = match item {
        Item::Patch(patch) => !patch.recorded_failure() && !patch.changes.is_empty(),
        Item::Tool(tool) => has_control(tool, strings, room, inline),
        _ => false,
    };
    has.then(|| Stop::cell(key.clone()))
}

fn compute_rows(
    thread: &ThreadModel,
    detailed: bool,
    collapse: bool,
    activity: &Activity,
) -> Shown {
    let transcript = thread.transcript();
    let hidden = |index: usize| {
        !detailed
            && transcript
                .get(index)
                .is_some_and(|(_, item)| item.is_detailed_only() || is_terminal_interaction(item))
    };
    if collapse && !detailed {
        let plan = Plan::of(transcript);
        let rows = plan.rows(transcript, &activity.open(), hidden);
        Shown {
            rows: rows.into(),
            plan: Rc::new(plan),
        }
    } else {
        let mut rows: Vec<Row> = Vec::new();
        let mut run = None;
        for (index, (key, item)) in transcript.iter().enumerate() {
            if hidden(index) {
                continue;
            }
            let kind = item.group().map(|group| (group, &key.turn));
            if kind.is_some()
                && kind == run
                && let Some(group) = rows.last_mut()
            {
                group.range.end = index + 1;
            } else {
                rows.push(Row {
                    range: index..index + 1,
                    kind: Kind::Cell,
                });
            }
            run = kind;
        }
        Shown {
            rows: rows.into(),
            plan: Rc::new(Plan::default()),
        }
    }
}

fn header_available(
    live: &ThreadModel,
    facts: &codex_tui_core::screens::chat::StatusFacts,
    raw: bool,
    headerless: bool,
) -> bool {
    let session = live.screen_slots().chat.session_header.as_deref();
    if raw {
        session.is_some()
    } else {
        session
            .map(|session| session.cwd.as_str())
            .or(facts.cwd.as_deref())
            .is_some_and(|cwd| !cwd.is_empty() && !headerless)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_header_widget(
    live: &ThreadModel,
    facts: &codex_tui_core::screens::chat::StatusFacts,
    display_name: Option<&str>,
    tokens: &theme::Tokens,
    table: &'static chat_strings::Strings,
    bullet: &str,
    raw: bool,
    headerless: bool,
    inline_room: Option<Room>,
) -> Option<AnyWidget> {
    let session = live.screen_slots().chat.session_header.as_deref();
    let header = if let Some(session) = session.filter(|_| raw) {
        Some(transcript_header::raw_header(
            session,
            facts,
            display_name,
            table,
        ))
    } else {
        session
            .map(|session| session.cwd.as_str())
            .or(facts.cwd.as_deref())
            .filter(|cwd| !cwd.is_empty() && !headerless)
            .map(|cwd| transcript_header::header(cwd, facts, tokens, table, inline_room))
    }?;
    let header = if codex_tui_core::features::resumed_with_daybreak(live.view()) {
        transcript_header::with_daybreak(header, tokens, bullet)
    } else {
        header
    };
    Some(header.with_key(Key::value("session header")))
}

struct RowRenderEnv {
    tokens: theme::Tokens,
    markdown: rtwk_rich::markdown::MarkdownTheme,
    prompt_surface: Style,
    agent_style: Style,
    bullet: String,
    table: &'static chat_strings::Strings,
    cells: &'static cells_strings::Strings,
    folds: &'static transcript_strings::Strings,
    cwd: Option<String>,
    detailed: bool,
    raw: bool,
    show_raw_reasoning: bool,
    owned: bool,
    has_header: bool,
    inline: bool,
    room: Room,
    today: Option<chrono::NaiveDate>,
    clock: codex_tui_core::screens::cells::ViewerClock,
    metrics: codex_tui_core::screens::cells::ThreadPart,
    marked: Option<ItemKey>,
    copier: copying::CopyMode,
    activity: Activity,
    plan: Rc<Plan>,
    control: Style,
    focus: Style,
    toggled: rtwk::Handler<Vec<ItemKey>>,
}

impl RowRenderEnv {
    fn draw(
        &self,
        thread: &ThreadModel,
        row: &Row,
        listed: usize,
        committed_width: Option<i32>,
        receipt: Option<ArtifactReceipt>,
    ) -> AnyWidget {
        let range = &row.range;
        let index = range.start;
        let transcript = thread.transcript();
        let Some((key, item)) = transcript.get(index) else {
            return AnyWidget::default();
        };
        let previous = index.checked_sub(1).and_then(|index| transcript.get(index));
        let joins_computer = self.detailed
            && item.group() == Some(codex_tui_core::threads::ItemGroup::Computer)
            && (0..index)
                .rev()
                .map_while(|above| transcript.get(above))
                .take_while(|(above, _)| above.turn == key.turn)
                .find(|(_, item)| !matches!(item, Item::Reasoning { .. }))
                .is_some_and(|(_, item)| {
                    item.group() == Some(codex_tui_core::threads::ItemGroup::Computer)
                });
        let separator_flag = (previous.is_some() || self.has_header) && !joins_computer;
        let place = Place {
            inline_room: self.inline.then_some(self.room),
            separator: separator_flag,
            joins_prompt: (self.detailed || self.owned)
                && {
                    let drawn = (0..index).rev().find(|above| {
                    !matches!(transcript.get(*above), Some((_, Item::User(prompt))) if user::is_blank(prompt))
                });
                    drawn.is_some_and(|above| {
                        matches!(transcript.get(above), Some((_, Item::User(_))))
                            && (above..index).all(|turn| transcript.timing_after(turn).is_none())
                    })
                },
            highlighted: self.marked.as_ref() == Some(key),
            fill: self.copier.fill_of(listed),
            streaming: transcript.is_agent_streaming(key),
            streamed_shell_output_lines: transcript.streamed_shell_output_line_count(key),
            rest: (index + 1..range.end)
                .filter_map(|index| match transcript.get(index) {
                    Some((_, Item::Tool(tool))) => Some(tool.clone()),
                    _ => None,
                })
                .collect(),
        };
        let words = Words {
            table: self.folds,
            cells: self.cells,
        };
        let timing_facts = |turn| separator::Facts {
            today: self.today,
            clock: self.clock,
            metrics: if transcript.is_completed(turn) {
                self.metrics.metrics(turn)
            } else {
                None
            },
        };
        let fold = match &row.kind {
            Kind::Tools(group) if !group.is_lone_search(transcript) => {
                let calls = group.calls(transcript, words);
                let open = self.activity.is_open(&group.ids);
                let search = calls
                    .last()
                    .is_some_and(|call| call.starts_with(self.folds.search_prefix));
                let label = group.label(transcript, &calls, words);
                Some(
                    FoldRow {
                        anchor: Anchor::Calls,
                        control: format!("{} {label}", arrow(open, search, words)),
                        calls: if open { calls } else { Vec::new() },
                        ids: group.ids.clone(),
                        style: self.control.clone(),
                        focus: self
                            .activity
                            .is_focused(&group.ids)
                            .then(|| self.focus.clone()),
                        toggled: self.toggled.clone(),
                    }
                    .into(),
                )
            }
            _ => None,
        };
        let row_cell: AnyWidget = match fold {
            Some(fold) => fold,
            None => {
                let drawn = cell(
                    item,
                    &CellEnv {
                        tokens: &self.tokens,
                        markdown: &self.markdown,
                        prompt_surface: &self.prompt_surface,
                        chat: self.table,
                        cells: self.cells,
                        bullet: &self.bullet,
                        bullet_style: &self.agent_style,
                        cwd: self.cwd.as_deref(),
                        detailed: self.detailed,
                        raw: self.raw,
                        show_raw_reasoning: self.show_raw_reasoning,
                    },
                    &place,
                );
                if let Some(receipt) = receipt {
                    crate::features::freeze_artifact(receipt, drawn)
                } else {
                    let drawn = match crate::features::artifact_source(thread.id(), key, item) {
                        Some(source) => crate::features::artifact_scope(source, drawn),
                        None => drawn,
                    };
                    if matches!(
                        item,
                        Item::Tool(_) | Item::Patch(_) | Item::ImageView { .. }
                    ) {
                        tile(&self.activity, key.clone(), drawn)
                    } else {
                        drawn
                    }
                }
            }
        };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(row_cell);
        if let Kind::Prompt(PromptFold { id, hidden, last }) = &row.kind {
            let timing = transcript.timing_after(*last).and_then(|timing| {
                let turn = transcript.get(*last).map(|(key, _)| &key.turn)?;
                separator::label(timing, timing_facts(turn), self.cells)
            });
            let open = self.activity.is_open(std::slice::from_ref(id));
            let label = prompt_label(*hidden, timing, words);
            column = column.child(FoldRow {
                anchor: Anchor::Turn,
                control: format!("{} {label}", arrow(open, false, words)),
                calls: Vec::new(),
                ids: vec![id.clone()],
                style: self.control.clone(),
                focus: self
                    .activity
                    .is_focused(std::slice::from_ref(id))
                    .then(|| self.focus.clone()),
                toggled: self.toggled.clone(),
            });
        }
        let last = range.end - 1;
        if !self.plan.folds_timing(last)
            && let Some(timing) = transcript.timing_after(last)
        {
            column = column.children(separator::completion(
                timing,
                timing_facts(&key.turn),
                self.cells,
                committed_width,
            ));
        }
        column.into()
    }
}

impl ViewState {
    fn rows_cached(
        cache: &mut Option<RowLayout>,
        thread: &ThreadModel,
        detailed: bool,
        collapse: bool,
        activity: &Activity,
    ) -> Shown {
        let revision = thread.transcript().layout_revision();
        if let Some(layout) = cache.as_ref()
            && layout.thread == *thread.id()
            && layout.revision == revision
            && layout.detailed == detailed
            && layout.collapse == collapse
            && layout.opened == activity.revision()
        {
            return layout.shown.clone();
        }
        let shown = compute_rows(thread, detailed, collapse, activity);
        *cache = Some(RowLayout {
            thread: thread.id().clone(),
            revision,
            detailed,
            collapse,
            opened: activity.revision(),
            shown: shown.clone(),
        });
        shown
    }

    fn watch(&mut self, widget: &Transcript, cx: &mut Cx<'_, Self>) {
        self.unwatch();
        let ui = &widget.ui;
        let sources = <dyn Listenable>::merge([
            Some(ui.modes.listenable() as Rc<dyn Listenable>),
            Some(ui.find.listenable() as Rc<dyn Listenable>),
            Some(ui.activity.listenable()),
            Some(ui.select.listenable()),
            Some(ui.selection.listenable()),
            Some(ui.follow.moves_listenable()),
        ]);
        let send = cx.local_sender();
        let listener: VoidCallback = Rc::new(move || send(Msg::Sync));
        sources.add_listener(listener.clone());
        self.watching = Some((sources, listener));
    }

    fn unwatch(&mut self) {
        if let Some((sources, listener)) = self.watching.take() {
            sources.remove_listener(&listener);
        }
    }

    fn sync_marks(
        &mut self,
        widget: &Transcript,
        thread: &ThreadModel,
        rows: &[Row],
        reading: &Reading<'_>,
    ) {
        let marks = &widget.ui.marks;
        let selection = &widget.ui.selection;
        let transcript = thread.transcript();
        if !selection.controller().has_selection() {
            if self.marked.take().is_some() {
                marks.fill(Vec::new());
            }
            return;
        }
        marks.attach(selection.controller());
        let stamp = (thread.id().clone(), transcript.layout_revision());
        if self.marked.as_ref() == Some(&stamp) {
            return;
        }
        let bodies = rows
            .iter()
            .filter_map(|row| transcript.get(row.range.start))
            .filter_map(|(_, item)| body_nodes(item, reading))
            .map(Rc::from)
            .collect();
        marks.fill(bodies);
        self.marked = Some(stamp);
    }

    fn targets_of(
        &mut self,
        texts: &Rc<RowTexts>,
        thread: &ThreadModel,
        rows: &[Row],
        header: bool,
        reading: &Reading<'_>,
        (table, cutter): (&'static transcript_strings::Strings, &copying::Cutter),
    ) -> Rc<Targets> {
        if let Some((held, targets)) = self.targets.as_ref()
            && Rc::ptr_eq(held, texts)
        {
            return targets.clone();
        }
        let transcript = thread.transcript();
        let lead = usize::from(header);
        let mut targets = Targets::default();
        for (at, row) in rows.iter().enumerate() {
            if let Kind::Tools(group) = &row.kind
                && !group.is_lone_search(transcript)
            {
                continue;
            }
            let Some((key, item)) = transcript.get(row.range.start) else {
                continue;
            };
            if let Some(parts) = mounted_parts(item, reading) {
                targets.add(lead + at, (key, item), &parts, reading, table, cutter);
            }
        }
        let targets = Rc::new(targets);
        self.targets = Some((texts.clone(), targets.clone()));
        targets
    }

    fn with_reveals(
        &mut self,
        base: Rc<[Row]>,
        thread: &ThreadModel,
        keys: Vec<ItemKey>,
    ) -> Rc<[Row]> {
        if keys.is_empty() {
            self.revealed_rows = None;
            return base;
        }
        if let Some(old) = self.revealed_rows.as_ref()
            && Rc::ptr_eq(&old.base, &base)
            && old.keys == keys
        {
            return old.rows.clone();
        }
        let mut rows = base.to_vec();
        for (index, (key, _)) in thread.transcript().iter().enumerate() {
            if keys.contains(key) {
                reveal(&mut rows, index);
            }
        }
        let rows: Rc<[Row]> = rows.into();
        self.revealed_rows = Some(RevealedRows {
            base,
            keys,
            rows: rows.clone(),
        });
        rows
    }

    fn reconcile_scan(&mut self, thread: &ThreadModel, scan: &[Row], lead: usize, search: &Finder) {
        let transcript = thread.transcript();
        let now = scan
            .first()
            .and_then(|row| transcript.get(row.range.start))
            .map(|(key, _)| (thread.id().clone(), key.clone(), lead));
        let Some((before_thread, key, before_lead)) = std::mem::replace(&mut self.scan_first, now)
        else {
            return;
        };
        if &before_thread != thread.id() {
            return;
        }
        let Some(at) = scan.iter().position(|row| {
            transcript
                .get(row.range.start)
                .is_some_and(|(at, _)| *at == key)
        }) else {
            return;
        };
        let added = (at + lead).saturating_sub(before_lead);
        if added > 0 {
            search.rows_joined(added);
        }
    }

    fn keep_texts(&mut self, fresh: RowTexts) -> Rc<RowTexts> {
        if let Some(old) = self.texts.as_ref()
            && **old == fresh
        {
            return old.clone();
        }
        let fresh = Rc::new(fresh);
        self.texts = Some(fresh.clone());
        fresh
    }

    fn show_marked(
        &mut self,
        marked: &Option<ItemKey>,
        thread: &ThreadModel,
        rows: &[Row],
        has_header: bool,
        widget: &Transcript,
    ) {
        if self.shown_mark == *marked {
            return;
        }
        self.shown_mark.clone_from(marked);
        let Some(marked) = marked else { return };
        let transcript = thread.transcript();
        let Some(position) = transcript.iter().position(|(key, _)| key == marked) else {
            return;
        };
        let Some(row) = rows.iter().position(|row| row.range.contains(&position)) else {
            return;
        };
        let count = rows.len() + usize::from(has_header);
        let index = row + usize::from(has_header);
        widget
            .ui
            .follow
            .scroll()
            .ensure_index_visible(count - 1 - index);
    }

    fn activity_walk(
        &mut self,
        rows: &Rc<[Row]>,
        thread: &Rc<ThreadModel>,
        strings: &'static cells_strings::Strings,
        room: Room,
        inline: bool,
    ) -> Rc<Walk> {
        let stamp = ActivityStamp::of(thread.transcript(), strings, room, inline);
        if let Some(layout) = self.activity.as_ref()
            && Rc::ptr_eq(&layout.rows, rows)
            && layout.stamp == stamp
        {
            return layout.walk.clone();
        }
        let walk = Rc::new(Walk::new({
            let (rows, thread) = (rows.clone(), thread.clone());
            move || {
                rows.iter()
                    .enumerate()
                    .filter_map(|(index, row)| {
                        stop_of(row, thread.transcript(), strings, room, inline)
                            .map(|stop| (index, stop))
                    })
                    .collect()
            }
        }));
        self.activity = Some(ActivityLayout {
            rows: rows.clone(),
            stamp,
            walk: walk.clone(),
        });
        walk
    }

    /// Reconciles caches, reading-mode controllers, inline scrollback commits, and pending
    /// presentation restores from the current provider values. Never subscribes via `select`/`watch`;
    /// subscriptions are registered purely in `build()`.
    fn sync(&mut self, widget: &Transcript, cx: &mut Cx<'_, Self>) {
        if matches!(widget.chrome, TranscriptChrome::Live { .. }) {
            let session = read::<SessionSlice, _>(cx);
            if transcript_header::startup_draft(&session) {
                self.prepared = None;
                return;
            }
        }
        let ui = &widget.ui;
        let search = &ui.find;
        let caret = &ui.select;
        let copier = &ui.copy;
        let activity = &ui.activity;
        let disclosed = &ui.disclosed;
        let detailed = widget.detailed();
        let mark = ui.modes.selected();
        let reads = search.active() || caret.active() || caret.extending() || copier.active();
        let binding = AppBinding::maybe_of(cx);
        let inline_region = binding
            .as_ref()
            .is_some_and(|binding| binding.mode() == ScreenMode::Inline);
        let settings = read::<TuiSettings, _>(cx);
        let owned = widget.inline_history
            && binding
                .as_ref()
                .is_some_and(|binding| binding.mode() == ScreenMode::Fullscreen)
            && settings.transcript_owned;
        let inline = inline_region && !detailed;
        let inline_history_on = inline && widget.inline_history;
        if !reads {
            self.row_text_cache.clear();
            self.texts = None;
            self.targets = None;
        }
        let cells = cells_strings::of(cx);
        let room = Room {
            width: self.width.unwrap_or_else(|| Room::default().width),
            segmenter: segmenter_of(cx),
        };
        let live = read::<ThreadModel, _>(cx);
        let screens = read::<ScreenStates, _>(cx);
        let facts = &screens.chat.status;
        let raw = screens.chat.raw_output;
        let headerless = screens.chat.headerless;
        let show_raw_reasoning = screens.cells.show_raw_reasoning;
        let collapse = settings.collapse_turn_details;
        let rendering = settings.rendering;

        let held = &ui.held_find;
        if !search.active() || search.asked() || held.moved(ui.follow.moves()) {
            held.clear();
        }
        let selected_tool = ui.selected_tool.read(&live, caret.active());
        let selection_rev = ui
            .selected_revision
            .read(&live, &ui.follow, &ui.selection, !reads);
        let reads_across_rows = reads || detailed || mark.is_some();
        let uses_snapshot = reads_across_rows || selection_rev.is_some();
        let thread = held
            .thread()
            .or(selected_tool)
            .or(selection_rev)
            .unwrap_or_else(|| live.clone());

        let thread_id = thread.id().clone();
        let can_load = live.can_load_history();
        let history = live.history_state();
        let header_present = header_available(&live, facts, raw, headerless);
        let start_at_top = thread.read_only() || header_present || headerless;
        let has_header = header_present && !can_load;

        let stamp = SyncStamp {
            thread: live.id().clone(),
            layout_revision: live.transcript().layout_revision(),
            reset_revision: live.transcript().reset_revision(),
            activity_stamp: ActivityStamp::of(live.transcript(), cells, room, inline),
            can_load,
            history_state: history,
            read_only: live.read_only(),
            raw,
            headerless,
            collapse,
            owned,
            detailed,
            mark,
            width: self.width,
            reads,
            has_header: header_present,
            last_ended: inline_history_on
                .then(|| live.last_ended().cloned())
                .flatten(),
            blocker_settled: inline_history_on
                .then(|| ui.inline_history.blocker_settled(&live))
                .flatten(),
        };

        let live_rows = Self::rows_cached(&mut self.layout, &live, detailed, collapse, activity);
        let tail = live_rows
            .rows
            .last()
            .and_then(|row| live.transcript().get(row.range.end - 1))
            .map(|(key, _)| key.clone());
        let Shown { rows, plan } = if Rc::ptr_eq(&live, &thread) {
            self.held_layout = None;
            live_rows
        } else {
            Self::rows_cached(&mut self.held_layout, &thread, detailed, collapse, activity)
        };

        let lead = usize::from(has_header);
        let strings = l10n::of(cx);
        let bullet = strings.agent_line("").to_string();
        let table = chat_strings::of(cx);
        let cwd = thread
            .screen_slots()
            .chat
            .cwd
            .as_deref()
            .or(facts.cwd.as_deref());
        let env = Env {
            cells,
            chat: table,
            detailed,
            expanded: false,
        };
        let usage = reads.then(|| read::<FeatureStates, _>(cx).thread_usage.clone());
        let card_figure = |number| usage.as_ref().and_then(|usage| usage.card_figure(number));
        let reading = Reading {
            env: &env,
            inline,
            bullet: &bullet,
            cwd,
            rendering,
            raw,
            raw_reasoning: show_raw_reasoning,
            revealed: search.active(),
            room,
            status_words: status::strings::of(cx),
            approval_words: crate::sheets::approvals::strings::of(cx),
            usage: usage.as_ref().map(|_| &card_figure as _),
        };
        let more = match history {
            HistoryState::Partial => More::Loadable,
            HistoryState::Loading => More::Loading,
            HistoryState::Failed => More::Failed,
            HistoryState::Complete => More::None,
        };
        let load = cx.local_sender();
        if ui.follow.beginning() || caret.beginning() {
            load(Msg::Beginning(thread_id.clone(), history));
        }

        let scan = if search.active() && collapse && !detailed {
            thread
                .transcript()
                .iter()
                .enumerate()
                .filter(|(_, (_, item))| !item.is_detailed_only() && !is_terminal_interaction(item))
                .map(|(index, _)| Row {
                    range: index..index + 1,
                    kind: Kind::Cell,
                })
                .collect::<Rc<[Row]>>()
        } else {
            rows.clone()
        };
        let mut opened = false;
        let mut hit = None;
        if search.active() {
            self.reconcile_scan(&thread, &scan, lead, search);
            if search.asked() {
                disclosed.set_found(None);
            }
            let texts = self
                .row_text_cache
                .read(&thread, &scan, has_header, true, &reading, None);
            let scan_entry = |hit: &Hit| {
                let row = scan.get(hit.row.checked_sub(lead)?)?;
                let (key, _) = thread.transcript().get(row.range.start)?;
                Some((key, texts.scan_text(hit.row)))
            };
            if let Some((held_key, before)) = self.scan_match.as_ref()
                && let Some((key, now)) = search.current().as_ref().and_then(scan_entry)
                && key == held_key
            {
                search.reflow_match(before, now.as_ref());
            }
            hit = search.advance(&texts, more);
            match search.current().as_ref().and_then(scan_entry) {
                Some((key, text))
                    if self.scan_match.as_ref().is_none_or(|(old, previous)| {
                        old != key || previous.as_str() != text.as_ref()
                    }) =>
                {
                    self.scan_match = Some((key.clone(), text.into_owned()));
                }
                Some(_) => {}
                None => {
                    self.scan_match = None;
                }
            }
            if search.take_load() {
                load(Msg::Load(thread.id().clone()));
            }
            if let Some(hit) = &hit
                && let Some(row) = hit.row.checked_sub(lead).and_then(|at| scan.get(at))
                && let Some((key, item)) = thread.transcript().get(row.range.start)
            {
                let before = disclosed.found();
                disclosed
                    .set_found(matches!(item, Item::Tool(_) | Item::Patch(_)).then(|| key.clone()));
                opened = disclosed.found() != before;
                if in_running_turn(&thread, key) {
                    held.set(thread.clone(), ui.follow.moves());
                }
            }
        } else {
            self.scan_first = None;
            self.scan_match = None;
            disclosed.set_found(None);
        }
        let current = search.active().then(|| search.current()).flatten();
        let current_row = current
            .as_ref()
            .and_then(|hit| hit.row.checked_sub(lead))
            .and_then(|at| scan.get(at));
        let current_entry = current_row.and_then(|row| thread.transcript().get(row.range.start));
        let rows = if collapse && !detailed {
            let mut revealed = disclosed.pins();
            revealed.extend(current_entry.map(|(key, _)| key.clone()));
            self.with_reveals(rows, &thread, revealed)
        } else {
            rows
        };

        let marked = mark
            .and_then(|nth| nth_user(thread.transcript(), nth))
            .map(|(key, _)| key.clone());

        let terminal_history = if inline_history_on
            && self.width.is_some_and(|width| width > 0)
            && !reads
            && !ui.follow.holding_selection()
            && mark.is_none()
        {
            binding.as_ref().and_then(AppBinding::commit).map(|sink| {
                let features = read::<FeatureStates, _>(cx);
                let settled = ui.inline_history.settled(
                    &thread,
                    &rows,
                    has_header,
                    &features,
                    GraphicsScope::of(cx),
                    raw,
                );
                let current = Route::maybe_of(cx).is_none_or(|route| route.is_current());
                (sink, settled, current)
            })
        } else {
            None
        };
        let has_header_before_commit = has_header;
        let (rows, show_header, commits, waiting) =
            if let Some((sink, settled, current)) = terminal_history {
                let first = if current { settled.upto } else { settled.from };
                let commits = current.then(|| {
                    (
                        sink,
                        rows.clone(),
                        settled.from..settled.upto,
                        has_header && settled.commit_header,
                        settled.artifacts,
                    )
                });
                let rows = if first != 0 {
                    Rc::from(&rows[first..])
                } else {
                    rows
                };
                let show_header =
                    has_header && !(settled.hide_header && (current || !settled.commit_header));
                (
                    rows,
                    show_header,
                    commits,
                    settled.waiting.filter(|_| current),
                )
            } else {
                (rows, has_header, None, None)
            };

        let lead = usize::from(show_header);
        let count = rows.len() + lead;
        if let Some(binding) = binding
            .as_ref()
            .filter(|_| inline_region && (count != 0 || inline_history_on))
        {
            let transcript = thread.transcript();
            let layout = InlineLayout {
                thread: thread_id.clone(),
                reset: transcript.reset_revision(),
                rows: transcript.layout_revision(),
                activity: transcript.activity_revision(),
                folds: activity.revision(),
                count,
                room,
                detailed,
                raw,
            };
            if self.inline_layout.as_ref() != Some(&layout) {
                let shrink = if inline_history_on
                    && self
                        .inline_layout
                        .as_ref()
                        .is_some_and(|last| last.count > count || last.detailed)
                {
                    binding.commit()
                } else {
                    None
                };
                self.inline_layout = Some(layout);
                binding.schedule_frame_callback(
                    cx.callback(move |_, _: Duration| {
                        if let Some(sink) = &shrink {
                            sink.shrink_region();
                        }
                    }),
                    None,
                );
            }
        } else {
            self.inline_layout = None;
        }

        let grew = self.counted != count;
        self.counted = count;
        if detailed || raw {
            self.activity = None;
        }
        if !detailed {
            let walk =
                (!raw).then(|| self.activity_walk(&rows, &thread, cells, reading.room, inline));
            activity.set_folds(walk.as_ref());
            if let Some(ids) = activity.take_reveal()
                && let Some(logical) = walk.and_then(|walk| walk.row(&ids))
            {
                let logical = logical + lead;
                ui.follow.scroll().ensure_index_visible(count - 1 - logical);
            }
        }
        self.show_marked(&marked, &thread, &rows, show_header, widget);

        if search.going_back()
            && let Some(binding) = binding.as_ref()
        {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::RestoreFind));
        }

        self.sync_marks(widget, &thread, &rows, &reading);
        let folds = transcript_strings::of(cx);
        let (texts, targets) = if reads {
            let fresh = self.row_text_cache.read(
                &thread,
                &rows,
                show_header,
                true,
                &reading,
                Some(disclosed),
            );
            let texts = self.keep_texts(fresh);
            let targets = copier.cutter().filter(|_| copier.active()).map(|cutter| {
                self.targets_of(
                    &texts,
                    &thread,
                    &rows,
                    show_header,
                    &reading,
                    (folds, &cutter),
                )
            });
            (Some(texts), targets)
        } else {
            (None, None)
        };
        let prev_unapplied = self
            .prepared
            .as_ref()
            .filter(|p| p.selection_plan.revision != self.applied_sync_gen.get())
            .map(|p| {
                (
                    p.selection_plan.find_hit.is_some(),
                    p.selection_plan.defer_reveal,
                )
            });
        let mut find_hit = None;
        let mut find_scroll_index = None;
        if let Some(texts) = &texts {
            if caret.read(texts) && search.reading() {
                if let Some(hit) = search
                    .current()
                    .and_then(|hit| shown_hit(hit, &scan, &rows, lead))
                {
                    if let Some((key, item)) = current_entry {
                        disclosed.pin(key, matches!(item, Item::Tool(_) | Item::Patch(_)));
                    }
                    caret.land(
                        Pos {
                            row: hit.row,
                            offset: hit.range.start,
                        },
                        &search.query().text(),
                    );
                }
                search.accepted();
            }
            if search.active() {
                let effective_hit = hit.or_else(|| {
                    prev_unapplied
                        .is_some_and(|(had_hit, _)| had_hit)
                        .then(|| search.current())
                        .flatten()
                });
                if let Some(hit) = effective_hit.and_then(|hit| shown_hit(hit, &scan, &rows, lead))
                {
                    if search.scrolls() {
                        find_scroll_index = Some(texts.index_of(hit.row));
                    }
                    find_hit = Some(hit);
                }
            } else if copier.active() {
                disclosed.set_found(None);
                if let Some(targets) = &targets {
                    copier.read(targets);
                }
            }
        } else {
            self.texts = None;
        }
        if !search.active() {
            disclosed.set_found(None);
        }
        self.selection_sync_gen = self.selection_sync_gen.wrapping_add(1);
        let selection_plan = SelectionPlan {
            revision: self.selection_sync_gen,
            row_count: count,
            texts: texts.clone(),
            find_hit,
            find_scroll_index,
            defer_reveal: grew || opened || prev_unapplied.is_some_and(|(_, defer)| defer),
            copy_active: !search.active() && copier.active(),
            caret_active: !search.active() && !copier.active() && caret.active(),
            caret_extending: !search.active() && !copier.active() && caret.extending(),
        };

        if let Some((sink, commit_rows, range, commit_header, mut artifacts)) = commits
            && (!range.is_empty() || commit_header)
        {
            let tokens = theme::Tokens::of(cx);
            let display_name = live
                .screen_slots()
                .chat
                .session_header
                .as_deref()
                .filter(|_| raw)
                .and_then(|session| session.model.as_ref())
                .and_then(|slug| {
                    screens
                        .select
                        .catalog
                        .presets
                        .iter()
                        .find(|preset| &preset.model == slug)
                        .map(|preset| preset.name.clone())
                });
            let committed_header = commit_header
                .then(|| {
                    build_header_widget(
                        &live,
                        facts,
                        display_name.as_deref(),
                        &tokens,
                        table,
                        &bullet,
                        raw,
                        headerless,
                        inline.then_some(room),
                    )
                })
                .flatten();
            let clock = screens.cells.clock;
            let today = separator::viewer_date(screens.agents.now, clock);
            let render_env = RowRenderEnv {
                prompt_surface: tokens.prompt_surface(cx, true),
                markdown: tokens.transcript_markdown(cx),
                control: tokens.dim().attrs(Attrs::DIM),
                focus: tokens.accent().attrs(Attrs::BOLD),
                tokens,
                agent_style: Style::new().attrs(Attrs::DIM),
                bullet,
                table,
                cells,
                folds,
                cwd: cwd.map(str::to_owned),
                detailed,
                raw,
                show_raw_reasoning,
                owned,
                has_header: has_header_before_commit,
                inline,
                room,
                today,
                clock,
                metrics: live.screen_slots().cells.clone(),
                marked,
                copier: copier.clone(),
                activity: activity.clone(),
                plan: plan.clone(),
                toggled: cx.map(Msg::Toggle),
            };
            let width = self.width;
            ui.inline_history.commit(
                cx,
                sink,
                &thread,
                &commit_rows[range.clone()],
                committed_header,
                range.map(|index| {
                    let row = &commit_rows[index];
                    render_env.draw(
                        &thread,
                        row,
                        index,
                        width,
                        artifacts.remove(&row.range.start),
                    )
                }),
            );
        }

        let item_keys = thread.transcript().item_keys();
        let prompts = owned.then(|| {
            self.list_rows
                .as_ref()
                .filter(|list| Rc::ptr_eq(&list.rows, &rows) && Rc::ptr_eq(&list.keys, &item_keys))
                .and_then(|list| list.prompts.clone())
                .unwrap_or_else(|| prompt_header::prompt_rows(&rows, thread.transcript()))
        });
        let prompt_context = prompts.as_ref().is_some_and(|prompts| !prompts.is_empty());
        let list_rows = Rc::new(ListRows {
            keys: item_keys,
            rows: rows.clone(),
            prompts,
            lead,
        });
        self.list_rows = Some(list_rows.clone());

        let current_leading = rows
            .first()
            .and_then(|row| thread.transcript().get(row.range.start))
            .map(|(key, _)| (thread.id().clone(), key.clone(), show_header));
        if let (Some((before_thread, before_key, before_header)), Some((now_thread, now_key, _))) = (
            std::mem::replace(&mut self.leading_item, current_leading),
            &self.leading_item,
        ) && !before_header
            && before_thread == *now_thread
            && before_key != *now_key
            && let Some(moved) = rows.iter().position(|row| {
                thread
                    .transcript()
                    .get(row.range.start)
                    .is_some_and(|(key, _)| *key == before_key)
            })
            && moved > 0
        {
            let transcript = thread.transcript();
            let index = rows[moved].range.start;
            let joins = (detailed || owned)
                && matches!(
                    index.checked_sub(1).and_then(|above| transcript.get(above)),
                    Some((_, Item::User(_)))
                )
                && transcript.timing_after(index.saturating_sub(1)).is_none();
            let is_user = matches!(transcript.get(index), Some((_, Item::User(_))));
            if !(is_user && joins) {
                let follow = ui.follow.clone();
                let moves = follow.moves();
                let key = Key::value(before_key);
                if let Some(binding) = binding.as_ref() {
                    binding.add_post_frame_callback(cx.map(move |_: Duration| {
                        Msg::SkipPrependedSeparator(follow.clone(), moves, key.clone())
                    }));
                } else {
                    cx.local_sender()(Msg::SkipPrependedSeparator(follow, moves, key));
                }
            }
        }

        if let Some(position) = ui.modes.take_restore(detailed) {
            let follow = ui.follow.clone();
            let moves = follow.moves();
            if let Some(binding) = binding.as_ref() {
                binding.add_post_frame_callback(cx.map(move |_: Duration| {
                    Msg::RestorePosition(follow.clone(), moves, detailed, position.clone())
                }));
            } else {
                self.restore_position(&follow, moves, detailed, position, cx);
            }
        }

        if !ui.follow.away() {
            ui.modes.note_visible(None);
            self.captured_scroll = None;
        } else if !ui.modes.browsing() {
            let stamp = (thread_id, ui.follow.scroll_gen(), self.width);
            if self.captured_scroll.as_ref() != Some(&stamp) {
                self.captured_scroll = Some(stamp);
                if let Some(binding) = binding.as_ref() {
                    binding.add_post_frame_callback(cx.map(|_: Duration| Msg::CaptureVisible));
                } else {
                    cx.local_sender()(Msg::CaptureVisible);
                }
            }
        }

        self.prepared = Some(Prepared {
            stamp,
            rows,
            plan,
            list_rows,
            texts,
            selection_plan,
            tail,
            waiting,
            has_header_before_commit,
            show_header,
            start_at_top,
            uses_snapshot,
            prompt_context,
        });
    }

    fn restore_position(
        &self,
        follow: &Follow,
        moves: u64,
        detailed: bool,
        position: SavedPosition,
        cx: &mut Cx<'_, Self>,
    ) {
        match position {
            SavedPosition::Tail => follow.jump_to_latest(),
            SavedPosition::Pixels(pixels) => follow.restore_pixels(pixels),
            SavedPosition::Anchor {
                key,
                inset,
                fallback,
            } => {
                let Some(rows) = self.list_rows.as_ref() else {
                    follow.restore_pixels(fallback);
                    return;
                };
                let Some(logical) = rows.logical_index(&key) else {
                    follow.restore_pixels(fallback);
                    return;
                };
                follow.cancel_beginning();
                follow.scroll().jump_to_index(rows.list_index(logical));
                if let Some(binding) = AppBinding::maybe_of(cx) {
                    let follow = follow.clone();
                    binding.add_post_frame_callback(cx.map(move |_: Duration| {
                        Msg::AlignPosition(follow.clone(), moves, detailed, key.clone(), inset)
                    }));
                } else {
                    cx.local_sender()(Msg::AlignPosition(
                        follow.clone(),
                        moves,
                        detailed,
                        key,
                        inset,
                    ));
                }
            }
        }
    }
}

impl StatefulWidget for Transcript {
    type State = ViewState;

    fn create_state(&self) -> Self::State {
        ViewState {
            layout: None,
            held_layout: None,
            activity: None,
            shown_mark: None,
            width: None,
            inline_layout: None,
            revealed_rows: None,
            scan_first: None,
            scan_match: None,
            left: Vec::new(),
            restoring: None,
            watching: None,
            marked: None,
            texts: None,
            row_text_cache: RowTextCache::default(),
            counted: 0,
            list_key: GlobalKey::new(),
            list_rows: None,
            targets: None,
            prepared: None,
            selection_sync_gen: 0,
            applied_sync_gen: Rc::new(Cell::new(0)),
            leading_item: None,
            captured_scroll: None,
        }
    }
}

impl_widget!(stateful eq Transcript);

impl State for ViewState {
    type Widget = Transcript;
    type Msg = Msg;

    fn init_state(&mut self, widget: &Transcript, cx: &mut Cx<'_, Self>) {
        self.watch(widget, cx);
    }

    fn did_change_dependencies(&mut self, widget: &Transcript, cx: &mut Cx<'_, Self>) {
        self.sync(widget, cx);
    }

    fn did_update_widget(&mut self, old: &Transcript, widget: &Transcript, cx: &mut Cx<'_, Self>) {
        if old.ui.follow != widget.ui.follow {
            self.list_key = GlobalKey::new();
            self.leading_item = None;
            self.captured_scroll = None;
            self.watch(widget, cx);
            if let Some(restore) = self.restoring.take() {
                restore.disarm();
            }
            self.left.retain(|(follow, _)| *follow != old.ui.follow);
            if !old.ui.follow.at_tail()
                && let Ok(position) = old.ui.follow.scroll().as_scroll_controller().try_position()
            {
                self.left.push((old.ui.follow.clone(), position.pixels()));
            }
            if let Some(at) = self
                .left
                .iter()
                .position(|(follow, _)| *follow == widget.ui.follow)
            {
                let (_, pixels) = self.left.remove(at);
                self.restoring = Some(Restore::arm(
                    widget.ui.follow.scroll().as_scroll_controller().clone(),
                    pixels,
                ));
            }
        }
        self.sync(widget, cx);
    }

    fn dispose(&mut self) {
        if let Some(restore) = self.restoring.take() {
            restore.disarm();
        }
        self.unwatch();
    }

    fn update(&mut self, msg: Msg, widget: &Transcript, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Room(width) => {
                if self.width == Some(width) {
                    return Rebuild::No;
                }
                self.width = Some(width);
                self.sync(widget, cx);
                Rebuild::Yes
            }
            Msg::Load(thread) => {
                let handlers = read::<Hs, _>(cx);
                cx.emit(&handlers.load_history, thread);
                Rebuild::No
            }
            Msg::Beginning(thread, state) => {
                let caret = &widget.ui.select;
                let (reading, selecting) = (widget.ui.follow.beginning(), caret.beginning());
                if reading || selecting {
                    match state {
                        HistoryState::Partial => {
                            let handlers = read::<Hs, _>(cx);
                            cx.emit(&handlers.load_history, thread);
                        }
                        HistoryState::Complete => {
                            if reading {
                                widget.ui.follow.finish_beginning();
                            }
                            caret.finish_beginning();
                        }
                        HistoryState::Failed => {
                            widget.ui.follow.cancel_beginning();
                            caret.cancel_beginning();
                        }
                        HistoryState::Loading => {}
                    }
                }
                Rebuild::No
            }
            Msg::Toggle(ids) => {
                widget.ui.activity.toggle(&ids);
                self.sync(widget, cx);
                Rebuild::Yes
            }
            Msg::Sync => {
                self.sync(widget, cx);
                Rebuild::Yes
            }
            Msg::RestoreFind => {
                widget.ui.find.go_back();
                Rebuild::No
            }
            Msg::CaptureVisible => {
                if !widget.ui.follow.away() {
                    widget.ui.modes.note_visible(None);
                    return Rebuild::No;
                }
                if widget.ui.modes.browsing() {
                    return Rebuild::No;
                }
                let Some(element) = cx.global_key_element(&self.list_key) else {
                    return Rebuild::No;
                };
                let Some(rows) = self.list_rows.clone() else {
                    return Rebuild::No;
                };
                let modes = widget.ui.modes.clone();
                let follow = widget.ui.follow.clone();
                let _ = cx.request_viewport(
                    move |viewport| {
                        if !viewport.has_current_layout_size()
                            || viewport.has_pending_rebuild(element)
                        {
                            return false;
                        }
                        if follow.away() && !modes.browsing() {
                            modes.note_visible(visible_top(viewport, element, &rows));
                        }
                        true
                    },
                    cx.callback_with(|_, _, _| Rebuild::No),
                );
                Rebuild::No
            }
            Msg::SkipPrependedSeparator(follow, moves, key) => {
                if follow != widget.ui.follow || follow.moves() != moves || !follow.away() {
                    return Rebuild::No;
                }
                let Some(element) = cx.global_key_element(&self.list_key) else {
                    return Rebuild::No;
                };
                let Some(logical) = self
                    .list_rows
                    .as_ref()
                    .and_then(|rows| rows.logical_index(&key))
                else {
                    return Rebuild::No;
                };
                let scroll = follow.scroll();
                let _ = cx.request_viewport(
                    move |viewport| {
                        if !viewport.has_current_layout_size()
                            || viewport.has_pending_rebuild(element)
                        {
                            return false;
                        }
                        with_render_list(viewport, element, |_, _, list| {
                            let (offset, _) = list.item_place(logical)?;
                            if offset == 0 {
                                let position = scroll.try_position().ok()?;
                                if position.pixels() > 0 {
                                    position.jump_to(position.pixels().saturating_sub(1));
                                }
                            }
                            Some(())
                        })
                        .is_some()
                    },
                    cx.callback_with(|_, _, _| Rebuild::No),
                );
                Rebuild::No
            }
            Msg::RestorePosition(follow, moves, detailed, position) => {
                if follow == widget.ui.follow
                    && follow.moves() == moves
                    && widget.detailed() == detailed
                {
                    self.restore_position(&follow, moves, detailed, position, cx);
                }
                Rebuild::No
            }
            Msg::AlignPosition(follow, moves, detailed, key, inset) => {
                if follow != widget.ui.follow
                    || follow.moves() != moves
                    || widget.detailed() != detailed
                {
                    return Rebuild::No;
                }
                let Some(element) = cx.global_key_element(&self.list_key) else {
                    return Rebuild::No;
                };
                let Some(logical) = self
                    .list_rows
                    .as_ref()
                    .and_then(|rows| rows.logical_index(&key))
                else {
                    return Rebuild::No;
                };
                let scroll = follow.scroll();
                let _ = cx.request_viewport(
                    move |viewport| {
                        if !viewport.has_current_layout_size()
                            || viewport.has_pending_rebuild(element)
                        {
                            return false;
                        }
                        with_render_list(viewport, element, |_, _, list| {
                            let (offset, height) = list.item_place(logical)?;
                            let clamped = i64::try_from(inset)
                                .unwrap_or(i64::MAX)
                                .min(i64::from(height.saturating_sub(1)));
                            let position = scroll.try_position().ok()?;
                            position.jump_to(position.pixels().saturating_sub(offset + clamped));
                            Some(())
                        })
                        .is_some()
                    },
                    cx.callback_with(|_, _, _| Rebuild::No),
                );
                Rebuild::No
            }
        }
    }

    fn build(&self, widget: &Transcript, cx: &mut Cx<'_, Self>) -> AnyWidget {
        if let TranscriptChrome::Live { inline_draft, .. } = widget.chrome {
            let starting = select::<SessionSlice, _, _>(cx, |session| {
                transcript_header::startup_draft(session)
            });
            if starting {
                let facts = select::<ScreenStates, _, _>(cx, |states| states.chat.status.clone());
                let cwd = select::<ThreadModel, _, _>(cx, |thread| {
                    thread.screen_slots().chat.cwd.clone()
                });
                let tokens = theme::Tokens::of(cx);
                let table = chat_strings::of(cx);
                let header = transcript_header::header(
                    transcript_header::startup_dir(cwd.as_deref(), &facts),
                    &facts,
                    &tokens,
                    table,
                    None,
                );
                let header: AnyWidget = if inline_draft {
                    header
                } else {
                    Align::new(Alignment::TOP_LEFT, header).into()
                };
                return Stack::new()
                    .fit(StackFit::Passthrough)
                    .alignment(Alignment::CENTER)
                    .child(header)
                    .into();
            }
        }

        let ui = &widget.ui;
        let search = &ui.find;
        let caret = &ui.select;
        let copier = &ui.copy;
        let activity = &ui.activity;
        let detailed = widget.detailed();
        let mark = ui.modes.selected();
        let reads = search.active() || caret.active() || caret.extending() || copier.active();
        let binding = AppBinding::maybe_of(cx);
        let inline_region = binding
            .as_ref()
            .is_some_and(|binding| binding.mode() == ScreenMode::Inline);
        let owned = widget.inline_history
            && binding
                .as_ref()
                .is_some_and(|binding| binding.mode() == ScreenMode::Fullscreen)
            && select::<TuiSettings, _, _>(cx, |settings| settings.transcript_owned);
        let inline = inline_region && !detailed;
        let inline_history_on = inline && widget.inline_history;
        let cells = cells_strings::of(cx);
        let room = Room {
            width: self.width.unwrap_or_else(|| Room::default().width),
            segmenter: segmenter_of(cx),
        };
        let reads_across_rows = reads || detailed || mark.is_some();
        let live = if reads_across_rows {
            watch::<ThreadModel, _>(cx)
        } else {
            let history = inline_history_on.then(|| ui.inline_history.clone());
            select::<ThreadModel, _, _>(cx, move |thread| {
                let transcript = thread.transcript();
                (
                    thread.id().clone(),
                    transcript.layout_revision(),
                    transcript.reset_revision(),
                    ActivityStamp::of(transcript, cells, room, inline),
                    thread.can_load_history(),
                    thread.history_state(),
                    thread.read_only(),
                    thread.last_submit().is_some(),
                    thread.screen_slots().chat.cwd.clone(),
                    thread.screen_slots().chat.session_header.clone(),
                    inline_history_on
                        .then(|| thread.last_ended().cloned())
                        .flatten(),
                    history
                        .as_ref()
                        .and_then(|history| history.blocker_settled(thread)),
                )
            });
            read::<ThreadModel, _>(cx)
        };
        let _usage =
            reads.then(|| select::<FeatureStates, _, _>(cx, |states| states.thread_usage.clone()));
        let (clock, today) = select::<ScreenStates, _, _>(cx, |states| {
            let clock = states.cells.clock;
            (clock, separator::viewer_date(states.agents.now, clock))
        });
        let metrics = select::<ThreadModel, _, _>(cx, |model| model.screen_slots().cells.clone());
        let facts = select::<ScreenStates, _, _>(cx, |states| states.chat.status.clone());
        let raw = select::<ScreenStates, _, _>(cx, |states| states.chat.raw_output);
        let headerless = select::<ScreenStates, _, _>(cx, |states| states.chat.headerless);
        let show_raw_reasoning =
            select::<ScreenStates, _, _>(cx, |states| states.cells.show_raw_reasoning);
        let collapse = select::<TuiSettings, _, _>(cx, |settings| settings.collapse_turn_details);
        let _rendering = select::<TuiSettings, _, _>(cx, |settings| settings.rendering);

        let thread = ui
            .held_find
            .thread()
            .or_else(|| ui.selected_tool.0.borrow().clone())
            .or_else(|| ui.selected_revision.0.borrow().held.clone())
            .unwrap_or_else(|| live.clone());

        let can_load = live.can_load_history();
        let header_present = header_available(&live, &facts, raw, headerless);
        let live_stamp = SyncStamp {
            thread: live.id().clone(),
            layout_revision: live.transcript().layout_revision(),
            reset_revision: live.transcript().reset_revision(),
            activity_stamp: ActivityStamp::of(live.transcript(), cells, room, inline),
            can_load,
            history_state: live.history_state(),
            read_only: live.read_only(),
            raw,
            headerless,
            collapse,
            owned,
            detailed,
            mark,
            width: self.width,
            reads,
            has_header: header_present,
            last_ended: inline_history_on
                .then(|| live.last_ended().cloned())
                .flatten(),
            blocker_settled: inline_history_on
                .then(|| ui.inline_history.blocker_settled(&live))
                .flatten(),
        };

        let (
            rows,
            plan,
            list_rows,
            texts,
            selection_plan,
            tail,
            waiting,
            has_header_before_commit,
            show_header,
            start_at_top,
            uses_snapshot,
            prompt_context,
        ) = match self.prepared.as_ref().filter(|p| p.stamp == live_stamp) {
            Some(p) => (
                p.rows.clone(),
                p.plan.clone(),
                p.list_rows.clone(),
                p.texts.clone(),
                Some(p.selection_plan.clone()),
                p.tail.clone(),
                p.waiting.clone(),
                p.has_header_before_commit,
                p.show_header,
                p.start_at_top,
                p.uses_snapshot,
                p.prompt_context,
            ),
            None => {
                // Rare same-frame race where a local Msg ran before a Provider update in the same
                // flush: render fresh pure rows now and queue a sync to reconcile controllers.
                cx.local_sender()(Msg::Sync);
                let Shown { rows, plan } = compute_rows(&thread, detailed, collapse, activity);
                let show_header = header_present && !can_load;
                let lead = usize::from(show_header);
                let item_keys = thread.transcript().item_keys();
                let prompts = owned.then(|| prompt_header::prompt_rows(&rows, thread.transcript()));
                let prompt_context = prompts.as_ref().is_some_and(|prompts| !prompts.is_empty());
                let list_rows = Rc::new(ListRows {
                    keys: item_keys,
                    rows: rows.clone(),
                    prompts,
                    lead,
                });
                let tail = rows
                    .last()
                    .and_then(|row| thread.transcript().get(row.range.end - 1))
                    .map(|(key, _)| key.clone());
                let start_at_top = thread.read_only() || header_present || headerless;
                (
                    rows,
                    plan,
                    list_rows,
                    None,
                    None,
                    tail,
                    None,
                    show_header,
                    show_header,
                    start_at_top,
                    reads_across_rows || ui.selected_revision.0.borrow().held.is_some(),
                    prompt_context,
                )
            }
        };

        if let Some(waiting) = waiting.clone() {
            crate::features::watch_artifact_readiness(cx, waiting);
        }

        let strings = l10n::of(cx);
        let tokens = theme::Tokens::of(cx);
        let table = chat_strings::of(cx);
        let bullet = strings.agent_line("").to_string();
        let display_name = live
            .screen_slots()
            .chat
            .session_header
            .as_deref()
            .filter(|_| raw)
            .and_then(|session| session.model.as_ref())
            .and_then(|slug| {
                let slug = slug.clone();
                select::<ScreenStates, _, _>(cx, move |states| {
                    states
                        .select
                        .catalog
                        .presets
                        .iter()
                        .find(|preset| preset.model == slug)
                        .map(|preset| preset.name.clone())
                })
            });
        let header = show_header
            .then(|| {
                build_header_widget(
                    &live,
                    &facts,
                    display_name.as_deref(),
                    &tokens,
                    table,
                    &bullet,
                    raw,
                    headerless,
                    inline.then_some(room),
                )
            })
            .flatten();

        let lead = usize::from(header.is_some());
        let count = rows.len() + lead;
        let thread_id = thread.id().clone();
        let cwd = thread
            .screen_slots()
            .chat
            .cwd
            .as_deref()
            .or(facts.cwd.as_deref())
            .map(str::to_owned);
        let marked = mark
            .and_then(|nth| nth_user(thread.transcript(), nth))
            .map(|(key, _)| key.clone());
        let render_env = Rc::new(RowRenderEnv {
            prompt_surface: tokens.prompt_surface(cx, true),
            markdown: tokens.transcript_markdown(cx),
            control: tokens.dim().attrs(Attrs::DIM),
            focus: tokens.accent().attrs(Attrs::BOLD),
            tokens,
            agent_style: Style::new().attrs(Attrs::DIM),
            bullet,
            table,
            cells,
            folds: transcript_strings::of(cx),
            cwd,
            detailed,
            raw,
            show_raw_reasoning,
            owned,
            has_header: has_header_before_commit,
            inline,
            room,
            today,
            clock,
            metrics,
            marked,
            copier: copier.clone(),
            activity: activity.clone(),
            plan,
            toggled: cx.map(Msg::Toggle),
        });
        let draw_rows = rows.clone();
        let draw: DrawRow = Rc::new(move |thread, listed| {
            render_env.draw(thread, &draw_rows[listed - lead], listed, None, None)
        });
        let item_keys = list_rows.keys.clone();
        let finder_rows = list_rows.clone();
        let finder = move |key: &Key| Some(finder_rows.list_index(finder_rows.logical_index(key)?));
        let snapshot = uses_snapshot.then_some(thread.clone());
        let listed_thread = thread_id.clone();
        let list = ListView::builder(count, move |index| {
            let listed = count - 1 - index;
            if listed == 0
                && let Some(header) = &header
            {
                return header.clone();
            }
            let row = &rows[listed - lead];
            let Some(key) = item_keys.get(row.range.start) else {
                return AnyWidget::default();
            };
            let fold_end = match &row.kind {
                Kind::Prompt(fold) => Some(fold.last),
                _ => None,
            };
            let mounted: AnyWidget = MountedRow {
                thread: listed_thread.clone(),
                item: key.clone(),
                range: row.range.clone(),
                fold_end,
                listed,
                snapshot: snapshot.clone(),
                draw: draw.clone(),
            }
            .into();
            mounted.with_key(Key::value(key.clone()))
        })
        .find_index(finder)
        .controller(ui.follow.scroll())
        .reverse(true)
        .shrink_wrap(true);
        // sp-page T1: the rows do not paint what is selected of their text yet (ADR-029: the
        // item's builder asks `ListView::selection_of`); the text, copy and Find read the model.
        let list = match &texts {
            Some(texts) => {
                let texts = texts.clone();
                list.item_text(move |index, sink| {
                    let text = texts.scan_text(texts.index_of(index));
                    sink.give(ItemText::new(&text))
                })
            }
            None => list,
        };
        let list = AnyWidget::from(list).with_key(&self.list_key);
        let list: AnyWidget = if inline_region {
            list
        } else if start_at_top {
            Align::new(Alignment::TOP_LEFT, list).into()
        } else {
            Align::new(Alignment::BOTTOM_LEFT, list).into()
        };
        let list: AnyWidget = WheelPolicy { child: list }.into();
        let send = cx.local_sender();
        let follow = ui.follow.clone();
        let modes = ui.modes.clone();
        let loading = thread_id.clone();
        let list: AnyWidget = NotificationListener::<ScrollNotification>::new(list)
            .on_notification(move |scroll| {
                let metrics = scroll.metrics;
                let distance = metrics.max_scroll_extent.saturating_sub(metrics.pixels);
                if can_load && scroll.depth() == 0 && distance <= 3 {
                    send(Msg::Load(loading.clone()));
                }
                if scroll.depth() == 0 {
                    follow.on_scroll_notification(metrics.pixels);
                    if follow.away() {
                        send(Msg::CaptureVisible);
                    } else {
                        modes.note_visible(None);
                    }
                }
                if !follow.away() {
                    follow.clear_unseen();
                } else if follow.selection_cleared() && !follow.at_tail() {
                    send(Msg::Sync);
                }
                false
            })
            .into();
        let wheel = ui.follow.clone();
        let list: AnyWidget = NotificationListener::<OverscrollNotification>::new(list)
            .on_notification(move |scroll| {
                wheel.cancel_beginning();
                if scroll.depth() == 0
                    && scroll.overscroll < 0
                    && wheel.selection_cleared()
                    && wheel.at_tail()
                {
                    wheel.jump_to_latest();
                }
                false
            })
            .into();
        let list = thread_scope(&thread_id, list);
        let host = SelectionHost {
            child: list,
            thread: thread_id,
            selection: ui.selection.clone(),
            follow: ui.follow.clone(),
            detailed,
            raw,
            find: ui.find.clone(),
            select: ui.select.clone(),
            copy: ui.copy.clone(),
        };
        let tail_news = TailNews {
            item: tail,
            follow: ui.follow.clone(),
            child: host.clone().into(),
        };
        let width = self.width;
        let changed = cx.local_sender();
        let prompt_context = prompt_context.then(|| {
            (
                thread,
                list_rows,
                self.list_key.clone(),
                ui.follow.clone(),
                prompt_header::Held {
                    selection: ui.selection.clone(),
                    find: ui.find.clone(),
                    modes: ui.modes.clone(),
                    select: ui.select.clone(),
                    copy: ui.copy.clone(),
                    activity: ui.activity.clone(),
                },
                mark.is_none() && !caret.active(),
            )
        });
        let pane: AnyWidget = LayoutBuilder::new(move |_, bounds| {
            if Some(bounds.max_width) != width {
                changed(Msg::Room(bounds.max_width));
            }
            if let Some((thread, rows, list, follow, held, interactive)) = &prompt_context {
                let child = prompt_header::Reader {
                    child: host.child.clone(),
                    list: list.clone(),
                    rows: rows.clone(),
                    thread: thread.clone(),
                    follow: follow.clone(),
                    held: held.clone(),
                    interactive: *interactive,
                    room: (bounds.max_width, bounds.max_height),
                };
                TailNews {
                    child: SelectionHost {
                        child: child.into(),
                        ..host.clone()
                    }
                    .into(),
                    ..tail_news.clone()
                }
                .into()
            } else {
                tail_news.clone().into()
            }
        })
        .into();

        let show_blossom = match widget.chrome {
            TranscriptChrome::Live { allow_blossom, .. } => {
                allow_blossom
                    && !detailed
                    && facts.animations
                    && facts.empty_state
                    && !raw
                    && blossom::startup_only(live.transcript())
                    && live.last_submit().is_none()
                    && !live.read_only()
            }
            TranscriptChrome::Fixed { .. } => false,
        };

        let mut stack = Stack::new()
            .fit(StackFit::Passthrough)
            .alignment(Alignment::CENTER)
            .child(pane)
            .child(
                Positioned::new(ModeSelectionSync {
                    ui: ui.clone(),
                    plan: selection_plan,
                    applied: self.applied_sync_gen.clone(),
                })
                .top(0)
                .left(0)
                .width(0)
                .height(0),
            );
        if show_blossom {
            stack = stack.child(blossom::welcome());
        }
        if inline_history_on && let Some(waiting) = waiting {
            stack = stack.child(
                Positioned::new(crate::widgets::interest::Interest::new(
                    waiting,
                    AnyWidget::default(),
                ))
                .top(0)
                .left(0)
                .width(0)
                .height(0),
            );
        }
        stack.into()
    }
}

/// Applies Find / Copy / Select `SelectionAreaController` requests during `flush_build` (after
/// `MouseTracker::before_frame` and before `MouseTracker::after_frame`), keeping `Transcript::build`
/// pure while landing selections on the freshly mounted `SelectableList` in the same frame.
#[derive(Clone)]
struct ModeSelectionSync {
    ui: ThreadUi,
    plan: Option<SelectionPlan>,
    applied: Rc<Cell<u64>>,
}

impl PartialEq for ModeSelectionSync {
    fn eq(&self, other: &Self) -> bool {
        self.ui == other.ui
            && Rc::ptr_eq(&self.applied, &other.applied)
            && self.plan.as_ref().map(|p| p.revision) == other.plan.as_ref().map(|p| p.revision)
    }
}

#[derive(Default)]
struct ModeSelectionSyncState {
    applied: u64,
    laid_out_count: usize,
}

impl ModeSelectionSyncState {
    fn reveal_index(cx: &mut Cx<'_, Self>, follow: &Follow, index: usize, defer: bool) {
        match AppBinding::maybe_of(cx) {
            Some(binding) if defer => {
                let follow = follow.clone();
                binding.add_post_frame_callback(cx.callback(move |_, _: Duration| {
                    follow.scroll().ensure_index_visible(index);
                }));
            }
            _ => follow.scroll().ensure_index_visible(index),
        }
    }

    fn apply(&mut self, widget: &ModeSelectionSync, cx: &mut Cx<'_, Self>) {
        let Some(plan) = &widget.plan else {
            return;
        };
        if self.applied == plan.revision {
            return;
        }
        self.applied = plan.revision;
        widget.applied.set(plan.revision);
        let row_count = plan.row_count;
        let needs_layout = plan.defer_reveal || row_count != self.laid_out_count;
        if row_count != self.laid_out_count {
            match AppBinding::maybe_of(cx) {
                Some(binding) => binding.add_post_frame_callback(cx.callback(
                    move |state: &mut Self, _: Duration| {
                        state.laid_out_count = row_count;
                    },
                )),
                None => self.laid_out_count = row_count,
            }
        }
        let ui = &widget.ui;
        let caret = &ui.select;
        let copier = &ui.copy;
        if let Some(texts) = &plan.texts {
            if let Some(hit) = &plan.find_hit {
                if let Some(index) = plan.find_scroll_index {
                    Self::reveal_index(cx, &ui.follow, index, needs_layout);
                }
                texts.select_in_row(
                    &ui.follow.scroll(),
                    &ui.selection.controller(),
                    hit.row,
                    hit.range.start,
                    hit.range.end,
                );
            } else if plan.copy_active {
                copier.show(texts, &ui.selection, &ui.follow.scroll());
                if let Some(row) = copier.reveal() {
                    Self::reveal_index(cx, &ui.follow, texts.index_of(row), needs_layout);
                }
            } else if plan.caret_active || plan.caret_extending {
                if plan.caret_active {
                    caret.show(texts, &ui.selection, &ui.follow.scroll());
                } else {
                    caret.show_extension(texts, &ui.selection, &ui.follow.scroll());
                }
                if let Some(row) = caret.reveal() {
                    Self::reveal_index(cx, &ui.follow, texts.index_of(row), needs_layout);
                }
            }
            caret.decorate(Some(texts), &ui.selection, &ui.follow.scroll());
        } else {
            caret.decorate(None, &ui.selection, &ui.follow.scroll());
        }
    }
}

impl StatefulWidget for ModeSelectionSync {
    type State = ModeSelectionSyncState;

    fn create_state(&self) -> Self::State {
        ModeSelectionSyncState::default()
    }
}

impl_widget!(stateful eq ModeSelectionSync);

impl State for ModeSelectionSyncState {
    type Widget = ModeSelectionSync;
    type Msg = ();

    fn did_change_dependencies(&mut self, widget: &ModeSelectionSync, cx: &mut Cx<'_, Self>) {
        self.apply(widget, cx);
    }

    fn did_update_widget(
        &mut self,
        old: &ModeSelectionSync,
        widget: &ModeSelectionSync,
        cx: &mut Cx<'_, Self>,
    ) {
        if old.ui.follow != widget.ui.follow {
            self.laid_out_count = 0;
        }
        self.apply(widget, cx);
    }

    fn build(&self, _widget: &ModeSelectionSync, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        SizedBox::shrink().into()
    }
}

/// Optional native wheel speed policy of the transcript list.
#[derive(Clone, PartialEq)]
struct WheelPolicy {
    child: AnyWidget,
}

impl StatelessWidget for WheelPolicy {
    fn build(&self, cx: &mut BuildCx<'_>) -> AnyWidget {
        let step = select::<TuiSettings, _, _>(cx, |settings| settings.wheel_rows_per_event);
        let list = self.child.clone();
        match step {
            Some(step) => {
                let max_step = (i32::MAX as f32).next_down();
                let step = (step as f32).clamp(f32::from_bits(1), max_step);
                ScrollConfiguration::new(ScrollBehavior::fixed(step), list).into()
            }
            None => list,
        }
    }
}

impl_widget!(stateless eq WheelPolicy);

type DrawRow = Rc<dyn Fn(&ThreadModel, usize) -> AnyWidget>;

/// A mounted item keeps its identity as the provider publishes new versions of its contents.
#[derive(Clone)]
struct MountedRow {
    thread: ThreadId,
    item: ItemKey,
    range: Range<usize>,
    fold_end: Option<usize>,
    listed: usize,
    snapshot: Option<Rc<ThreadModel>>,
    draw: DrawRow,
}

impl PartialEq for MountedRow {
    fn eq(&self, other: &Self) -> bool {
        self.listed == other.listed && Rc::ptr_eq(&self.draw, &other.draw)
    }
}

impl StatelessWidget for MountedRow {
    fn build(&self, cx: &mut BuildCx<'_>) -> AnyWidget {
        let Some(snapshot) = &self.snapshot else {
            let (thread_id, item, range, fold_end) = (
                self.thread.clone(),
                self.item.clone(),
                self.range.clone(),
                self.fold_end,
            );
            let stamp = select::<ThreadModel, _, _>(cx, move |thread| {
                let transcript = thread.transcript();
                if thread.id() != &thread_id || transcript.get(range.start)?.0 != &item {
                    return None;
                }
                let revision = range
                    .clone()
                    .filter_map(|at| transcript.item_revision(transcript.get(at)?.0))
                    .max();
                Some((
                    revision,
                    transcript.is_agent_streaming(&item),
                    transcript.timing_after(range.end - 1),
                    fold_end.and_then(|end| transcript.timing_after(end)),
                ))
            });
            return if stamp.is_some() {
                (self.draw)(&read::<ThreadModel, _>(cx), self.listed)
            } else {
                AnyWidget::default()
            };
        };
        select::<ThreadModel, _, _>(cx, |_| ());
        (self.draw)(snapshot, self.listed)
    }
}

impl_widget!(stateless eq MountedRow);

/// Observes live-tail revisions independently from the list so the follow control shows unseen
/// activity without forcing list rebuilds.
#[derive(Clone, PartialEq)]
struct TailNews {
    item: Option<ItemKey>,
    follow: Follow,
    child: AnyWidget,
}

#[derive(Default)]
struct TailState {
    last: Option<(ThreadId, ItemKey, u64)>,
}

impl TailState {
    fn sync(&mut self, widget: &TailNews, cx: &mut Cx<'_, Self>) {
        let tail = widget.item.as_ref().and_then(|item| {
            let thread = read::<ThreadModel, _>(cx);
            let revision = thread.transcript().item_revision(item)?;
            Some((thread.id().clone(), item.clone(), revision))
        });
        if let (Some(before), Some(now)) = (&self.last, &tail)
            && before.0 == now.0
            && before != now
        {
            widget.follow.note_activity();
        }
        self.last = tail;
    }
}

impl StatefulWidget for TailNews {
    type State = TailState;

    fn create_state(&self) -> TailState {
        TailState::default()
    }
}

impl State for TailState {
    type Widget = TailNews;
    type Msg = ();

    fn did_change_dependencies(&mut self, widget: &TailNews, cx: &mut Cx<'_, Self>) {
        self.sync(widget, cx);
    }

    fn did_update_widget(&mut self, _old: &TailNews, widget: &TailNews, cx: &mut Cx<'_, Self>) {
        self.sync(widget, cx);
    }

    fn build(&self, widget: &TailNews, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let item = widget.item.clone();
        let _ = select::<ThreadModel, _, _>(cx, move |thread| {
            let item = item.as_ref()?;
            let revision = thread.transcript().item_revision(item)?;
            Some((thread.id().clone(), item.clone(), revision))
        });
        widget.child.clone()
    }
}

impl_widget!(stateful eq TailNews);
