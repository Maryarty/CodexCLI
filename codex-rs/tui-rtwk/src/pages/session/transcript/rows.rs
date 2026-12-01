//! One row of the list as a widget (`RowView`) and as text (`text_of`, the list's `item_text`).
//! The plan of rows is `plan.rs`, the fold's tile `fold_tile.rs`, the words of a run of calls
//! `calls.rs`; the cell itself is `cells/`. A row selects its own items from the thread, so a
//! streamed delta rebuilds the row it changes and nothing else.

use std::rc::Rc;

use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::ExcludeSelection;
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize};
use rtwk::provider::{Provider, read, select, watch};
use rtwk::style::{Attrs, Style};
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::features::resumed_with_daybreak;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::backtrack::nth_user;
use codex_tui_core::screens::cells::RuntimeMetrics;
use codex_tui_core::screens::chat::SessionHeader;
use codex_tui_core::threads::{Item, ItemGroup, ItemKey, ThreadModel, TurnTiming};

use super::fold_tile::{self, DisclosureTile, FoldTile};
use super::modes::{OpenSet, Opened, TranscriptModes};
use super::plan::{At, Plan, Row};
use crate::app::theme::Tokens;
use crate::pages::session::cells::separator::Viewer;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::text::{Env, Room, run_texts};
use crate::pages::session::cells::{self, CellEnv, Place, separator};
use crate::pages::session::strings::Strings as Chat;
use crate::pages::session::thread_ui::Modes;
use crate::pages::session::{strings as chat_strings, transcript_header};

/// What a row shows besides its items' text: their revisions, whether the agent still writes,
/// the output lines of a running command, the closing timing.
type Stamp = (
    Vec<Option<u64>>,
    bool,
    Option<usize>,
    Option<TurnTiming>,
    Option<RuntimeMetrics>,
);

fn stamp(t: &ThreadModel, at: &[At], end: Option<usize>) -> Stamp {
    let tr = t.transcript();
    let same = |a: &At| tr.get(a.index).filter(|(k, _)| **k == a.key);
    (
        at.iter()
            .map(|a| same(a).and_then(|(k, _)| tr.item_revision(k)))
            .collect(),
        tr.is_agent_streaming(&at[0].key),
        tr.streamed_shell_output_line_count(&at[0].key),
        end.and_then(|end| tr.timing_after(end)),
        // the closing row reads the turn's metrics, which come after it
        end.and_then(|_| t.screen_slots().cells.metrics(&at[0].key.turn).copied()),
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
                let target: Rc<dyn Listenable> = read::<TranscriptModes, _>(cx).copy.target.clone();
                let browsing = Provider::<Modes>::maybe_of(cx, false)
                    .filter(|_| prompt)
                    .map(|modes| modes.listenable() as Rc<dyn Listenable>);
                let hear = Rc::new(<dyn Listenable>::merge([Some(target), browsing]));
                ListenableBuilder::new(hear, move |cx, _| row.cell(cx, &at, end, joins, first))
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

impl RowView {
    /// One cell of the transcript, a disclosure's control answering to the open set, and the
    /// turn's closing row under it.
    fn cell(
        &self,
        cx: &mut Cx<'_>,
        at: &[At],
        end: Option<usize>,
        joins: bool,
        top: bool,
    ) -> AnyWidget {
        let ats = at.to_vec();
        let (_, streaming, lines, timing, metrics) =
            select::<ThreadModel, Stamp, _>(cx, move |t| stamp(t, &ats, end));
        let (raw, show_raw_reasoning, viewer) =
            select::<ScreenStates, (bool, bool, Viewer), _>(cx, |s| {
                (s.chat.raw_output, s.cells.show_raw_reasoning, Viewer::of(s))
            });
        let thread = read::<ThreadModel, _>(cx);
        let copy = read::<TranscriptModes, _>(cx).copy.clone();
        let marked = Provider::<Modes>::maybe_of(cx, false).and_then(|modes| modes.selected());
        let tr = thread.transcript();
        let items: Vec<(&ItemKey, &Item)> = at
            .iter()
            .filter_map(|a| tr.get(a.index).filter(|(k, _)| **k == a.key))
            .collect();
        let Some((key, first)) = items.first() else {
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
        let joins_computer = first.group() == Some(ItemGroup::Computer)
            && (0..at[0].index)
                .rev()
                .map_while(|above| tr.get(above))
                .take_while(|(above, _)| above.turn == key.turn)
                .find(|(_, item)| !matches!(item, Item::Reasoning { .. }))
                .is_some_and(|(_, item)| item.group() == Some(ItemGroup::Computer));
        let place = Place {
            inline_room: self.room,
            separator: !top && !joins_computer,
            joins_prompt: joins,
            // the prompt a browsing sheet marks: the nth the reader chose
            highlighted: marked
                .and_then(|nth| nth_user(tr, nth))
                .is_some_and(|(marked, _)| marked == *key),
            streaming,
            streamed_shell_output_lines: lines,
            fill: copy.fill_of(key, tr.item_revision(key)),
            rest: items
                .iter()
                .skip(1)
                .filter_map(|(_, item)| match item {
                    Item::Tool(tool) => Some(tool.clone()),
                    _ => None,
                })
                .collect(),
        };
        let drawn = cells::cell(first, &env, &place);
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
        let cell = self.disclosing(cx, (*key).clone(), drawn);
        let facts = viewer.facts(metrics.as_ref());
        // Keep `cell` as child 0 of the same Column whether or not the turn's completion separator
        // has arrived yet, so `DisclosureTile` stays mounted and retains F4 focus across turn end.
        let mut col = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(cell);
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

/// What the list's text reads, as it is now: the thread and the tables and clock that go with it.
/// Read in the list's build ([`Seen::of`] depends on the thread).
#[derive(Clone)]
pub struct Seen {
    pub thread: Rc<ThreadModel>,
    pub cells: &'static Strings,
    pub chat: &'static Chat,
    pub clock: Viewer,
}

impl Seen {
    /// Depends on the thread (a delta tells the state) and the language, reads the clock.
    pub fn of<S>(cx: &mut Cx<'_, S>) -> Seen {
        Seen {
            thread: watch::<ThreadModel, _>(cx),
            cells: cells::strings::of(cx),
            chat: chat_strings::of(cx),
            clock: Viewer::of(&read::<ScreenStates, _>(cx)),
        }
    }
}

/// `ListView::region_text` over the plan: the text of row `i` (oldest first) as `seen` has the
/// thread, several lines for a cell of several rows. A selection, Find and copy read the rows the
/// list has not built through it. The list is given a new one when the thread changes; rtwk makes
/// its text index again only as far as a selection asks.
pub fn region_text(
    seen: Seen,
    plan: &Rc<Plan>,
    open: &OpenSet,
    detailed: bool,
) -> impl Fn(usize, i32, &mut String) + 'static {
    let (plan, open) = (plan.clone(), open.clone());
    move |i, _, out| {
        let Some(row) = plan.rows.get(i) else { return };
        let with = Reading {
            cells: seen.cells,
            chat: seen.chat,
            detailed,
            clock: seen.clock,
            open: &open,
        };
        out.push_str(&text_of(&seen.thread, row, &with));
    }
}

/// What `text_of` reads besides the thread: the tables, the clock, the view's open set.
pub struct Reading<'a> {
    pub cells: &'static Strings,
    pub chat: &'static Chat,
    pub detailed: bool,
    pub clock: Viewer,
    pub open: &'a OpenSet,
}

/// The plain text of `row` as the SelectionArea and Find see it: what the cells' own `texts` say
/// (the mounted order, gutters left out); the source of an agent's markdown (rtwk gives no text
/// of a Markdown document that is not mounted); a fold says its header and, open, what is behind
/// it.
pub fn text_of(t: &ThreadModel, row: &Row, with: &Reading<'_>) -> String {
    match row {
        Row::Header => String::new(),
        Row::Cell { at, .. } => cell_text(t, at, with),
        Row::Fold {
            kind,
            head,
            hidden,
            end,
        } => {
            let label = fold_tile::label_of(t, *kind, head, *end, hidden, with.cells, with.clock);
            let open = with
                .open
                .with(|set| set.contains(&Opened::Fold(head.clone())));
            let inside = hidden.iter().map(|row| text_of(t, row, with));
            std::iter::once(label)
                .chain(inside.filter(|_| open))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}

fn cell_text(t: &ThreadModel, at: &[At], with: &Reading<'_>) -> String {
    let tr = t.transcript();
    let items: Vec<(&ItemKey, &Item)> = at
        .iter()
        .filter_map(|a| tr.get(a.index).filter(|(k, _)| **k == a.key))
        .collect();
    let Some((key, first)) = items.first() else {
        return String::new();
    };
    let env = Env {
        cells: with.cells,
        chat: with.chat,
        detailed: with.detailed,
        expanded: with
            .open
            .with(|set| set.contains(&Opened::Cell((*key).clone()))),
    };
    let refs: Vec<&Item> = items.iter().map(|(_, item)| *item).collect();
    // rtwk hands the list's text no width that the Reader (Find, select, copy) shares, so a
    // cell is read in the default room: what a narrow window cuts is not cut in the text.
    let room = Room::default().width;
    let texts = run_texts(&refs, &env, t.screen_slots().chat.cwd.as_deref(), room);
    texts.as_mounted().unwrap_or_else(|| source(first))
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
