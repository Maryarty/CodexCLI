//! One row of the list as a widget (`RowView`) and as text (`text_of`, the list's `item_text`).
//! The plan of rows is `plan.rs`, the fold's tile `fold_tile.rs`, the words of a run of calls
//! `calls.rs`; the cell itself is `cells/`. A row selects its own items from the thread, so a
//! streamed delta rebuilds the row it changes and nothing else.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rtwk::foundation::{Listenable, ListenableBuilder, ValueNotifier};
use rtwk::gestures::{ExcludeSelection, MouseRegion, PointerEvent};
use rtwk::layout::{
    Border, BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize, Padding,
    Row as FlexRow, SizedBox,
};
use rtwk::provider::{Provider, read, select};
use rtwk::style::{Attrs, Glyphs, Span, Style};
use rtwk::text::{RenderStyledParagraph, Text, TextWrap, segmenter_of};
use rtwk::{
    AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget, map_static,
};
use rtwk_render::HitTestResult;
use rtwk_rich::markdown::{
    Block, Definitions, Glyphs as MdGlyphs, MarkdownLinkTap, MarkdownTheme, MarkdownView,
    MathDelimiters, MdBlock, MdCodeBlock, MdInline, MdList, MdListItem, MdTable, list_markers,
};

use codex_tui_core::app::facts::{Rendering, TuiSettings};
use codex_tui_core::data::links::web_destination;
use codex_tui_core::features::resumed_with_daybreak;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::backtrack::nth_user;
use codex_tui_core::screens::cells::RuntimeMetrics;
use codex_tui_core::screens::chat::SessionHeader;
use codex_tui_core::threads::citations::{self, Directive};
use codex_tui_core::threads::{
    CollabEvent, Item, ItemGroup, ItemKey, SubAgentKind, ThreadModel, ToolStatus, TurnState,
    TurnTiming, inline_vis, local_links, stream_preview,
};

use super::calls;
use super::find::{self, Disclosure};
use super::fold_tile::{self, DisclosureTile, FoldTile};
use super::modes::{OpenSet, Opened, TranscriptModes};
use super::plan::{At, FoldKind, Plan, Row};
use crate::app::theme::Tokens;
use crate::pages::session::cells::separator::Viewer;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::text::{Env, Room, run_texts};
use crate::pages::session::cells::{self, CellEnv, Place, separator};
use crate::pages::session::strings::Strings as Chat;
use crate::pages::session::thread_ui::Modes;
use crate::pages::session::{strings as chat_strings, transcript_header};
use crate::widgets::measure::Measure;

/// What a row shows besides its items' text: their revisions, whether the agent still writes,
/// the output lines of a running command.
type Stamp = (Vec<Option<u64>>, bool, Option<usize>);

fn stamp(t: &ThreadModel, at: &[At]) -> Stamp {
    let tr = t.transcript();
    let same = |a: &At| tr.get(a.index).filter(|(k, _)| **k == a.key);
    (
        at.iter()
            .map(|a| same(a).and_then(|(k, _)| tr.item_revision(k)))
            .collect(),
        tr.is_agent_streaming(&at[0].key),
        tr.streamed_shell_output_line_count(&at[0].key),
    )
}

/// A row as a widget.
#[derive(Clone)]
pub struct RowView {
    pub row: Row,
    pub open: OpenSet,
    /// The detailed transcript (Ctrl+T).
    pub detailed: bool,
    /// Inline, the width the region has: a row committed to the terminal's history cannot ask a
    /// `LayoutBuilder` for it, so it is told.
    pub room: Option<Room>,
}

impl PartialEq for RowView {
    fn eq(&self, other: &Self) -> bool {
        self.row == other.row
            && self.detailed == other.detailed
            && self.room == other.room
            && Rc::ptr_eq(&self.open, &other.open)
    }
}

impl_widget!(stateless eq RowView);

impl StatelessWidget for RowView {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let row = self.row(cx);
        match self.room {
            Some(room) => Provider::value(room).child(row).into(),
            None => row,
        }
    }
}

impl RowView {
    fn row(&self, cx: &mut Cx<'_>) -> AnyWidget {
        match &self.row {
            Row::Header => header(cx, self.detailed, self.room),
            // copy mode marks the cell its target is in: the row hears the cursor move; browsing
            // marks a prompt: a prompt's row hears the mode too
            Row::Cell {
                at,
                end,
                joins,
                first,
            } => {
                let (row, at, end, joins, first) =
                    (self.clone(), at.to_vec(), *end, *joins, *first);
                let ats = at.clone();
                let prompt = select::<ThreadModel, bool, _>(cx, move |t| {
                    matches!(
                        ats.first().and_then(|a| t.transcript().get(a.index)),
                        Some((_, Item::User(_)))
                    )
                });
                let modes = read::<TranscriptModes, _>(cx);
                let target: Rc<dyn Listenable> = modes.copy.target.clone();
                let retained: Rc<dyn Listenable> = modes.retained.clone();
                let browsing = Provider::<Modes>::maybe_of(cx, false)
                    .filter(|_| prompt)
                    .map(|modes| modes.listenable() as Rc<dyn Listenable>);
                let hear = Rc::new(<dyn Listenable>::merge([
                    Some(target),
                    Some(retained),
                    browsing,
                ]));
                ListenableBuilder::new(hear, move |cx, _| row.cell(cx, &at, end, joins, first))
                    .into()
            }
            Row::Completion { head, end } => {
                let modes = read::<TranscriptModes, _>(cx);
                let retained = modes.retained.clone();
                let (head, end, room) = (head.clone(), *end, self.room);
                ListenableBuilder::new(retained.clone(), move |cx, _| {
                    if retained.with(|map| map.contains_key(&head)) {
                        return SizedBox::shrink().into();
                    }
                    completion(cx, &head, end, room)
                })
                .into()
            }
            Row::Fold {
                kind,
                head,
                hidden,
                end,
            } => FoldTile {
                kind: *kind,
                head: head.clone(),
                end: *end,
                rows: Rc::new(hidden.clone()),
                open: self.open.clone(),
                room: self.room,
            }
            .into(),
        }
    }
}

/// The session heading: the raw one in raw output (`alt+r`), the daybreak notice under it when
/// the session was resumed with Daybreak on.
fn header(cx: &mut Cx<'_>, _detailed: bool, room: Option<Room>) -> AnyWidget {
    let (session, daybreak) =
        select::<ThreadModel, (Option<Rc<SessionHeader>>, bool), _>(cx, |t| {
            (
                t.screen_slots().chat.session_header.clone(),
                resumed_with_daybreak(t.view()),
            )
        });
    let model = session
        .as_deref()
        .and_then(|s| s.model.clone());
    let (raw, facts, display_name) = select::<ScreenStates, _, _>(cx, move |s| {
        let display_name = model.as_ref().filter(|_| s.chat.raw_output).and_then(|slug| {
            s.select
                .catalog
                .presets
                .iter()
                .find(|preset| &preset.model == slug)
                .map(|preset| preset.name.clone())
        });
        (s.chat.raw_output, s.chat.status.clone(), display_name)
    });
    let tokens = Tokens::of(cx);
    let strings = chat_strings::of(cx);
    let heading = match (&session, raw) {
        (Some(session), true) => {
            transcript_header::raw_header(session, &facts, display_name.as_deref(), strings)
        }
        _ => {
            let cwd = session.as_ref().map(|h| h.cwd.as_str());
            transcript_header::header(
                transcript_header::startup_dir(cwd, &facts),
                &facts,
                &tokens,
                strings,
                room,
            )
        }
    };
    let heading = if daybreak {
        transcript_header::with_daybreak(heading, &tokens, cells::strings::of(cx).bullet)
    } else {
        heading
    };
    // `Row::Header` has no `region_text`: exclude it from `SelectionArea` so the caret and drags
    // stay on the transcript's rows.
    ExcludeSelection::new(heading).into()
}

/// The turn's closing `Worked for ...` row (not part of `region_text`, excluded from selection).
fn completion(cx: &mut Cx<'_>, head: &ItemKey, end: usize, room: Option<Room>) -> AnyWidget {
    let turn = head.turn.clone();
    let (timing, metrics) =
        select::<ThreadModel, (Option<TurnTiming>, Option<RuntimeMetrics>), _>(cx, move |t| {
            (
                t.transcript().timing_after(end),
                t.screen_slots().cells.metrics(&turn).copied(),
            )
        });
    let viewer = select::<ScreenStates, Viewer, _>(cx, Viewer::of);
    let cells = cells::strings::of(cx);
    let facts = viewer.facts(metrics.as_ref());
    match timing
        .and_then(|timing| separator::completion(timing, facts, cells, room.map(|r| r.width)))
    {
        Some(done) => ExcludeSelection::new(done).into(),
        None => SizedBox::shrink().into(),
    }
}

impl RowView {
    /// One cell of the transcript, with a disclosure's control answering to the open set.
    fn cell(
        &self,
        cx: &mut Cx<'_>,
        at: &[At],
        end: Option<usize>,
        joins: bool,
        top: bool,
    ) -> AnyWidget {
        let ats = at.to_vec();
        let ((_, streaming, lines), timing, metrics) =
            select::<ThreadModel, (Stamp, Option<TurnTiming>, Option<RuntimeMetrics>), _>(
                cx,
                move |t| {
                    let turn = &ats[0].key.turn;
                    (
                        stamp(t, &ats),
                        end.and_then(|i| t.transcript().timing_after(i)),
                        t.screen_slots().cells.metrics(turn).copied(),
                    )
                },
            );
        let (raw, show_raw_reasoning, viewer) =
            select::<ScreenStates, (bool, bool, Viewer), _>(cx, |s| {
                (s.chat.raw_output, s.cells.show_raw_reasoning, Viewer::of(s))
            });
        let thread = read::<ThreadModel, _>(cx);
        let modes = read::<TranscriptModes, _>(cx);
        let copy = modes.copy.clone();
        let retained_map = modes.retained.value();
        let marked = Provider::<Modes>::maybe_of(cx, false).and_then(|modes| modes.selected());
        let tr = thread.transcript();
        let mut is_retained = false;
        let owned_items: Vec<(ItemKey, Item)> = at
            .iter()
            .filter_map(|a| {
                if let Some(item) = retained_map.get(&a.key) {
                    is_retained = true;
                    Some((a.key.clone(), item.clone()))
                } else {
                    tr.get(a.index)
                        .filter(|(k, _)| **k == a.key)
                        .map(|(k, item)| (k.clone(), item.clone()))
                }
            })
            .collect();
        let Some((key, first)) = owned_items.first() else {
            return AnyWidget::default();
        };
        let tokens = Tokens::of(cx);
        let markdown = tokens.transcript_markdown(cx);
        let surface = tokens.prompt_surface(cx, true);
        let cells = cells::strings::of(cx);
        // the oracle's `"• ".dim()`: the modifier, over whatever colour the cell has
        let bullet_style = Style::new().attrs(Attrs::DIM);
        let env = CellEnv {
            tokens: &tokens,
            markdown: &markdown,
            prompt_surface: &surface,
            chat: chat_strings::of(cx),
            cells,
            bullet: cells.bullet,
            bullet_style: &bullet_style,
            cwd: thread.screen_slots().chat.cwd.as_deref(),
            detailed: self.detailed,
            raw,
            show_raw_reasoning,
        };
        // In the detailed transcript, reasoning entries can sit between adjacent computer calls of
        // the same turn; the call after them still joins the computer activity without a blank row.
        let joins_computer = cell_joins_computer(&thread, at, first);
        let first_visible = top
            || Provider::<Plan>::maybe_of(cx, false)
                .is_some_and(|plan| is_first_visible(&thread, &plan, key, show_raw_reasoning));
        let place = Place {
            inline_room: self.room,
            separator: !first_visible && !joins_computer,
            joins_prompt: joins,
            // the prompt a browsing sheet marks: the nth the reader chose
            highlighted: marked
                .and_then(|nth| nth_user(tr, nth))
                .is_some_and(|(marked, _)| *marked == *key),
            streaming: if is_retained { false } else { streaming },
            streamed_shell_output_lines: if is_retained { None } else { lines },
            fill: copy.fill_of(key, tr.item_revision(key)),
            rest: owned_items
                .iter()
                .skip(1)
                .filter_map(|(_, item)| match item {
                    Item::Tool(tool) => Some(tool.clone()),
                    _ => None,
                })
                .collect(),
        };
        let drawn = workspace_or_agent_cell(cx, first, &env, &place)
            .unwrap_or_else(|| cells::cell(first, &env, &place));
        // an image the thread saved or viewed reads its preview through the host's snapshot door
        let drawn = match crate::features::artifact_source(thread.id(), key, first) {
            Some(source) => crate::features::artifact_scope(source, drawn),
            None => drawn,
        };
        let drawn = if self.room.is_some()
            && matches!(
                first,
                Item::Plan { .. } | Item::ImageView { .. } | Item::Generated(_)
            ) {
            super::inline::measure_for_inline(cx, drawn)
        } else {
            drawn
        };
        let cell = self.disclosing(cx, key.clone(), drawn);
        let facts = viewer.facts(metrics.as_ref());
        // Keep `cell` as child 0 of the same Column whether or not the turn's completion separator
        // has arrived yet, so `DisclosureTile` stays mounted and retains F4 focus across turn end.
        let mut col = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(cell);
        let timing = if is_retained { None } else { timing };
        if let Some(done) = timing.and_then(|timing| {
            separator::completion(timing, facts, cells, self.room.map(|room| room.width))
        }) {
            // The completion row is not part of `region_text`: exclude it from `SelectionArea`.
            col = col.child(ExcludeSelection::new(done));
        }
        col.into()
    }

    /// `cell` as the disclosing cell of the item `key` (`fold_tile::DisclosureTile`): open while
    /// the open set holds it, its control a stop of F4's walk. Only the tile reads the set and the
    /// focus, so a change rebuilds this cell and not the list.
    fn disclosing(&self, _: &mut Cx<'_>, key: ItemKey, cell: AnyWidget) -> AnyWidget {
        DisclosureTile {
            key,
            open: self.open.clone(),
            cell,
        }
        .into()
    }
}

/// Monotonic generation bumped by [`Selectable`](super::selection::Selectable) whenever
/// disclosures, folded-run member reveals, or retained snapshots change, so `Rows` rebuilds its
/// `ListView::region_text` and drops stale cached item lengths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextGeneration(pub u64);

/// Pointer-compared wrapper around `Rc<ThreadModel>` so `ValueNotifier<Option<ThreadPtr>>` holds
/// the latest thread for lazy `region_text` reads without cloning the model or subscribing `Rows`
/// to every streamed delta.
#[derive(Clone)]
struct ThreadPtr(Rc<ThreadModel>);

impl PartialEq for ThreadPtr {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Shared lazy handle to the latest `ThreadModel`, kept current by `TailObserver` so `RowsState`
/// does not call `watch::<ThreadModel>` and rebuild `ListView` on every streamed delta.
#[derive(Clone)]
pub struct LiveThread(Rc<ValueNotifier<Option<ThreadPtr>>>);

impl Default for LiveThread {
    fn default() -> Self {
        Self(Rc::new(ValueNotifier::new(None)))
    }
}

impl PartialEq for LiveThread {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl LiveThread {
    pub fn set(&self, thread: Rc<ThreadModel>) {
        self.0.set_value(Some(ThreadPtr(thread)));
    }

    fn with<R>(&self, f: impl FnOnce(&ThreadModel) -> R) -> Option<R> {
        self.0.with(|slot| slot.as_ref().map(|ptr| f(&ptr.0)))
    }
}

/// What the list's text reads, as it is now: a lazy handle to the thread and the tables and clock
/// that go with it. Read in the list's build without watching `ThreadModel` on every delta.
#[derive(Clone)]
pub struct Seen {
    pub thread: LiveThread,
    pub cells: &'static Strings,
    pub chat: &'static Chat,
    pub fold: &'static super::strings::Strings,
    pub clock: Viewer,
    pub modes: TranscriptModes,
}

impl Seen {
    /// Subscribes only to `TextGeneration` (disclosures / retained snapshots) and the clock viewer
    /// settings, reading the thread lazily through `live` without rebuilding `ListView` on deltas.
    pub fn of_live<S: 'static>(cx: &mut Cx<'_, S>, live: LiveThread) -> Seen {
        let _ = Provider::<TextGeneration>::maybe_of(cx, true);
        Seen {
            thread: live,
            cells: cells::strings::of(cx),
            chat: chat_strings::of(cx),
            fold: super::strings::of(cx),
            clock: select::<ScreenStates, Viewer, _>(cx, Viewer::of),
            modes: read::<TranscriptModes, _>(cx).as_ref().clone(),
        }
    }
}

/// `ListView::region_text` over the plan: the text of row `i` (oldest first) as `seen` has the
/// thread, several lines for a cell of several rows. A selection, Find and copy read the rows the
/// list has not built through it. The thread is read lazily through `LiveThread`, so streamed
/// deltas do not rebuild `ListView`.
pub fn region_text(
    seen: Seen,
    plan: &Rc<Plan>,
    open: &OpenSet,
    detailed: bool,
) -> impl Fn(usize, i32, &mut String) + 'static {
    let (plan, open) = (plan.clone(), open.clone());
    move |i, width, out| {
        let width = if width > 0 {
            width
        } else {
            seen.modes.width.value()
        };
        let Some(row) = plan.rows.get(i) else { return };
        let with = Reading {
            cells: seen.cells,
            chat: seen.chat,
            fold: seen.fold,
            detailed,
            clock: seen.clock,
            open: &open,
            modes: &seen.modes,
            width,
        };
        if let Some(text) = seen.thread.with(|thread| text_of(thread, row, &with)) {
            out.push_str(&text);
        }
    }
}

/// What `text_of` reads besides the thread: the tables, the clock, the view's open set.
pub struct Reading<'a> {
    pub cells: &'static Strings,
    pub chat: &'static Chat,
    pub fold: &'static super::strings::Strings,
    pub detailed: bool,
    pub clock: Viewer,
    pub open: &'a OpenSet,
    pub modes: &'a TranscriptModes,
    pub width: i32,
}

fn row_is_empty(t: &ThreadModel, row: &Row, show_raw_reasoning: bool) -> bool {
    let Row::Cell { at, .. } = row else {
        return false;
    };
    let Some(first) = at.first() else {
        return true;
    };
    let Some((_, item)) = t
        .transcript()
        .get(first.index)
        .filter(|(k, _)| **k == first.key)
    else {
        return true;
    };
    match item {
        Item::User(prompt) => cells::user::is_blank(prompt),
        Item::Reasoning { .. } => item.reasoning_text(show_raw_reasoning).trim().is_empty(),
        Item::VoiceTranscript {
            role: codex_tui_core::threads::voice_transcript::Role::User,
            text,
        } => text.trim().is_empty(),
        _ => false,
    }
}

fn is_first_visible(
    t: &ThreadModel,
    plan: &Plan,
    key: &ItemKey,
    show_raw_reasoning: bool,
) -> bool {
    let Some(pos) = plan.position(&rtwk::Key::value(key.clone())) else {
        return false;
    };
    plan.rows[..pos]
        .iter()
        .all(|row| row_is_empty(t, row, show_raw_reasoning))
}

fn cell_joins_computer(t: &ThreadModel, at: &[At], first: &Item) -> bool {
    let tr = t.transcript();
    first.group() == Some(ItemGroup::Computer)
        && (0..at[0].index)
            .rev()
            .map_while(|above| tr.get(above))
            .take_while(|(above, _)| above.turn == at[0].key.turn)
            .find(|(_, item)| !matches!(item, Item::Reasoning { .. }))
            .is_some_and(|(_, item)| item.group() == Some(ItemGroup::Computer))
}

fn row_has_separator_above(t: &ThreadModel, row: &Row) -> bool {
    match row {
        Row::Header | Row::Completion { .. } => false,
        Row::Cell { at, first, .. } => {
            if *first {
                return false;
            }
            let Some(a) = at.first() else {
                return false;
            };
            let Some((_, item)) = t.transcript().get(a.index).filter(|(k, _)| **k == a.key) else {
                return false;
            };
            !cell_joins_computer(t, at, item)
        }
        Row::Fold {
            kind: FoldKind::Details,
            ..
        } => true,
        Row::Fold {
            kind: FoldKind::Calls,
            ..
        } => false,
    }
}

fn fold_header_text(
    t: &ThreadModel,
    kind: FoldKind,
    head: &ItemKey,
    end: Option<usize>,
    hidden: &[Row],
    with: &Reading<'_>,
    open: bool,
) -> String {
    let glyphs = Glyphs::default();
    let mark = if open {
        glyphs.expanded.as_ref()
    } else if kind == FoldKind::Calls
        && calls::labels(t.transcript(), hidden, with.cells)
            .last()
            .is_some_and(|call| call.starts_with(with.fold.search_prefix))
    {
        with.fold.fold_search
    } else {
        glyphs.collapsed.as_ref()
    };
    let label = fold_tile::label_of(t, kind, head, end, hidden, with.cells, with.clock);
    format!("{mark} \n{label}")
}

/// The plain text of `row` as the SelectionArea and Find see it: what the cells' own `texts` say
/// (the mounted order, gutters left out); the source of an agent's markdown (rtwk gives no text
/// of a Markdown document that is not mounted); a fold says its header and, open, what is behind
/// it.
pub fn text_of(t: &ThreadModel, row: &Row, with: &Reading<'_>) -> String {
    match row {
        Row::Header | Row::Completion { .. } => String::new(),
        Row::Cell { at, .. } => cell_text(t, at, with, None),
        Row::Fold {
            kind,
            head,
            hidden,
            end,
        } => {
            let open = with
                .open
                .with(|set| set.contains(&Opened::Fold(head.clone())));
            let header = fold_header_text(t, *kind, head, *end, hidden, with, open);
            if !open {
                return header;
            }
            match kind {
                FoldKind::Calls => {
                    if let Some(member_key) =
                        with.modes.find.disclosed_member.with(|m| m.get(head).cloned())
                        && let Some(member_row) = hidden
                            .iter()
                            .find(|r| r.items().first().is_some_and(|a| a.key == member_key))
                    {
                        let body = text_of(t, member_row, with);
                        if body.is_empty() {
                            header
                        } else {
                            format!("{header}\n{body}")
                        }
                    } else {
                        let calls = calls::labels(t.transcript(), hidden, with.cells);
                        std::iter::once(header)
                            .chain(calls.into_iter().map(|c| c.replace(char::is_control, " ")))
                            .collect::<Vec<_>>()
                            .join("\n")
                    }
                }
                FoldKind::Details => {
                    let mut out = header;
                    for child in hidden {
                        let body = text_of(t, child, with);
                        if body.is_empty() {
                            continue;
                        }
                        out.push_str(if row_has_separator_above(t, child) {
                            "\n\n"
                        } else {
                            "\n"
                        });
                        out.push_str(&body);
                    }
                    out
                }
            }
        }
    }
}

/// Scans every row of `plan` for `query`, including hidden cell details and folded rows, returning
/// each match with its exact byte range in the revealed row text and the temporary disclosure
/// needed to show it.
pub fn scan_plan(
    t: &ThreadModel,
    plan: &Plan,
    with: &Reading<'_>,
    query: &str,
) -> Vec<find::Match> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    for (row_idx, row) in plan.rows.iter().enumerate() {
        match row {
            Row::Header | Row::Completion { .. } => {}
            Row::Cell { at, .. } => {
                let Some(key) = at.first().map(|a| a.key.clone()) else {
                    continue;
                };
                let (ranges, need_open) = scan_cell(t, at, &key, with, query);
                let disclosure = if need_open {
                    Disclosure {
                        open: vec![Opened::Cell(key)],
                        member: None,
                    }
                } else {
                    Disclosure::default()
                };
                for range in ranges {
                    out.push(find::Match {
                        row: row_idx,
                        range,
                        disclosure: disclosure.clone(),
                    });
                }
            }
            Row::Fold {
                kind: FoldKind::Details,
                head,
                hidden,
                end,
            } => {
                let fold_open = Opened::Fold(head.clone());
                let fold_manual = with.modes.is_manual(&fold_open);
                let header = fold_header_text(t, FoldKind::Details, head, *end, hidden, with, true);
                let mut child_matches = Vec::new();
                // Precompute compact texts of children so we know exact offsets of earlier siblings.
                let mut child_base: Vec<String> = hidden
                    .iter()
                    .map(|child| match child {
                        Row::Cell { at, .. } => {
                            let expanded = at
                                .first()
                                .is_some_and(|a| with.modes.is_manual(&Opened::Cell(a.key.clone())));
                            cell_text(t, at, with, Some(expanded))
                        }
                        _ => text_of(t, child, with),
                    })
                    .collect();
                for (child_idx, child) in hidden.iter().enumerate() {
                    let (ranges, need_cell) = match child {
                        Row::Cell { at, .. } => {
                            let Some(key) = at.first().map(|a| a.key.clone()) else {
                                continue;
                            };
                            let (ranges, need_open) = scan_cell(t, at, &key, with, query);
                            (ranges, need_open.then_some(key))
                        }
                        _ => (find::scan_ranges(&child_base[child_idx], query), None),
                    };
                    if ranges.is_empty() {
                        continue;
                    }
                    // Compute byte offset of `child_idx` inside the revealed FoldKind::Details text.
                    let mut prefix_len = header.len();
                    for (j, prev) in hidden.iter().enumerate().take(child_idx) {
                        if child_base[j].is_empty() {
                            continue;
                        }
                        prefix_len += if row_has_separator_above(t, prev) {
                            2
                        } else {
                            1
                        };
                        prefix_len += child_base[j].len();
                    }
                    prefix_len += if row_has_separator_above(t, child) {
                        2
                    } else {
                        1
                    };
                    let mut open = Vec::new();
                    if !fold_manual {
                        open.push(fold_open.clone());
                    }
                    if let Some(cell_key) = need_cell {
                        open.push(Opened::Cell(cell_key));
                        // Refresh base for completeness if needed (only affects later siblings
                        // when that same cell is closed again, so leave `child_base` compact).
                    }
                    let disclosure = Disclosure { open, member: None };
                    for range in ranges {
                        child_matches.push(find::Match {
                            row: row_idx,
                            range: (prefix_len + range.start)..(prefix_len + range.end),
                            disclosure: disclosure.clone(),
                        });
                    }
                }
                let _ = &mut child_base;
                if child_matches.is_empty() {
                    let collapsed = fold_header_text(
                        t,
                        FoldKind::Details,
                        head,
                        *end,
                        hidden,
                        with,
                        fold_manual,
                    );
                    for range in find::scan_ranges(&collapsed, query) {
                        out.push(find::Match {
                            row: row_idx,
                            range,
                            disclosure: Disclosure::default(),
                        });
                    }
                } else {
                    out.extend(child_matches);
                }
            }
            Row::Fold {
                kind: FoldKind::Calls,
                head,
                hidden,
                end,
            } => {
                let fold_open = Opened::Fold(head.clone());
                let fold_manual = with.modes.is_manual(&fold_open);
                let header = fold_header_text(t, FoldKind::Calls, head, *end, hidden, with, true);
                let prefix_len = header.len() + 1;
                let mut member_matches = Vec::new();
                for member in hidden {
                    let Row::Cell { at, .. } = member else {
                        continue;
                    };
                    let Some(member_key) = at.first().map(|a| a.key.clone()) else {
                        continue;
                    };
                    let (ranges, need_cell) = scan_cell(t, at, &member_key, with, query);
                    if ranges.is_empty() {
                        continue;
                    }
                    let mut open = Vec::new();
                    if !fold_manual {
                        open.push(fold_open.clone());
                    }
                    if need_cell {
                        open.push(Opened::Cell(member_key.clone()));
                    }
                    let disclosure = Disclosure {
                        open,
                        member: Some((head.clone(), member_key)),
                    };
                    for range in ranges {
                        member_matches.push(find::Match {
                            row: row_idx,
                            range: (prefix_len + range.start)..(prefix_len + range.end),
                            disclosure: disclosure.clone(),
                        });
                    }
                }
                if member_matches.is_empty() {
                    let collapsed =
                        fold_header_text(t, FoldKind::Calls, head, *end, hidden, with, fold_manual);
                    for range in find::scan_ranges(&collapsed, query) {
                        out.push(find::Match {
                            row: row_idx,
                            range,
                            disclosure: Disclosure::default(),
                        });
                    }
                } else {
                    out.extend(member_matches);
                }
            }
        }
    }
    out
}

fn scan_cell(
    t: &ThreadModel,
    at: &[At],
    key: &ItemKey,
    with: &Reading<'_>,
    query: &str,
) -> (Vec<std::ops::Range<usize>>, bool) {
    let already_expanded = with.detailed || with.modes.is_manual(&Opened::Cell(key.clone()));
    if already_expanded {
        let text = cell_text(t, at, with, Some(true));
        return (find::scan_ranges(&text, query), false);
    }
    let compact = cell_text(t, at, with, Some(false));
    let c_hits = find::scan_ranges(&compact, query);
    let expanded = cell_text(t, at, with, Some(true));
    let e_hits = find::scan_ranges(&expanded, query);
    if !c_hits.is_empty() && e_hits.len() <= c_hits.len() {
        (c_hits, false)
    } else if !e_hits.is_empty() {
        (e_hits, true)
    } else {
        (Vec::new(), false)
    }
}

/// Snapshots any live/in-progress items in `row` (streaming agent/plan or running tool call) so
/// Find or Select can retain the revision that was matched/selected while the thread updates.
pub fn row_mutable_items(
    t: &ThreadModel,
    row: &Row,
    disclosure: &Disclosure,
) -> HashMap<ItemKey, Item> {
    let mut retained = HashMap::new();
    let tr = t.transcript();
    let mut collect_at = |at: &[At]| {
        let mut any_live = false;
        let items: Vec<(ItemKey, Item)> = at
            .iter()
            .filter_map(|a| {
                let (k, item) = tr.get(a.index).filter(|(k, _)| **k == a.key)?;
                if is_mutable_item(t, tr, k, item) {
                    any_live = true;
                }
                Some((k.clone(), item.clone()))
            })
            .collect();
        if any_live {
            for (k, item) in items {
                retained.insert(k, item);
            }
        }
    };
    match row {
        Row::Header | Row::Completion { .. } => {}
        Row::Cell { at, .. } => collect_at(at),
        Row::Fold {
            kind: FoldKind::Calls,
            head,
            hidden,
            ..
        } => {
            if let Some((h, member_key)) = &disclosure.member
                && h == head
                && let Some(Row::Cell { at, .. }) = hidden
                    .iter()
                    .find(|r| r.items().first().is_some_and(|a| a.key == *member_key))
            {
                collect_at(at);
            }
        }
        Row::Fold {
            kind: FoldKind::Details,
            hidden,
            ..
        } => {
            for child in hidden {
                if let Row::Cell { at, .. } = child {
                    collect_at(at);
                }
            }
        }
    }
    retained
}

fn is_mutable_item(
    t: &ThreadModel,
    tr: &codex_tui_core::threads::Transcript,
    key: &ItemKey,
    item: &Item,
) -> bool {
    if tr.is_agent_streaming(key)
        || (!tr.is_completed(&key.turn)
            && matches!(t.turn(), TurnState::Running(active) if active.turn == key.turn))
    {
        return true;
    }
    match item {
        Item::Tool(tool) => tool.status == ToolStatus::Running,
        Item::Patch(patch) => patch.status == ToolStatus::Running,
        Item::Web(web) => !web.completed,
        _ => false,
    }
}

fn cell_text(
    t: &ThreadModel,
    at: &[At],
    with: &Reading<'_>,
    override_expanded: Option<bool>,
) -> String {
    let tr = t.transcript();
    let retained_map = with.modes.retained.value();
    let owned_items: Vec<(ItemKey, Item)> = at
        .iter()
        .filter_map(|a| {
            if let Some(item) = retained_map.get(&a.key) {
                Some((a.key.clone(), item.clone()))
            } else {
                tr.get(a.index)
                    .filter(|(k, _)| **k == a.key)
                    .map(|(k, item)| (k.clone(), item.clone()))
            }
        })
        .collect();
    let Some((key, first)) = owned_items.first() else {
        return String::new();
    };
    let expanded = override_expanded.unwrap_or_else(|| {
        with.open
            .with(|set| set.contains(&Opened::Cell(key.clone())))
    });
    let env = Env {
        cells: with.cells,
        chat: with.chat,
        detailed: with.detailed,
        expanded,
    };
    let refs: Vec<&Item> = owned_items.iter().map(|(_, item)| item).collect();
    let room = if with.width > 0 {
        with.width
    } else {
        Room::default().width
    };
    let texts = run_texts(&refs, &env, t.screen_slots().chat.cwd.as_deref(), room);
    texts.as_mounted().unwrap_or_else(|| {
        markdown_table_text(t, first, with.cells).unwrap_or_else(|| source(first))
    })
}

/// If `item` is an assistant/plan Markdown message containing a table, returns the mounted
/// `markdown_text` representation so byte offsets match `ListView`'s rendered cell paragraphs.
fn markdown_table_text(t: &ThreadModel, item: &Item, cells: &'static Strings) -> Option<String> {
    let text = match item {
        Item::Agent { text, .. } | Item::Plan { text } => text,
        _ => return None,
    };
    let cwd = t.screen_slots().chat.cwd.as_deref();
    let rendering = codex_tui_core::app::facts::Rendering::default();
    let blocks = cells::citation::blocks_of(text, false, cwd, cells, rendering);
    let has_table = blocks
        .iter()
        .any(|b| matches!(b.as_ref(), rtwk_rich::markdown::MdBlock::Table(_)));
    if !has_table {
        return None;
    }
    let nodes = super::markdown_text::nodes(&blocks)?;
    Some(super::markdown_text::copied(&nodes))
}

/// Extracts the Markdown table grid (if any) of `row`, mapping each `(table_row, table_col)` cell
/// to its byte range in `text_of(row)` and its `markdown_text::Node` for rich copy serialization.
pub fn row_table(
    t: &ThreadModel,
    row_idx: usize,
    row: &Row,
    cells: &'static Strings,
    rendering: codex_tui_core::app::facts::Rendering,
    viewport_width: usize,
    seg: crate::widgets::measure::Measure,
) -> Option<super::select::TableGrid> {
    let Row::Cell { at, .. } = row else {
        return None;
    };
    let first = at.first()?;
    let (_, item) = t.transcript().get(first.index).filter(|(k, _)| **k == first.key)?;
    let text = match item {
        Item::Agent { text, .. } | Item::Plan { text } => text,
        _ => return None,
    };
    let cwd = t.screen_slots().chat.cwd.as_deref();
    let blocks = cells::citation::blocks_of(text, false, cwd, cells, rendering);
    let table = blocks.iter().find_map(|b| match b.as_ref() {
        rtwk_rich::markdown::MdBlock::Table(table) => Some(table),
        _ => None,
    })?;
    let nodes = super::markdown_text::nodes(&blocks)?;
    let mut offset = 0usize;
    let mut node_ranges = Vec::with_capacity(nodes.len());
    for (idx, node) in nodes.iter().enumerate() {
        if idx > 0 {
            offset += node.before.len();
        }
        let start = offset;
        offset += node.text.len();
        node_ranges.push(start..offset);
    }
    let first_cell = nodes.iter().position(|n| n.copy.table)?;
    let cols = table.header.len();
    if cols == 0 {
        return None;
    }
    let mut cursor = first_cell;
    let mut grid_rows = Vec::with_capacity(1 + table.rows.len());
    let mut header = Vec::with_capacity(cols);
    for _ in 0..cols {
        let node = nodes.get(cursor)?.clone();
        let range = node_ranges.get(cursor)?.clone();
        header.push(super::select::TableCellInfo {
            range,
            text: node.text.clone(),
            node,
        });
        cursor += 1;
    }
    grid_rows.push(header);
    for body_row in &table.rows {
        let mut row_cells = Vec::with_capacity(cols);
        for c in 0..cols {
            if c < body_row.len() {
                let node = nodes.get(cursor)?.clone();
                let range = node_ranges.get(cursor)?.clone();
                row_cells.push(super::select::TableCellInfo {
                    range,
                    text: node.text.clone(),
                    node,
                });
                cursor += 1;
            } else {
                let pos = node_ranges
                    .get(cursor.saturating_sub(1))
                    .map_or(0, |r| r.end);
                row_cells.push(super::select::TableCellInfo {
                    range: pos..pos,
                    text: String::new(),
                    node: super::markdown_text::Node {
                        text: String::new(),
                        before: "",
                        copy: super::markdown_copy::Line::cell(),
                    },
                });
            }
        }
        grid_rows.push(row_cells);
    }
    let col_widths = table_col_widths(&grid_rows, cols, viewport_width, seg);
    Some(super::select::TableGrid {
        row: row_idx,
        cols,
        cells: grid_rows,
        col_widths,
        seg,
    })
}

/// Computes visual column widths for a Markdown table matching `TableOverflow::Records`/`Wrap`.
fn table_col_widths(
    rows: &[Vec<super::select::TableCellInfo>],
    cols: usize,
    viewport_width: usize,
    seg: crate::widgets::measure::Measure,
) -> Vec<usize> {
    let avail = viewport_width.saturating_sub(2).max(4);
    let mut wants = vec![0usize; cols];
    let mut floors = vec![0usize; cols];
    for row in rows {
        for (c, cell) in row.iter().enumerate().take(cols) {
            let w = seg.width(&cell.text);
            wants[c] = wants[c].max(w);
            let max_word = cell
                .text
                .split_whitespace()
                .map(|word| seg.width(word))
                .max()
                .unwrap_or(0);
            floors[c] = floors[c].max(w.min(max_word));
        }
    }
    let gap = 3usize;
    let room = avail.saturating_sub(gap * cols.saturating_sub(1));
    let floor_sum: usize = floors.iter().sum();
    if floor_sum > room {
        // Narrow viewport (records/stacked fallback): each value gets the available column width.
        return vec![avail; cols];
    }
    let mut widths = floors;
    let mut extra = room.saturating_sub(floor_sum);
    while extra > 0 {
        let mut grew = false;
        for c in 0..cols {
            if extra == 0 {
                break;
            }
            if widths[c] < wants[c] {
                widths[c] += 1;
                extra -= 1;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    widths
}

/// The text an item is written from, for the cells whose rows rtwk draws.
fn source(item: &Item) -> String {
    match item {
        Item::User(prompt) => prompt.text.clone(),
        Item::Agent { text, .. } | Item::Plan { text } | Item::VoiceTranscript { text, .. } => {
            text.clone()
        }
        Item::Error { message } | Item::Warning { message } => message.clone(),
        _ => String::new(),
    }
}

/// Renders owned-transcript agent-activity links (with full wrapped underline) and workspace /
/// non-workspace local Markdown file links before falling back to the generic `cells::cell`.
fn workspace_or_agent_cell(
    cx: &mut Cx<'_>,
    item: &Item,
    env: &CellEnv<'_>,
    place: &Place,
) -> Option<AnyWidget> {
    if env.raw {
        return None;
    }
    // Follow-up (out-of-area `cells/collab.rs`): move owned-transcript activity link underline
    // styling directly into `CollabCell` once `cells/collab.rs` is in scope.
    if let Item::Collab(event) = item
        && let CollabEvent::Activity { kind, path } = event.as_ref()
        && super::plan::owned(cx)
    {
        let prefix = match kind {
            SubAgentKind::Started => env.cells.collab_started,
            SubAgentKind::Interacted => env.cells.collab_interacted,
            SubAgentKind::Interrupted => env.cells.collab_interrupted,
            SubAgentKind::Completed => env.cells.collab_completed,
        };
        let label = format!(
            "{}{}{}",
            env.cells.collab_tick, path, env.cells.collab_tick
        );
        let row = Text::rich(vec![
            Span::styled(env.cells.collab_bullet, env.tokens.dim().attrs(Attrs::DIM)),
            Span::styled(prefix, env.tokens.bold()),
            Span::styled(label, env.tokens.accent().attrs(Attrs::UNDERLINE)),
        ]);
        return Some(
            Padding::new(EdgeInsets::only(0, i32::from(place.separator), 0, 0), row).into(),
        );
    }
    if place.fill.is_some() {
        return None;
    }
    let (is_plan, text) = match item {
        Item::Agent {
            text, questions, ..
        } => {
            if !cells::agent::question_sections(text, questions.as_deref().unwrap_or_default())
                .is_empty()
            {
                return None;
            }
            (false, text)
        }
        Item::Plan { text } => (true, text),
        _ => return None,
    };
    if !text.contains("](") && !text.contains("]:") && !text.contains("file://") {
        return None;
    }
    let live = !is_plan && place.streaming;
    let (workspace_enabled, rendering) =
        select::<TuiSettings, (bool, Rendering), _>(cx, |s| (s.workspace_enabled, s.rendering));
    if !workspace_enabled {
        let view = cells::citation::view_with(text, live, env.cwd, env.cells, rendering);
        let blocks = view.blocks.as_deref()?;
        if !blocks_have_local_link(blocks, false) {
            return None;
        }
        let stripped = strip_local_links(blocks);
        let body = crate::widgets::markdown::themed(
            MarkdownView::blocks(stripped, view.definitions),
            env.markdown.clone(),
        )
        .into();
        return Some(frame_body(is_plan, place.separator, env, body));
    }
    let view = workspace_reader_view(text, live, env.cwd, env.cells, rendering);
    let blocks = view.blocks.as_deref()?;
    if !blocks_have_local_link(blocks, true) {
        return None;
    }
    let seg = segmenter_of(cx);
    let body = render_workspace_blocks(blocks, &view.definitions, env.markdown, seg);
    Some(frame_body(is_plan, place.separator, env, body))
}

fn frame_body(is_plan: bool, separator: bool, env: &CellEnv<'_>, body: AnyWidget) -> AnyWidget {
    if is_plan {
        framed_plan(separator, env, body)
    } else {
        framed_agent(separator, env, body)
    }
}

fn framed_plan(separator: bool, env: &CellEnv<'_>, body: AnyWidget) -> AnyWidget {
    let plan = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .child(Text::rich(vec![
            Span::styled(env.cells.bullet, env.tokens.dim()),
            Span::styled(env.cells.proposed_plan, env.tokens.bold()),
        ]))
        .child(Text::new(env.cells.gap))
        .child(
            BoxWidget::new()
                .style(env.prompt_surface.clone())
                .padding(EdgeInsets::only(2, 1, 2, 1))
                .child(body),
        );
    Padding::new(EdgeInsets::only(0, i32::from(separator), 0, 0), plan).into()
}

fn framed_agent(separator: bool, env: &CellEnv<'_>, body: AnyWidget) -> AnyWidget {
    let row = FlexRow::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(ExcludeSelection::new(
            Text::line(env.bullet.to_owned()).style(env.bullet_style.clone()),
        ))
        .child(Expanded::new(
            1,
            Padding::new(EdgeInsets::only(0, 0, 1, 0), body),
        ));
    Padding::new(EdgeInsets::only(0, i32::from(separator), 0, 0), row).into()
}

const DIRECTIVE_OPEN: char = '\u{E000}';
const DIRECTIVE_CLOSE: char = '\u{E001}';

fn workspace_reader_view(
    text: &str,
    live: bool,
    cwd: Option<&str>,
    strings: &Strings,
    rendering: Rendering,
) -> MarkdownView {
    let visible = if live {
        stream_preview::visible(text)
    } else {
        text
    };
    let rewritten = inline_vis::rewrite(visible, strings.visualization_unavailable);
    let source = if rendering.tables {
        cells::markdown::lift_markdown_fences(&rewritten)
    } else {
        rewritten
    };
    let found = citations::directives(&source);
    if found.is_empty() || source.contains([DIRECTIVE_OPEN, DIRECTIVE_CLOSE]) {
        return crate::widgets::markdown::reader_view(&source, cwd, rendering.math);
    }
    let found: Vec<Directive> = found
        .into_iter()
        .filter(|d| !directive_in_html(&source[..d.range().start]))
        .collect();
    if found.is_empty() {
        return crate::widgets::markdown::reader_view(&source, cwd, rendering.math);
    }
    let mut masked = String::with_capacity(source.len());
    let mut end = 0;
    for (index, directive) in found.iter().enumerate() {
        masked.push_str(&source[end..directive.range().start]);
        masked.push_str(&format!("{DIRECTIVE_OPEN}{index}{DIRECTIVE_CLOSE}"));
        end = directive.range().end;
    }
    masked.push_str(&source[end..]);
    let view = crate::widgets::markdown::reader_view(&masked, cwd, rendering.math);
    let directives = ReaderDirectives {
        source: &source,
        found: &found,
        cwd,
        math: rendering.math,
    };
    let blocks = view
        .blocks
        .as_deref()
        .map(|blocks| directives.blocks(blocks))
        .unwrap_or_default();
    let definitions: Definitions = view
        .definitions
        .iter()
        .map(|(key, definition)| {
            let mut definition = definition.clone();
            definition.destination = directives.restore(&definition.destination).into_owned();
            definition.title = definition
                .title
                .map(|title| directives.restore(&title).into_owned());
            (key.clone(), definition)
        })
        .collect();
    MarkdownView::blocks(blocks, definitions)
}

fn directive_in_html(before: &str) -> bool {
    let Some(open) = before.rfind('<') else {
        return false;
    };
    if before[..open]
        .bytes()
        .rev()
        .take_while(|b| *b == b'\\')
        .count()
        % 2
        == 1
    {
        return false;
    }
    let tail = &before[open..];
    if tail.contains("\n\n") || tail.contains('`') {
        return false;
    }
    if let Some(comment) = tail.strip_prefix("<!--") {
        return !comment.contains("-->");
    }
    tail[1..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        && !tail.contains('>')
}

struct ReaderDirectives<'a> {
    source: &'a str,
    found: &'a [Directive],
    cwd: Option<&'a str>,
    math: bool,
}

impl ReaderDirectives<'_> {
    fn restore<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if !text.contains(DIRECTIVE_OPEN) {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find(DIRECTIVE_OPEN) {
            out.push_str(&rest[..start]);
            let after = &rest[start + DIRECTIVE_OPEN.len_utf8()..];
            match self.marker(after) {
                Some((directive, length)) => {
                    out.push_str(&self.source[directive.range().clone()]);
                    rest = &after[length..];
                }
                None => {
                    out.push(DIRECTIVE_OPEN);
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        Cow::Owned(out)
    }

    fn marker(&self, text: &str) -> Option<(&Directive, usize)> {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        let index: usize = text[..digits].parse().ok()?;
        text[digits..].starts_with(DIRECTIVE_CLOSE).then_some(())?;
        Some((self.found.get(index)?, digits + DIRECTIVE_CLOSE.len_utf8()))
    }

    fn blocks(&self, blocks: &[Block]) -> Vec<Block> {
        blocks.iter().map(|b| Arc::new(self.block(b))).collect()
    }

    fn block(&self, block: &MdBlock) -> MdBlock {
        match block {
            MdBlock::Paragraph(inlines) => MdBlock::Paragraph(self.inlines(inlines, true)),
            MdBlock::Heading { level, children } => MdBlock::Heading {
                level: *level,
                children: self.inlines(children, true),
            },
            MdBlock::CodeBlock(code) => MdBlock::CodeBlock(MdCodeBlock {
                code: self.restore(&code.code).into_owned(),
                info: self.restore(&code.info).into_owned(),
                fenced: code.fenced,
            }),
            MdBlock::BlockQuote(children) => MdBlock::BlockQuote(self.blocks(children)),
            MdBlock::Alert { kind, children } => MdBlock::Alert {
                kind: *kind,
                children: self.blocks(children),
            },
            MdBlock::List(list) => MdBlock::List(MdList {
                items: list
                    .items
                    .iter()
                    .map(|item| {
                        Arc::new(MdListItem {
                            children: self.blocks(&item.children),
                            checked: item.checked,
                        })
                    })
                    .collect(),
                ..list.clone()
            }),
            MdBlock::Table(table) => {
                let cells = |cells: &[Vec<MdInline>]| -> Vec<Vec<MdInline>> {
                    cells.iter().map(|cell| self.inlines(cell, true)).collect()
                };
                MdBlock::Table(MdTable {
                    align: table.align.clone(),
                    header: cells(&table.header),
                    rows: table.rows.iter().map(|row| cells(row)).collect(),
                })
            }
            other => other.clone(),
        }
    }

    fn inlines(&self, inlines: &[MdInline], read: bool) -> Vec<MdInline> {
        let mut out = Vec::with_capacity(inlines.len());
        let mut text = String::new();
        for inline in inlines {
            match inline {
                MdInline::Text(piece) => {
                    text.push_str(piece);
                    continue;
                }
                MdInline::Math { source, delimiters } if source.contains(DIRECTIVE_OPEN) => {
                    let (open, close) = match delimiters {
                        MathDelimiters::Dollar => ("$", "$"),
                        MathDelimiters::DoubleDollar => ("$$", "$$"),
                        MathDelimiters::Paren => ("(", ")"),
                        MathDelimiters::Bracket => ("[", "]"),
                        _ if delimiters.is_display() => ("$$", "$$"),
                        _ => ("$", "$"),
                    };
                    text.push_str(open);
                    text.push_str(source);
                    text.push_str(close);
                    continue;
                }
                _ => {}
            }
            self.flush(&mut text, &mut out, read);
            out.push(self.inline(inline, read));
        }
        self.flush(&mut text, &mut out, read);
        out
    }

    fn flush(&self, text: &mut String, out: &mut Vec<MdInline>, read: bool) {
        if text.is_empty() {
            return;
        }
        let mut rest = text.as_str();
        while read && let Some(start) = rest.find(DIRECTIVE_OPEN) {
            let after = &rest[start + DIRECTIVE_OPEN.len_utf8()..];
            let Some((directive, length)) = self.marker(after) else {
                break;
            };
            if start > 0 {
                out.push(MdInline::text(&rest[..start]));
            }
            match directive {
                Directive::Citation(citation) => {
                    out.push(MdInline::code(&citations::label(&citation.path, self.cwd)));
                }
                Directive::Followup(followup) => {
                    let mut stream = crate::widgets::markdown::stream(&followup.label, self.math);
                    match stream.blocks() {
                        [block] => match block.as_ref() {
                            MdBlock::Paragraph(nodes) => out.extend(nodes.iter().cloned()),
                            _ => out.push(MdInline::text(&followup.label)),
                        },
                        _ => out.push(MdInline::text(&followup.label)),
                    }
                }
            }
            rest = &after[length..];
        }
        if !rest.is_empty() {
            out.push(MdInline::text(&self.restore(rest)));
        }
        text.clear();
    }

    fn inline(&self, inline: &MdInline, read: bool) -> MdInline {
        let nodes = |children: &[MdInline], read: bool| -> Arc<[MdInline]> {
            self.inlines(children, read).into()
        };
        match inline {
            MdInline::Text(text) => MdInline::text(&self.restore(text)),
            MdInline::Code(code) => MdInline::code(&self.restore(code)),
            MdInline::Emphasis(children) => MdInline::Emphasis(nodes(children, read)),
            MdInline::Strong(children) => MdInline::Strong(nodes(children, read)),
            MdInline::Strikethrough(children) => MdInline::Strikethrough(nodes(children, read)),
            MdInline::Link {
                destination,
                children,
                title,
            } => MdInline::Link {
                destination: self.restore(destination).as_ref().into(),
                children: nodes(children, false),
                title: title
                    .as_deref()
                    .map(|title| self.restore(title).as_ref().into()),
            },
            MdInline::Image {
                source,
                children,
                title,
            } => MdInline::Image {
                source: self.restore(source).as_ref().into(),
                children: nodes(children, false),
                title: title
                    .as_deref()
                    .map(|title| self.restore(title).as_ref().into()),
            },
            MdInline::Reference {
                label,
                children,
                kind,
                image,
            } => MdInline::Reference {
                label: self.restore(label).as_ref().into(),
                children: nodes(children, false),
                kind: *kind,
                image: *image,
            },
            other => other.clone(),
        }
    }
}

fn is_local_file_link(dest: &str, exclude_file_uri: bool) -> bool {
    web_destination(dest).is_none()
        && local_links::is_local_path_like(dest)
        && local_links::is_previewable_file(dest)
        && (!exclude_file_uri || !dest.starts_with("file://"))
}

fn inlines_have_local_link(inlines: &[MdInline], exclude_file_uri: bool) -> bool {
    inlines.iter().any(|inline| match inline {
        MdInline::Link {
            destination,
            children,
            ..
        } => {
            is_local_file_link(destination, exclude_file_uri)
                || inlines_have_local_link(children, exclude_file_uri)
        }
        MdInline::Emphasis(c)
        | MdInline::Strong(c)
        | MdInline::Strikethrough(c)
        | MdInline::Reference { children: c, .. } => inlines_have_local_link(c, exclude_file_uri),
        _ => false,
    })
}

fn blocks_have_local_link(blocks: &[Block], exclude_file_uri: bool) -> bool {
    blocks.iter().any(|block| match &**block {
        MdBlock::Paragraph(c) | MdBlock::Heading { children: c, .. } => {
            inlines_have_local_link(c, exclude_file_uri)
        }
        MdBlock::BlockQuote(c) | MdBlock::Alert { children: c, .. } => {
            blocks_have_local_link(c, exclude_file_uri)
        }
        MdBlock::List(list) => list
            .items
            .iter()
            .any(|item| blocks_have_local_link(&item.children, exclude_file_uri)),
        MdBlock::Table(table) => {
            table
                .header
                .iter()
                .any(|c| inlines_have_local_link(c, exclude_file_uri))
                || table.rows.iter().any(|r| {
                    r.iter()
                        .any(|c| inlines_have_local_link(c, exclude_file_uri))
                })
        }
        _ => false,
    })
}

fn strip_local_inlines(inlines: &[MdInline]) -> Vec<MdInline> {
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            MdInline::Link {
                destination,
                children,
                ..
            } if is_local_file_link(destination, false) => {
                out.extend(strip_local_inlines(children));
            }
            MdInline::Link {
                destination,
                children,
                title,
            } => out.push(MdInline::Link {
                destination: Arc::clone(destination),
                children: strip_local_inlines(children).into(),
                title: title.clone(),
            }),
            MdInline::Emphasis(c) => out.push(MdInline::Emphasis(strip_local_inlines(c).into())),
            MdInline::Strong(c) => out.push(MdInline::Strong(strip_local_inlines(c).into())),
            MdInline::Strikethrough(c) => {
                out.push(MdInline::Strikethrough(strip_local_inlines(c).into()));
            }
            MdInline::Reference {
                label,
                children,
                kind,
                image,
            } => out.push(MdInline::Reference {
                label: Arc::clone(label),
                children: strip_local_inlines(children).into(),
                kind: *kind,
                image: *image,
            }),
            other => out.push(other.clone()),
        }
    }
    out
}

fn strip_local_links(blocks: &[Block]) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match &**block {
            MdBlock::Paragraph(c) => Arc::new(MdBlock::Paragraph(strip_local_inlines(c))),
            MdBlock::Heading { level, children } => Arc::new(MdBlock::Heading {
                level: *level,
                children: strip_local_inlines(children),
            }),
            MdBlock::BlockQuote(c) => Arc::new(MdBlock::BlockQuote(strip_local_links(c))),
            MdBlock::Alert { kind, children } => Arc::new(MdBlock::Alert {
                kind: *kind,
                children: strip_local_links(children),
            }),
            MdBlock::List(list) => Arc::new(MdBlock::List(MdList {
                items: list
                    .items
                    .iter()
                    .map(|item| {
                        Arc::new(MdListItem {
                            children: strip_local_links(&item.children),
                            checked: item.checked,
                        })
                    })
                    .collect(),
                ..list.clone()
            })),
            MdBlock::Table(table) => Arc::new(MdBlock::Table(MdTable {
                align: table.align.clone(),
                header: table.header.iter().map(|c| strip_local_inlines(c)).collect(),
                rows: table
                    .rows
                    .iter()
                    .map(|r| r.iter().map(|c| strip_local_inlines(c)).collect())
                    .collect(),
            })),
            _ => Arc::clone(block),
        })
        .collect()
}

fn render_workspace_blocks(
    blocks: &[Block],
    definitions: &Definitions,
    theme: &MarkdownTheme,
    seg: Measure,
) -> AnyWidget {
    render_workspace_blocks_styled(blocks, definitions, theme, &Style::new(), 0, seg, false)
}

fn render_workspace_blocks_styled(
    blocks: &[Block],
    definitions: &Definitions,
    theme: &MarkdownTheme,
    base_style: &Style,
    depth: usize,
    seg: Measure,
    tight: bool,
) -> AnyWidget {
    let mut col = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Stretch);
    for (idx, block) in blocks.iter().enumerate() {
        if !tight && idx > 0 {
            col = col.child(SizedBox::new(None, Some(1), None));
        }
        col = col.child(render_workspace_block(
            block,
            definitions,
            theme,
            base_style,
            depth,
            seg,
        ));
    }
    col.into()
}

fn render_workspace_block(
    block: &Block,
    definitions: &Definitions,
    theme: &MarkdownTheme,
    base_style: &Style,
    depth: usize,
    seg: Measure,
) -> AnyWidget {
    let reader_fallback = || -> AnyWidget {
        crate::widgets::markdown::reader(
            MarkdownView::blocks(vec![Arc::clone(block)], definitions.clone()),
            theme.clone(),
        )
        .into()
    };
    if !blocks_have_local_link(std::slice::from_ref(block), true) {
        return reader_fallback();
    }
    match &**block {
        MdBlock::Paragraph(inlines) => {
            if let Some(pieces) = crate::widgets::markdown::math::pieces(inlines) {
                let mut col = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Stretch);
                for piece in pieces {
                    match piece {
                        crate::widgets::markdown::math::Piece::Text(part) => {
                            if inlines_have_local_link(&part, true) {
                                col = col.child(WorkspaceParagraph::with_style(
                                    &part,
                                    theme,
                                    base_style,
                                ));
                            } else {
                                col = col.child(crate::widgets::markdown::reader(
                                    MarkdownView::blocks(
                                        vec![Arc::new(MdBlock::Paragraph(part))],
                                        definitions.clone(),
                                    ),
                                    theme.clone(),
                                ));
                            }
                        }
                        crate::widgets::markdown::math::Piece::Display(source, delimiters) => {
                            let math_block = Arc::new(MdBlock::Paragraph(vec![
                                MdInline::math_with(source, delimiters),
                            ]));
                            col = col.child(crate::widgets::markdown::reader(
                                MarkdownView::blocks(vec![math_block], definitions.clone()),
                                theme.clone(),
                            ));
                        }
                    }
                }
                col.into()
            } else {
                WorkspaceParagraph::with_style(inlines, theme, base_style).into()
            }
        }
        MdBlock::Heading { level, children } => {
            let style = base_style.merge(theme.heading(*level));
            WorkspaceParagraph::with_style(children, theme, &style).into()
        }
        MdBlock::BlockQuote(children) => {
            let quote_style = base_style.merge(&theme.quote);
            BoxWidget::new()
                .border(Border::new().left(theme.quote_bar.clone()))
                .padding(EdgeInsets::only(1, 0, 0, 0))
                .child(render_workspace_blocks_styled(
                    children,
                    definitions,
                    theme,
                    &quote_style,
                    depth,
                    seg,
                    false,
                ))
                .into()
        }
        MdBlock::Alert { kind, children } => {
            let role = theme.alert(*kind).clone();
            let title = Text::new(kind.title()).style(role.merge(&Style::new().attrs(Attrs::BOLD)));
            let body = render_workspace_blocks_styled(
                children,
                definitions,
                theme,
                base_style,
                depth,
                seg,
                false,
            );
            BoxWidget::new()
                .border(Border::new().left(role))
                .padding(EdgeInsets::only(1, 0, 0, 0))
                .child(
                    Column::new()
                        .main_axis_size(MainAxisSize::Min)
                        .cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .child(title)
                        .child(body),
                )
                .into()
        }
        MdBlock::List(list) => {
            let (markers, _) = list_markers(list, depth, &MdGlyphs::UNICODE, &seg);
            let marker_style = if list.start.is_none() && theme.bullet != Style::new() {
                theme.bullet.clone()
            } else {
                theme.marker.clone()
            };
            let mut col = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            for (idx, (item, marker)) in list.items.iter().zip(markers).enumerate() {
                if !list.tight && idx > 0 {
                    col = col.child(SizedBox::new(None, Some(1), None));
                }
                let body = render_workspace_blocks_styled(
                    &item.children,
                    definitions,
                    theme,
                    base_style,
                    depth + 1,
                    seg,
                    list.tight,
                );
                col = col.child(
                    FlexRow::new()
                        .cross_axis_alignment(CrossAxisAlignment::Start)
                        .child(ExcludeSelection::new(
                            Text::line(format!("{marker} ")).style(marker_style.clone()),
                        ))
                        .child(Expanded::new(1, body)),
                );
            }
            col.into()
        }
        // Tables stay on native `MarkdownView` for `TableOverflow::Records` grid/record layout;
        // `reader_view` + `LinkTaps` already keeps table workspace links interactive.
        _ => reader_fallback(),
    }
}

/// One span piece of a workspace-link paragraph, optionally tied to a link occurrence index.
#[derive(Clone, PartialEq)]
struct LinkPiece {
    text: String,
    style: Style,
    occurrence: Option<usize>,
    tap: Option<MarkdownLinkTap>,
}

/// A paragraph containing workspace file links: titled links render underlined, bare filename
/// links render in code style without underline, and hovering any wrapped fragment applies a
/// subtle bold highlight to that link occurrence alone (keeping background and underline intact).
#[derive(Clone)]
struct WorkspaceParagraph {
    pieces: Rc<[LinkPiece]>,
    occurrences: Rc<[(usize, std::ops::Range<usize>)]>,
}

impl PartialEq for WorkspaceParagraph {
    fn eq(&self, other: &Self) -> bool {
        self.pieces == other.pieces && self.occurrences == other.occurrences
    }
}

impl WorkspaceParagraph {
    fn with_style(inlines: &[MdInline], theme: &MarkdownTheme, base_style: &Style) -> Self {
        let mut pieces = Vec::new();
        let mut occurrences = Vec::new();
        let mut next_occ = 0usize;
        let mut byte_offset = 0usize;
        collect_link_pieces(
            inlines,
            theme,
            base_style,
            None,
            None,
            &mut next_occ,
            &mut byte_offset,
            &mut pieces,
            &mut occurrences,
        );
        Self {
            pieces: pieces.into(),
            occurrences: occurrences.into(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_link_pieces(
    inlines: &[MdInline],
    theme: &MarkdownTheme,
    style: &Style,
    occ: Option<usize>,
    tap: Option<&MarkdownLinkTap>,
    next_occ: &mut usize,
    byte_offset: &mut usize,
    pieces: &mut Vec<LinkPiece>,
    occurrences: &mut Vec<(usize, std::ops::Range<usize>)>,
) {
    for inline in inlines {
        match inline {
            MdInline::Text(text) => {
                let s = text.as_str();
                *byte_offset += s.len();
                pieces.push(LinkPiece {
                    text: s.to_owned(),
                    style: style.clone(),
                    occurrence: occ,
                    tap: tap.cloned(),
                });
            }
            MdInline::Code(code) => {
                *byte_offset += code.len();
                pieces.push(LinkPiece {
                    text: code.to_string(),
                    style: style.merge(&theme.code),
                    occurrence: occ,
                    tap: tap.cloned(),
                });
            }
            MdInline::Emphasis(children) => collect_link_pieces(
                children,
                theme,
                &style.merge(&theme.emphasis),
                occ,
                tap,
                next_occ,
                byte_offset,
                pieces,
                occurrences,
            ),
            MdInline::Strong(children) => collect_link_pieces(
                children,
                theme,
                &style.merge(&theme.strong),
                occ,
                tap,
                next_occ,
                byte_offset,
                pieces,
                occurrences,
            ),
            MdInline::Strikethrough(children) => collect_link_pieces(
                children,
                theme,
                &style.merge(&theme.strikethrough),
                occ,
                tap,
                next_occ,
                byte_offset,
                pieces,
                occurrences,
            ),
            MdInline::SoftBreak | MdInline::HardBreak => {
                *byte_offset += 1;
                pieces.push(LinkPiece {
                    text: "\n".to_owned(),
                    style: style.clone(),
                    occurrence: occ,
                    tap: tap.cloned(),
                });
            }
            MdInline::Link {
                destination,
                children,
                title,
            } => {
                let id = *next_occ;
                *next_occ += 1;
                let start = *byte_offset;
                let is_bare_file = is_local_file_link(destination, false)
                    && matches!(children.as_ref(), [MdInline::Code(_)]);
                let mut link_style = if is_bare_file {
                    style.clone()
                } else {
                    style.merge(&theme.link)
                };
                if let Some(web) = web_destination(destination) {
                    link_style = link_style.link(web);
                }
                let link_tap = MarkdownLinkTap {
                    destination: destination.to_string(),
                    title: title.as_deref().map(str::to_owned),
                };
                collect_link_pieces(
                    children,
                    theme,
                    &link_style,
                    Some(id),
                    Some(&link_tap),
                    next_occ,
                    byte_offset,
                    pieces,
                    occurrences,
                );
                if *byte_offset > start {
                    occurrences.push((id, start..*byte_offset));
                }
            }
            MdInline::Image { children, .. } => {
                collect_link_pieces(
                    children,
                    theme,
                    &style.merge(&theme.image),
                    occ,
                    tap,
                    next_occ,
                    byte_offset,
                    pieces,
                    occurrences,
                );
            }
            MdInline::Reference { children, .. } => {
                collect_link_pieces(
                    children,
                    theme,
                    style,
                    occ,
                    tap,
                    next_occ,
                    byte_offset,
                    pieces,
                    occurrences,
                );
            }
            MdInline::Math { source, delimiters } => {
                let rendered = crate::widgets::markdown::math::inline(source, *delimiters);
                *byte_offset += rendered.len();
                pieces.push(LinkPiece {
                    text: rendered,
                    style: style.merge(&theme.math),
                    occurrence: occ,
                    tap: tap.cloned(),
                });
            }
            MdInline::FootnoteReference { label, number } => {
                let rendered = if *number > 0 {
                    format!("[{number}]")
                } else {
                    format!("[^{label}]")
                };
                *byte_offset += rendered.len();
                pieces.push(LinkPiece {
                    text: rendered,
                    style: style.merge(&theme.footnote_reference),
                    occurrence: occ,
                    tap: tap.cloned(),
                });
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
enum ParaMsg {
    Hover(PointerEvent),
    Exit,
    Tap(MarkdownLinkTap),
}

struct WorkspaceParagraphState {
    hovered: Option<usize>,
}

impl StatefulWidget for WorkspaceParagraph {
    type State = WorkspaceParagraphState;

    fn create_state(&self) -> Self::State {
        WorkspaceParagraphState { hovered: None }
    }
}

impl_widget!(stateful eq WorkspaceParagraph);

impl State for WorkspaceParagraphState {
    type Widget = WorkspaceParagraph;
    type Msg = ParaMsg;

    fn did_update_widget(
        &mut self,
        old: &WorkspaceParagraph,
        w: &WorkspaceParagraph,
        _cx: &mut Cx<'_, Self>,
    ) {
        if old.occurrences != w.occurrences {
            self.hovered = None;
        }
    }

    fn update(&mut self, msg: ParaMsg, w: &WorkspaceParagraph, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            ParaMsg::Exit => {
                if self.hovered.take().is_some() {
                    return Rebuild::Yes;
                }
            }
            ParaMsg::Tap(tap) => {
                if let Some(taps) =
                    Provider::<crate::widgets::markdown::LinkTaps>::maybe_of(cx, false)
                {
                    cx.emit(&taps.0, tap);
                }
            }
            ParaMsg::Hover(event) => {
                let active_selection = Provider::<TranscriptModes>::maybe_of(cx, false)
                    .is_some_and(|modes| modes.area.has_selection());
                if active_selection {
                    return if self.hovered.take().is_some() {
                        Rebuild::Yes
                    } else {
                        Rebuild::No
                    };
                }
                let owner = cx.id();
                let occurrences = w.occurrences.clone();
                let (sx, sy) = (event.screen_x, event.screen_y);
                let tx = cx.channel_with(|this: &mut Self, _, found: Option<usize>, _| {
                    if this.hovered == found {
                        Rebuild::No
                    } else {
                        this.hovered = found;
                        Rebuild::Yes
                    }
                });
                let _ = cx.request_viewport(
                    move |viewport| {
                        let mut found = None;
                        if viewport.has_current_layout_size()
                            && let Some(surface) = viewport.render_object_of(owner)
                        {
                            let tree = viewport.render_tree();
                            let mut hits = HitTestResult::new();
                            tree.hit_test(&mut hits, sx, sy);
                            for (id, lx, ly) in hits.iter() {
                                if id == surface {
                                    break;
                                }
                                if let Some(para) = tree.get::<RenderStyledParagraph>(id) {
                                    let (start, end) = para.text_range_at(lx, ly);
                                    if start < end {
                                        found = occurrences
                                            .iter()
                                            .find(|(_, range)| range.contains(&start))
                                            .map(|(occ, _)| *occ);
                                    }
                                    break;
                                }
                            }
                        }
                        let _ = tx.send(found);
                        true
                    },
                    cx.callback_with(|_, _, _| Rebuild::No),
                );
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &WorkspaceParagraph, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let hover_bold = Style::new().attrs(Attrs::BOLD);
        let spans: Vec<Span> = w
            .pieces
            .iter()
            .map(|piece| {
                let mut style = piece.style.clone();
                if self.hovered.is_some() && piece.occurrence == self.hovered {
                    style = style.merge(&hover_bold);
                }
                let mut span = Span::styled(piece.text.clone(), style);
                if let Some(tap) = &piece.tap {
                    let event = tap.clone();
                    span = span.tap(cx.map(move |()| ParaMsg::Tap(event.clone())));
                }
                span
            })
            .collect();
        let text = Text::rich(spans).wrap(TextWrap::Word);
        MouseRegion::new()
            .on_hover(map_static!(cx, PointerEvent => ParaMsg, ParaMsg::Hover))
            .on_exit(map_static!(cx, PointerEvent => ParaMsg, |_| ParaMsg::Exit))
            .child(text)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use rtwk::input::{Mods, MouseKind};
    use rtwk::style::{Attrs, Style};
    use rtwk_rich::markdown::{MarkdownTheme, MdBlock, MdInline};
    use rtwk_test::{Options, Tester};

    use codex_tui_core::app::facts::Rendering;

    use super::{WorkspaceParagraph, workspace_reader_view};
    use crate::pages::session::cells::strings::EN;

    #[test]
    fn workspace_reader_view_applies_stream_preview_and_citations() {
        let live = workspace_reader_view(
            "See [Guide](./guide.md) and :codex-file-citation{path=\"/w/src/lib.rs\"} and [More](./pending",
            true,
            Some("/w"),
            &EN,
            Rendering::default(),
        );
        let blocks = live.blocks.expect("blocks");
        let [block] = blocks.as_ref() else {
            panic!("expected single paragraph, got {blocks:?}");
        };
        let MdBlock::Paragraph(inlines) = block.as_ref() else {
            panic!("expected paragraph");
        };
        assert!(
            inlines.iter().any(|i| matches!(i, MdInline::Link { destination, .. } if &**destination == "./guide.md")),
            "local file link should stay interactive: {inlines:?}"
        );
        assert!(
            inlines.iter().any(|i| matches!(i, MdInline::Code(code) if &**code == "src/lib.rs")),
            "citation directive should expand to relative code label: {inlines:?}"
        );
        assert!(
            !format!("{inlines:?}").contains("./pending"),
            "incomplete streaming link destination should be hidden by stream_preview: {inlines:?}"
        );
    }

    #[test]
    fn workspace_paragraph_clears_hover_when_occurrences_change() {
        let theme = MarkdownTheme::default();
        let make = |source: &str| {
            let view = crate::widgets::markdown::reader_view(source, None, true);
            let blocks = view.blocks.expect("blocks");
            let MdBlock::Paragraph(inlines) = blocks[0].as_ref() else {
                panic!("expected paragraph");
            };
            WorkspaceParagraph::with_style(inlines, &theme, &Style::new())
        };
        let mut t = Tester::with(Options::new().size(40, 4));
        t.pump_widget(make("[Guide](./guide.md) rest"));
        t.mouse(MouseKind::Move, 1, 0, 0, Mods::NONE);
        t.pump();
        assert!(
            t.cell(1, 0).attrs.intersects(Attrs::BOLD),
            "hovering link should apply bold"
        );
        // Updating the paragraph's link occurrences clears stale hover state.
        t.pump_widget(make("Prefix [Guide](./guide.md)"));
        assert!(
            !t.cell(8, 0).attrs.intersects(Attrs::BOLD),
            "hover should reset when occurrences change"
        );
    }
}
