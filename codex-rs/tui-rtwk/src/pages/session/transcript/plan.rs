//! The visual projection of a thread's items into rows (ADR-013: what the transcript shows, not
//! what the thread is). [`Plan::of`] is a pure function of the `Transcript` and three flags; the
//! view runs it again when the thread's layout changes, never on a streamed delta.
//!
//! What it does: skips what only the detailed transcript shows, joins a run of explorations or
//! computer calls into one cell, folds a completed turn's work behind its prompt and a run of
//! tool calls behind one summary row (both under `collapse_turn_details`).

use std::collections::HashMap;
use std::rc::Rc;

use rtwk::binding::{AppBinding, ScreenMode};
use rtwk::provider::{Provider, ProxyProvider0, read, select};
use rtwk::{AnyWidget, Cx, Key, StatelessWidget, impl_widget};

use codex_tui_core::app::SessionSlice;
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::{HistoryState, Item, ItemKey, MessagePhase, ThreadModel, Transcript};

use crate::pages::session::cells::user;
use crate::pages::session::transcript_header;

/// An item of the transcript: its index now and its key (the index alone moves when an older
/// page arrives).
#[derive(Clone, Debug, PartialEq)]
pub struct At {
    pub index: usize,
    pub key: ItemKey,
}

/// What a fold hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldKind {
    /// The work of a completed turn, behind its prompt.
    Details,
    /// A run of tool calls of one turn, behind one summary row.
    Calls,
}

/// One row of the list, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// The session heading above the first turn.
    Header,
    /// One cell: its item first, then the calls that share it (a run of explorations or computer
    /// calls). `end`: the index whose turn timing closes the cell with its `Worked for` row.
    /// `joins`: a prompt that follows a prompt (the detailed transcript puts no blank row between).
    /// `first`: the thread's first item with no heading above it: no blank row above.
    Cell {
        at: Vec<At>,
        end: Option<usize>,
        joins: bool,
        first: bool,
    },
    /// A prompt-only turn's closing `Worked for ...` separator row, split out as its own list item
    /// so scrolling past the prompt onto its separator pins the prompt without re-measuring Markdown.
    Completion {
        head: ItemKey,
        end: usize,
    },
    /// `hidden` behind a header. `head`: the item the fold is named by (the prompt of a turn, the
    /// first call of a run); `end`: the index whose turn timing the details' header reads.
    Fold {
        kind: FoldKind,
        head: ItemKey,
        hidden: Vec<Row>,
        end: Option<usize>,
    },
}

impl Row {
    /// What identifies the row across rebuilds: the list keeps the state of the rows it keeps
    /// when a row comes at the end or an older page before the first.
    pub fn key(&self) -> Key {
        match self {
            Row::Header => Key::value("session header"),
            Row::Cell { at, .. } => Key::value(at[0].key.clone()),
            Row::Completion { head, .. } => Key::value(("completion", head.clone())),
            Row::Fold { kind, head, .. } => Key::value((head.clone(), *kind == FoldKind::Calls)),
        }
    }

    /// Every item the row shows.
    pub fn items(&self) -> Vec<&At> {
        match self {
            Row::Header | Row::Completion { .. } => Vec::new(),
            Row::Cell { at, .. } => at.iter().collect(),
            Row::Fold { hidden, .. } => hidden.iter().flat_map(Row::items).collect(),
        }
    }
}

/// What shapes the rows besides the thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opts {
    /// `collapse_turn_details`: turns fold, runs of calls fold.
    pub fold: bool,
    /// The detailed transcript (Ctrl+T): the detailed-only items show, nothing folds.
    pub detailed: bool,
    /// The heading above the first row: the thread's history starts at its first turn.
    pub header: bool,
    /// The chat owns its transcript ([`owned`]): prompts join as in the detailed transcript.
    pub owned: bool,
}

impl Opts {
    /// The options of `thread` as the reader asked for them; `heading`: the page has a session
    /// heading to show ([`heading`]); `owned`: the chat owns its transcript ([`owned`]).
    pub fn of(
        thread: &ThreadModel,
        fold: bool,
        detailed: bool,
        heading: bool,
        owned: bool,
    ) -> Opts {
        Opts {
            fold: fold && !detailed,
            detailed,
            header: heading && thread.history_state() == HistoryState::Complete,
            owned,
        }
    }
}

/// Whether the chat owns its transcript (`tui.fullscreen_transcript`, not the inline region): the
/// prompt pins over the list, and prompts join as in the detailed transcript.
pub fn owned<S: 'static>(cx: &mut Cx<'_, S>) -> bool {
    let inline = AppBinding::maybe_of(cx).is_some_and(|b| b.mode() == ScreenMode::Inline);
    !inline
        && Provider::<TuiSettings>::maybe_of(cx, false)
            .is_some_and(|_| select::<TuiSettings, bool, _>(cx, |s| s.transcript_owned))
}

/// Whether there is a session heading to show over the first row (`header_available`): while the
/// session starts (its directory `loading`), once a directory is known unless the history opens
/// with none (`headerless`), and the detailed transcript's raw heading once the session said its
/// facts.
pub fn heading<S: 'static>(cx: &mut Cx<'_, S>, detailed: bool) -> bool {
    let starting = select::<SessionSlice, bool, _>(cx, transcript_header::startup_draft);
    let (headerless, facts_dir, raw) = select::<ScreenStates, (bool, bool, bool), _>(cx, |states| {
        (
            states.chat.headerless,
            states
                .chat
                .status
                .cwd
                .as_deref()
                .is_some_and(|cwd| !cwd.is_empty()),
            states.chat.raw_output,
        )
    });
    let (session, session_dir) = select::<ThreadModel, (bool, bool), _>(cx, |thread| {
        let header = thread.screen_slots().chat.session_header.as_deref();
        (
            header.is_some(),
            header.is_some_and(|header| !header.cwd.is_empty()),
        )
    });
    let _ = detailed;
    starting || (raw && session) || (!headerless && (session_dir || facts_dir))
}

/// Whether a thread shorter than the window sits at its top: one nobody writes to, one that starts
/// at its session heading, one that opens with none (`headerless`). Any other sits at the bottom,
/// over the composer.
pub fn starts_at_top<S: 'static>(cx: &mut Cx<'_, S>, detailed: bool) -> bool {
    let headerless = select::<ScreenStates, bool, _>(cx, |states| states.chat.headerless);
    let read_only = select::<ThreadModel, bool, _>(cx, ThreadModel::read_only);
    read_only || headerless || heading(cx, detailed)
}

/// The plan for everything below it: the list, F4, Find, copy and the pinned prompt read the one
/// `Plan` (a `Provider`) and none plans for itself. It is built again when what a plan reads
/// changes (the thread's layout, a tool call, the history reaching its first turn, the settings'
/// fold) and never on a streamed delta. Put above the transcript and the composer's mode layers.
#[derive(Clone)]
pub struct PlanScope {
    /// The detailed transcript (Ctrl+T): the detailed-only items show, nothing folds.
    pub detailed: bool,
    pub child: AnyWidget,
}

impl PartialEq for PlanScope {
    fn eq(&self, other: &Self) -> bool {
        self.detailed == other.detailed && self.child == other.child
    }
}

impl_widget!(stateless eq PlanScope);

impl StatelessWidget for PlanScope {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let fold = Provider::<TuiSettings>::maybe_of(cx, false)
            .is_some_and(|_| select::<TuiSettings, bool, _>(cx, |s| s.collapse_turn_details));
        // what a plan reads of the thread: the layout, the tool calls (a lone finished search
        // stays a row), whether the history begins at its first turn, and whether the latest item
        // gained a turn completion timing
        let _key = select::<ThreadModel, (u64, u64, u64, bool, bool), _>(cx, |t| {
            let tr = t.transcript();
            (
                tr.reset_revision(),
                tr.layout_revision(),
                tr.activity_revision(),
                t.history_state() == HistoryState::Complete,
                last_timed(tr),
            )
        });
        let detailed = self.detailed;
        let heading = heading(cx, detailed);
        let owned = owned(cx);
        // a plan is made again only when its key moved: a rebuild of the scope for another
        // reason (the page's) hands the same `Rc<Plan>` on, so nothing below it is told
        ProxyProvider0::<Plan>::new(move |cx, before| {
            let thread = read::<ThreadModel, _>(cx);
            let (transcript, opts) = (
                thread.transcript(),
                Opts::of(&thread, fold, detailed, heading, owned),
            );
            match before {
                Some(plan) if plan.key == PlanKey::of(transcript, opts) => plan,
                _ => Rc::new(Plan::of(transcript, opts)),
            }
        })
        .child(self.child.clone())
        .into()
    }
}

/// What a plan was made from: the options and what it reads of the transcript (the layout, the
/// tool calls: a lone finished search stays a row). A streamed delta moves none of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanKey {
    opts: Opts,
    reset: u64,
    layout: u64,
    activity: u64,
    last_timed: bool,
}

fn last_timed(t: &Transcript) -> bool {
    t.len()
        .checked_sub(1)
        .and_then(|last| t.timing_after(last))
        .is_some()
}

impl PlanKey {
    fn of(t: &Transcript, opts: Opts) -> PlanKey {
        PlanKey {
            opts,
            reset: t.reset_revision(),
            layout: t.layout_revision(),
            activity: t.activity_revision(),
            last_timed: last_timed(t),
        }
    }
}

/// The rows, and where each one is by its key (the list asks to keep its place).
pub struct Plan {
    pub rows: Vec<Row>,
    key: PlanKey,
    by_key: HashMap<Key, usize>,
}

impl Plan {
    pub fn of(t: &Transcript, opts: Opts) -> Plan {
        let rows = rows(t, opts);
        // the keys are `Key::value`s (`Row::key`): equal by what they hold, never a `GlobalKey`
        #[allow(clippy::mutable_key_type)]
        let by_key = rows
            .iter()
            .enumerate()
            .map(|(i, row)| (row.key(), i))
            .collect();
        Plan {
            rows,
            key: PlanKey::of(t, opts),
            by_key,
        }
    }

    /// Whether `newer` is of a thread whose history was replaced (a resume), not added to.
    pub fn replaced_by(&self, newer: &Plan) -> bool {
        self.key.reset != newer.key.reset
    }

    pub fn position(&self, key: &Key) -> Option<usize> {
        self.by_key.get(key).copied()
    }
}

/// Entries only the detailed transcript shows.
fn hidden(item: &Item) -> bool {
    item.is_detailed_only() || matches!(item, Item::Notice(n) if n.detailed_only())
}

fn cell_end(t: &Transcript, opts: Opts, at: &[At]) -> usize {
    let last = at.last().map_or(0, |at| at.index);
    let hidden_of_turn = |j: &usize| {
        !opts.detailed
            && t.get(*j)
                .is_some_and(|(k, i)| k.turn == at[0].key.turn && hidden(i))
    };
    (last + 1..t.len())
        .take_while(hidden_of_turn)
        .last()
        .unwrap_or(last)
}

fn is_shown_prompt(t: &Transcript, at: &[At]) -> bool {
    let Some(first) = at.first() else {
        return false;
    };
    let Some((_, item)) = t.get(first.index).filter(|(k, _)| **k == first.key) else {
        return false;
    };
    match item {
        Item::User(prompt) => !prompt.shown().text.trim().is_empty() || !prompt.images.is_empty(),
        Item::VoiceTranscript {
            role: codex_tui_core::threads::voice_transcript::Role::User,
            text,
        } => !text.trim().is_empty(),
        _ => false,
    }
}

fn rows(t: &Transcript, opts: Opts) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    if opts.header {
        rows.push(Row::Header);
    }
    let mut run = None;
    let mut after_prompt = false;
    for (index, (key, item)) in t.iter().enumerate() {
        if !opts.detailed && hidden(item) {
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
            after_prompt = false;
            continue;
        }
        run = group;
        // a prompt with nothing to draw is laid out as if it were not there
        let prompt = matches!(item, Item::User(p) if !user::is_blank(p));
        rows.push(Row::Cell {
            at: vec![at],
            end: None,
            joins: (opts.detailed || opts.owned) && prompt && after_prompt,
            first: index == 0 && !opts.header,
        });
        let turn_end = (index + 1..t.len())
            .take_while(|j| {
                !opts.detailed
                    && t.get(*j)
                        .is_some_and(|(k, i)| k.turn == key.turn && hidden(i))
            })
            .last()
            .unwrap_or(index);
        after_prompt = prompt && t.timing_after(turn_end).is_none();
    }
    for row in &mut rows {
        if let Row::Cell { at, end, .. } = row {
            *end = Some(cell_end(t, opts, at));
        }
    }
    if opts.fold {
        rows = fold_turns(t, rows);
        rows = fold_calls(t, rows);
    }
    // Split a prompt-only turn's closing `Worked for ...` separator into its own `Row::Completion`
    // so `PromptHeader` can pin the prompt as soon as the prompt row scrolls out of view.
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match row {
            Row::Cell {
                at,
                end: Some(end),
                joins,
                first,
            } if is_shown_prompt(t, &at) && t.timing_after(end).is_some() => {
                let head = at[0].key.clone();
                out.push(Row::Cell {
                    at,
                    end: None,
                    joins,
                    first,
                });
                out.push(Row::Completion { head, end });
            }
            other => out.push(other),
        }
    }
    out
}

/// Each completed turn's work behind its prompt.
fn fold_turns(t: &Transcript, rows: Vec<Row>) -> Vec<Row> {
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
    out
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
    if hidden.is_empty() {
        return kept();
    }
    let end = part.iter().rev().find_map(|row| match row {
        Row::Cell { end: Some(end), .. } => Some(*end),
        _ => None,
    });
    let timed = end.is_some_and(|i| t.timing_after(i).is_some());
    let mut out = vec![
        part[0].clone(),
        Row::Fold {
            kind: FoldKind::Details,
            head: at[0].key.clone(),
            hidden,
            end,
        },
    ];
    for (i, row) in part.iter().enumerate().skip(1) {
        if folds(i, row) {
            continue;
        }
        let mut kept = row.clone();
        if timed && let Row::Cell { end, .. } = &mut kept {
            *end = None;
        }
        out.push(kept);
    }
    out
}

/// A run of cells that hold tool calls, of one turn, becomes one summary row (oracle
/// `ToolGroup`); a single finished web search stays a row of its own. The rows inside a fold of
/// turn details are grouped too.
fn fold_calls(t: &Transcript, rows: Vec<Row>) -> Vec<Row> {
    let calls = |row: &Row| match row {
        Row::Cell { at, .. } => t
            .get(at[0].index)
            .filter(|(_, item)| item.call_count() > 0)
            .map(|(key, _)| key.turn.clone()),
        _ => None,
    };
    let mut out = Vec::with_capacity(rows.len());
    let mut run: Vec<Row> = Vec::new();
    let flush = |run: &mut Vec<Row>, out: &mut Vec<Row>| {
        let single_web = run.len() == 1
            && matches!(&run[0], Row::Cell { at, .. } if at.len() == 1
                && matches!(t.get(at[0].index), Some((_, Item::Web(web))) if web.completed));
        match run.first() {
            Some(Row::Cell { at, .. }) if !single_web => out.push(Row::Fold {
                kind: FoldKind::Calls,
                head: at[0].key.clone(),
                hidden: std::mem::take(run),
                end: None,
            }),
            _ => out.append(run),
        }
    };
    for row in rows {
        let row = match row {
            Row::Fold {
                kind: FoldKind::Details,
                head,
                hidden,
                end,
            } => Row::Fold {
                kind: FoldKind::Details,
                head,
                hidden: fold_calls(t, hidden),
                end,
            },
            row => row,
        };
        match (calls(&row), run.first().and_then(calls)) {
            (Some(turn), Some(first)) if turn == first => run.push(row),
            (Some(_), _) => {
                flush(&mut run, &mut out);
                run.push(row);
            }
            (None, _) => {
                flush(&mut run, &mut out);
                out.push(row);
            }
        }
    }
    flush(&mut run, &mut out);
    out
}
