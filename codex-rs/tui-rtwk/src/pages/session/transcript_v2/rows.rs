//! One row of the list as a widget (`RowView`) and as text (`text_of`, the list's `item_text`).
//! The plan of rows is `plan.rs`, the fold's tile `fold_tile.rs`, the words of a run of calls
//! `calls.rs`; the cell itself is `cells/`. A row selects its own items from the thread, so a
//! streamed delta rebuilds the row it changes and nothing else.

use std::rc::Rc;

use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize};
use rtwk::provider::{read, select, watch};
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::features::resumed_with_daybreak;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::cells::ViewerClock;
use codex_tui_core::screens::chat::SessionHeader;
use codex_tui_core::threads::{Item, ItemKey, ThreadModel, ToolActivity, TurnTiming};

use super::fold_tile::{self, DisclosureTile, FoldTile};
use super::modes::{OpenSet, Opened};
use super::plan::{At, Plan, Row};
use crate::app::theme::Tokens;
use crate::pages::session::cells::strings::Strings;
use crate::pages::session::cells::text::{Env, Gap, ReadContext, Texts, tool_texts};
use crate::pages::session::cells::{self, CellEnv, Place, separator};
use crate::pages::session::strings::Strings as Chat;
use crate::pages::session::{strings as chat_strings, transcript_header};

/// What a row shows besides its items' text: their revisions, whether the agent still writes,
/// the output lines of a running command, the closing timing.
type Stamp = (Vec<Option<u64>>, bool, Option<usize>, Option<TurnTiming>);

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
    )
}

/// A row as a widget.
#[derive(Clone)]
pub struct RowView {
    pub row: Row,
    pub open: OpenSet,
    /// The detailed transcript (Ctrl+T).
    pub detailed: bool,
}

impl PartialEq for RowView {
    fn eq(&self, other: &Self) -> bool {
        self.row == other.row
            && self.detailed == other.detailed
            && Rc::ptr_eq(&self.open, &other.open)
    }
}

impl_widget!(stateless eq RowView);

impl StatelessWidget for RowView {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        match &self.row {
            Row::Header => header(cx, self.detailed),
            Row::Cell { at, end, joins } => self.cell(cx, at, *end, *joins),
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
            }
            .into(),
        }
    }
}

/// The session heading: the raw one in the detailed transcript, the daybreak notice under it when
/// the session was resumed with Daybreak on.
fn header(cx: &mut Cx<'_>, detailed: bool) -> AnyWidget {
    let (session, daybreak) =
        select::<ThreadModel, (Option<Rc<SessionHeader>>, bool), _>(cx, |t| {
            (
                t.screen_slots().chat.session_header.clone(),
                resumed_with_daybreak(t.view()),
            )
        });
    let facts = select::<ScreenStates, _, _>(cx, |s| s.chat.status.clone());
    let tokens = Tokens::of(cx);
    let strings = chat_strings::of(cx);
    let heading = match (&session, detailed) {
        (Some(session), true) => transcript_header::raw_header(session, &facts, None, strings),
        _ => {
            let cwd = session.as_ref().map(|h| h.cwd.as_str());
            transcript_header::header(
                transcript_header::startup_dir(cwd, &facts),
                &facts,
                &tokens,
                strings,
                None,
            )
        }
    };
    if daybreak {
        return transcript_header::with_daybreak(heading, &tokens, cells::strings::of(cx).bullet);
    }
    heading
}

impl RowView {
    /// One cell of the transcript, a disclosure's control answering to the open set, and the
    /// turn's closing row under it.
    fn cell(&self, cx: &mut Cx<'_>, at: &[At], end: Option<usize>, joins: bool) -> AnyWidget {
        let ats = at.to_vec();
        let (_, streaming, lines, timing) =
            select::<ThreadModel, Stamp, _>(cx, move |t| stamp(t, &ats, end));
        let (raw, show_raw_reasoning, clock) =
            select::<ScreenStates, (bool, bool, ViewerClock), _>(cx, |s| {
                (s.chat.raw_output, s.cells.show_raw_reasoning, s.cells.clock)
            });
        let thread = read::<ThreadModel, _>(cx);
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
        let bullet_style = tokens.dim();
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
        let place = Place {
            separator: true,
            joins_prompt: joins,
            streaming,
            streamed_shell_output_lines: lines,
            rest: items
                .iter()
                .skip(1)
                .filter_map(|(_, item)| match item {
                    Item::Tool(tool) => Some(tool.clone()),
                    _ => None,
                })
                .collect(),
            ..Place::default()
        };
        // switch: copy's fill (the target's mark, `modes.copy`) is wired into `env`/`place` here
        // once the cells are no longer shared with the old module
        let cell = self.disclosing(cx, (*key).clone(), cells::cell(first, &env, &place));
        let facts = separator::Facts {
            today: None,
            clock,
            metrics: thread.screen_slots().cells.metrics(&at[0].key.turn),
        };
        match timing.and_then(|timing| separator::completion(timing, facts, cells, None)) {
            Some(done) => Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .child(cell)
                .child(done)
                .into(),
            None => cell,
        }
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
pub struct Seen {
    pub thread: Rc<ThreadModel>,
    pub cells: &'static Strings,
    pub chat: &'static Chat,
    pub clock: ViewerClock,
}

impl Seen {
    /// Depends on the thread (a delta tells the state) and the language, reads the clock.
    pub fn of<S>(cx: &mut Cx<'_, S>) -> Seen {
        Seen {
            thread: watch::<ThreadModel, _>(cx),
            cells: cells::strings::of(cx),
            chat: chat_strings::of(cx),
            clock: read::<ScreenStates, _>(cx).cells.clock,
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
    pub clock: ViewerClock,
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
    let cx = ReadContext {
        cwd: t.screen_slots().chat.cwd.as_deref(),
        ..ReadContext::default()
    };
    let calls: Vec<&ToolActivity> = items
        .iter()
        .filter_map(|(_, item)| match item {
            Item::Tool(tool) => Some(tool.as_ref()),
            _ => None,
        })
        .collect();
    let texts = match first {
        Item::Tool(_) => {
            tool_texts(&calls, &env, cx.room, cx.inline).map_or(Texts::Gap(Gap::Rows), Texts::Exact)
        }
        _ => cells::text::texts_at(first, &env, &cx),
    };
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
