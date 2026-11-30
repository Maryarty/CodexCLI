//! The rows of the list: what the thread's transcript shows, one widget per row from cells/.
//! [`plan`] groups the thread's items into rows (a pure function of `Transcript`, rerun when its
//! layout changes); a [`RowView`] reads its own items with `select`, so a streamed delta rebuilds
//! its row and nothing else. A completed turn's work folds behind its prompt (setting
//! `collapse_turn_details`) as an `ExpansionTile` ([`FoldTile`]) open by the `open` set.

use std::collections::HashSet;
use std::rc::Rc;

use rtwk::foundation::{Listening, ValueNotifier};
use rtwk::layout::{Column, CrossAxisAlignment, ExpansionController, ExpansionTile, MainAxisSize};
use rtwk::provider::{read, select};
use rtwk::text::Text;
use rtwk::{
    AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget,
};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::cells::ViewerClock;
use codex_tui_core::threads::{Item, ItemKey, MessagePhase, ThreadModel, Transcript, TurnTiming};

use crate::app::theme::Tokens;
use crate::pages::session::cells::{self, CellEnv, Place, separator};
use crate::pages::session::{strings as chat_strings, transcript_header};

/// An item of the transcript: its index now and its key (the index alone moves when an older
/// page arrives).
#[derive(Clone, Debug, PartialEq)]
pub struct At {
    pub index: usize,
    pub key: ItemKey,
}

/// One row of the list, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// The session heading above the first turn.
    Header,
    /// One cell: its item first, then the calls that share it (a run of explorations or computer
    /// calls). `end`: the index whose turn timing closes the cell with its `Worked for` row.
    Cell { at: Vec<At>, end: Option<usize> },
    /// The work of a completed turn, behind its prompt (the open set holds `prompt`).
    Fold {
        prompt: ItemKey,
        hidden: Vec<Row>,
        end: usize,
    },
}

impl Row {
    /// What identifies the row across rebuilds: the list keeps the state of the rows it keeps
    /// (an open fold) when a row comes at the end or an older page before the first.
    pub fn key(&self) -> Key {
        match self {
            Row::Header => Key::value("session header"),
            Row::Cell { at, .. } => Key::value(at[0].key.clone()),
            Row::Fold { prompt, .. } => Key::value((prompt.clone(), "fold")),
        }
    }
}

/// Entries only the detailed transcript shows.
fn hidden(item: &Item) -> bool {
    item.is_detailed_only() || matches!(item, Item::Notice(n) if n.detailed_only())
}

/// The rows of `t`. `fold`: completed turns fold their work (`collapse_turn_details`).
pub fn plan(t: &Transcript, fold: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![Row::Header];
    let mut run = None;
    for (index, (key, item)) in t.iter().enumerate() {
        if hidden(item) {
            continue;
        }
        let at = At {
            index,
            key: key.clone(),
        };
        // consecutive calls of one kind and one turn are one cell
        let group = item.group().map(|g| (g, key.turn.clone()));
        if group.is_some()
            && run == group
            && let Some(Row::Cell { at: calls, .. }) = rows.last_mut()
        {
            calls.push(at);
            continue;
        }
        run = group;
        rows.push(Row::Cell {
            at: vec![at],
            end: None,
        });
    }
    // the turn's closing row goes under its last visible cell; hidden items may follow it
    for row in &mut rows {
        if let Row::Cell { at, end } = row {
            let last = at.last().map_or(0, |at| at.index);
            let hidden_of_turn = |j: &usize| {
                t.get(*j)
                    .is_some_and(|(k, i)| k.turn == at[0].key.turn && hidden(i))
            };
            *end = Some(
                (last + 1..t.len())
                    .take_while(hidden_of_turn)
                    .last()
                    .unwrap_or(last),
            );
        }
    }
    if fold {
        let turn = |row: &Row| match row {
            Row::Cell { at, .. } => Some(at[0].key.turn.clone()),
            _ => None,
        };
        let mut out = Vec::with_capacity(rows.len());
        let mut rest = rows.as_slice();
        while let Some(head) = rest.first() {
            let same = |row: &&Row| turn(row) == turn(head);
            let n = rest.iter().take_while(same).count().max(1);
            let (part, tail) = rest.split_at(n);
            out.extend(fold_turn(t, part));
            rest = tail;
        }
        rows = out;
    }
    rows
}

/// A completed turn that starts with a prompt: what it did before its last answer goes behind
/// the prompt (oracle `turn_details`: commentary and tool calls fold; a partial or final answer
/// stays). The turn's timing then names the fold, and its own closing row is not drawn.
fn fold_turn(t: &Transcript, part: &[Row]) -> Vec<Row> {
    let item = |row: &Row| match row {
        Row::Cell { at, .. } => t.get(at[0].index).map(|(_, item)| item),
        _ => None,
    };
    let kept = || part.to_vec();
    let Some(Row::Cell { at, .. }) = part.first() else {
        return kept();
    };
    let final_answer = |row: &Row| {
        matches!(
            item(row),
            Some(Item::Agent {
                phase: Some(MessagePhase::FinalAnswer),
                ..
            })
        )
    };
    let plain = |row: &Row| {
        matches!(
            item(row),
            Some(Item::Agent { phase: None, .. } | Item::Plan { .. })
        )
    };
    let foldable = |row: &Row| match item(row) {
        Some(Item::Agent { phase, .. }) => !matches!(
            phase,
            Some(MessagePhase::PartialAnswer | MessagePhase::FinalAnswer)
        ),
        Some(Item::Tool(_) | Item::Patch(_) | Item::Web(_) | Item::Collab(_)) => true,
        _ => false,
    };
    let answer = part
        .iter()
        .rposition(final_answer)
        .or_else(|| part.iter().rposition(plain));
    let Some(answer) = answer.filter(|_| {
        matches!(item(&part[0]), Some(Item::User(_))) && t.is_completed(&at[0].key.turn)
    }) else {
        return kept();
    };
    let folds = |i: usize, row: &Row| (1..answer).contains(&i) && foldable(row);
    let hidden: Vec<Row> = part
        .iter()
        .enumerate()
        .filter(|(i, row)| folds(*i, row))
        .map(|(_, row)| row.clone())
        .collect();
    let end = part.iter().rev().find_map(|row| match row {
        Row::Cell { end, .. } => *end,
        _ => None,
    });
    let (false, Some(end)) = (hidden.is_empty(), end) else {
        return kept();
    };
    let timed = t.timing_after(end).is_some();
    let mut out = vec![
        part[0].clone(),
        Row::Fold {
            prompt: at[0].key.clone(),
            hidden,
            end,
        },
    ];
    for (i, row) in part.iter().enumerate().skip(1) {
        match row.clone() {
            _ if folds(i, row) => {}
            Row::Cell { at, .. } if timed => out.push(Row::Cell { at, end: None }),
            row => out.push(row),
        }
    }
    out
}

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
    /// The turns whose fold is open.
    pub open: Rc<ValueNotifier<HashSet<ItemKey>>>,
}

impl PartialEq for RowView {
    fn eq(&self, other: &Self) -> bool {
        self.row == other.row && Rc::ptr_eq(&self.open, &other.open)
    }
}

impl_widget!(stateless eq RowView);

impl StatelessWidget for RowView {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        match &self.row {
            Row::Header => header(cx),
            Row::Cell { at, end } => cell(cx, at, *end),
            Row::Fold {
                prompt,
                hidden,
                end,
            } => FoldTile {
                prompt: prompt.clone(),
                end: *end,
                count: hidden
                    .iter()
                    .map(|row| match row {
                        Row::Cell { at, .. } => at.len(),
                        _ => 0,
                    })
                    .sum(),
                rows: Rc::new(hidden.clone()),
                open: self.open.clone(),
            }
            .into(),
        }
    }
}

fn header(cx: &mut Cx<'_>) -> AnyWidget {
    let cwd = select::<ThreadModel, Option<String>, _>(cx, |t| {
        t.screen_slots()
            .chat
            .session_header
            .as_ref()
            .map(|h| h.cwd.clone())
    });
    let facts = select::<ScreenStates, _, _>(cx, |s| s.chat.status.clone());
    let tokens = Tokens::of(cx);
    let strings = chat_strings::of(cx);
    transcript_header::header(
        transcript_header::startup_dir(cwd.as_deref(), &facts),
        &facts,
        &tokens,
        strings,
        None,
    )
}

fn cell(cx: &mut Cx<'_>, at: &[At], end: Option<usize>) -> AnyWidget {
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
    let Some((_, first)) = items.first() else {
        return AnyWidget::default();
    };
    let tokens = Tokens::of(cx);
    let markdown = tokens.transcript_markdown(cx);
    let surface = tokens.prompt_surface(cx, true);
    let cells = cells::strings::of(cx);
    let bullet_style = tokens.dim();
    let cwd = thread.screen_slots().chat.cwd.as_deref();
    let env = CellEnv {
        tokens: &tokens,
        markdown: &markdown,
        prompt_surface: &surface,
        chat: chat_strings::of(cx),
        cells,
        bullet: cells.bullet,
        bullet_style: &bullet_style,
        cwd,
        detailed: false,
        raw,
        show_raw_reasoning,
    };
    let place = Place {
        separator: true,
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
    let cell = cells::cell(first, &env, &place);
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

/// The plain text of `row` as the SelectionArea and Find see it (`ListView::item_text`).
pub fn text_of(t: &Transcript, row: &Row) -> String {
    let Row::Cell { at, .. } = row else {
        return String::new();
    };
    let text = |item: &Item| match item {
        Item::User(prompt) => prompt.text.clone(),
        Item::Agent { text, .. } | Item::Plan { text } | Item::VoiceTranscript { text, .. } => {
            text.clone()
        }
        Item::Error { message } | Item::Warning { message } => message.clone(),
        _ => String::new(),
    };
    let texts: Vec<String> = at
        .iter()
        .filter_map(|a| t.get(a.index))
        .map(|(_, i)| text(i))
        .collect();
    texts.join("\n")
}

/// A fold: `rows` behind a header that says how long the turn worked, or how many messages and
/// calls it holds. Its state is the `ExpansionController` of its `ExpansionTile`, kept in step
/// with the `open` set both ways.
#[derive(Clone)]
pub struct FoldTile {
    pub prompt: ItemKey,
    pub end: usize,
    pub count: usize,
    pub rows: Rc<Vec<Row>>,
    pub open: Rc<ValueNotifier<HashSet<ItemKey>>>,
}

impl PartialEq for FoldTile {
    fn eq(&self, other: &Self) -> bool {
        self.prompt == other.prompt
            && self.end == other.end
            && self.count == other.count
            && self.rows == other.rows
            && Rc::ptr_eq(&self.open, &other.open)
    }
}

pub struct FoldState {
    controller: ExpansionController,
    listening: Option<Listening>,
}

impl StatefulWidget for FoldTile {
    type State = FoldState;

    fn create_state(&self) -> FoldState {
        FoldState {
            controller: ExpansionController::new(self.open.value().contains(&self.prompt)),
            listening: None,
        }
    }
}

impl_widget!(stateful eq FoldTile);

impl State for FoldState {
    type Widget = FoldTile;
    type Msg = ();

    fn init_state(&mut self, w: &FoldTile, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, w.open.clone(), ()));
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.listening.take() {
            listening.cancel();
        }
        self.controller.dispose();
    }

    /// The set changed: the tile follows it.
    fn update(&mut self, _: (), w: &FoldTile, _: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.listening {
            listening.handled();
        }
        self.controller
            .set_expanded(w.open.value().contains(&w.prompt));
        Rebuild::No
    }

    fn build(&self, w: &FoldTile, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let thread = read::<ThreadModel, _>(cx);
        let cells = cells::strings::of(cx);
        let timing = thread.transcript().timing_after(w.end);
        let facts = separator::Facts {
            today: None,
            clock: select::<ScreenStates, ViewerClock, _>(cx, |s| s.cells.clock),
            metrics: thread.screen_slots().cells.metrics(&w.prompt.turn),
        };
        let label = timing
            .and_then(|timing| separator::label(timing, facts, cells))
            .unwrap_or_else(|| previous(w.count));
        let (open, prompt) = (w.open.clone(), w.prompt.clone());
        let rows = w.rows.clone();
        let body = rows.iter().fold(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch),
            |column, row| {
                column.child(RowView {
                    row: row.clone(),
                    open: w.open.clone(),
                })
            },
        );
        ExpansionTile::new(Text::new(label), body)
            .controller(self.controller.clone())
            .on_expansion_changed(toggled(cx, open, prompt))
            .into()
    }
}

/// The tile's open/close tells the set of open folds.
fn toggled(
    cx: &mut Cx<'_, FoldState>,
    open: Rc<ValueNotifier<HashSet<ItemKey>>>,
    prompt: ItemKey,
) -> Handler<bool> {
    cx.callback(move |_, on: bool| {
        let mut set = open.value();
        if on {
            set.insert(prompt.clone());
        } else {
            set.remove(&prompt);
        }
        open.set_value(set);
    })
}

/// `3 previous messages` (oracle `TURN_DETAILS_PREVIOUS_MESSAGES`).
fn previous(count: usize) -> String {
    use crate::oracle_strings::transcript::TURN_DETAILS_PREVIOUS_MESSAGES as MANY;
    let text = MANY.replace("{count}", &count.to_string());
    // the oracle's singular is the plural without its `s`
    if count == 1 {
        text.trim_end_matches('s').to_owned()
    } else {
        text
    }
}
