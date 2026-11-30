//! Per-thread UI state handles held directly on [`super::thread_ui::ThreadUi`].
//!
//! These are pure UI controller data structures (zero upward imports into `pages`, `screens`, or
//! `features`). Page-specific algorithms and key tables attach to them via inherent `impl` blocks
//! in `pages::session::transcript::*`.

use std::borrow::Cow;
use std::cell::{Cell, LazyCell, OnceCell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use rtwk::Str;
use rtwk::editing::TextBuffer;
use rtwk::foundation::{Listenable, ValueNotifier};
use rtwk::gestures::{SelectionAreaController, SelectionPoint};
use rtwk::scroll::ListController;

use codex_tui_core::app::effects::CopyFormat;
use codex_tui_core::ids::TurnId;
use codex_tui_core::threads::{ItemKey, ThreadModel};

use super::directives::AppliedQuestionEnds;
use super::finder::Rows;
use super::thread_ui::{Disclosed, Follow};
use crate::sheets::approvals::questions::Kept;

// ---- Small per-thread UI slots ---------------------------------------------------------------

/// The first displayed prompt remains the unnamed tab's label when later turns are sent.
#[derive(Clone, Default)]
pub struct FirstPrompt(pub Rc<RefCell<Option<Str>>>);

impl PartialEq for FirstPrompt {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A safety refusal dismissal travels with the thread's UI when the session page is remounted.
#[derive(Clone, Default)]
pub struct DismissedRefusal(pub Rc<RefCell<Option<TurnId>>>);

impl PartialEq for DismissedRefusal {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Per-thread async-questions editor state (open flag, saved drafts, applied ends): the open flag
/// is a listenable, so what stands where the composer is (and what hides while the editor shows)
/// follows it by listening.
#[derive(Clone, Default)]
pub struct QuestionsHold(pub(crate) Rc<QuestionsInner>);

impl PartialEq for QuestionsHold {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl QuestionsHold {
    /// The editor of the waiting questions is open.
    pub fn is_open(&self) -> bool {
        self.0.open.value()
    }

    /// Opens or closes the editor (listeners hear a change only); whether it was open.
    pub fn set_open(&self, open: bool) -> bool {
        let was = self.0.open.value();
        self.0.open.set_value(open);
        was
    }

    /// What a widget listens to for the editor to open or close.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.0.open.clone()
    }

    /// An answer went out from the editor: the next accepted submit is not the composer's.
    pub fn mark_answered(&self, answered: bool) {
        self.0.answered.set(answered);
    }

    /// Whether the submit the model accepted was an answer (and forget it).
    pub fn take_answered(&self) -> bool {
        self.0.answered.replace(false)
    }
}

pub(crate) struct QuestionsInner {
    pub(crate) open: Rc<ValueNotifier<bool>>,
    pub(crate) answered: Cell<bool>,
    pub(crate) saved: Rc<RefCell<Kept>>,
    pub(crate) ended: AppliedQuestionEnds,
}

impl Default for QuestionsInner {
    fn default() -> Self {
        QuestionsInner {
            open: Rc::new(ValueNotifier::new(false)),
            answered: Cell::new(false),
            saved: Rc::default(),
            ended: AppliedQuestionEnds::default(),
        }
    }
}

// ---- Inline terminal history record ----------------------------------------------------------

/// One thread's record of which immutable rows have already entered the terminal's scrollback.
#[derive(Clone, Default)]
pub struct InlineHistory(pub(crate) Rc<RefCell<InlinePresented>>);

impl PartialEq for InlineHistory {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
pub(crate) struct InlinePresented {
    pub(crate) keys: HashSet<ItemKey>,
    pub(crate) header: bool,
    pub(crate) blocker: Option<InlineBlocker>,
}

pub(crate) struct InlineBlocker {
    pub(crate) index: usize,
    pub(crate) key: ItemKey,
    pub(crate) revision: Option<u64>,
    pub(crate) awaiting_image: bool,
}

// ---- Retained thread snapshots for Find and selection ----------------------------------------

type HeldFindSlot = Rc<RefCell<Option<(Rc<ThreadModel>, u64)>>>;

/// The thread snapshot as it was when Find landed on a match in its live tail.
#[derive(Clone, Default)]
pub struct HeldFind(pub(crate) HeldFindSlot);

impl PartialEq for HeldFind {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A mutable tool's revision held while keyboard selection reads it.
#[derive(Clone, Default)]
pub struct SelectedTool(pub(crate) Rc<RefCell<Option<Rc<ThreadModel>>>>);

impl PartialEq for SelectedTool {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The selected reading revision belonging to the active native selection range.
#[derive(Clone, Default)]
pub struct SelectedRevision(pub(crate) Rc<RefCell<ReadingRevision>>);

impl PartialEq for SelectedRevision {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
pub(crate) struct ReadingRevision {
    pub(crate) range: Option<u64>,
    pub(crate) held: Option<Rc<ThreadModel>>,
}

// ---- Row texts shared by Find, select mode and copy mode -------------------------------------

/// The row's visible text, with ranges that can be masked for Find.
#[derive(PartialEq, Eq)]
pub(crate) struct RowText {
    pub(crate) text: String,
    pub(crate) gutters: Vec<bool>,
    pub(crate) hidden: Vec<Range<usize>>,
}

impl RowText {
    /// Search cannot match a gutter. Keep its byte offsets without storing a second row.
    pub(crate) fn without_gutters(&self) -> Cow<'_, str> {
        if self.hidden.is_empty() {
            return Cow::Borrowed(&self.text);
        }
        let mut masked = String::with_capacity(self.text.len());
        let mut written = 0;
        for range in &self.hidden {
            masked.push_str(&self.text[written..range.start]);
            masked.extend(std::iter::repeat_n('\0', range.len()));
            written = range.end;
        }
        masked.push_str(&self.text[written..]);
        Cow::Owned(masked)
    }
}

/// The rows of a transcript as the list shows them (the list's `item_text` + Find `Rows`).
pub struct RowTexts {
    rows: Vec<Rc<RowText>>,
    keys: Vec<Option<ItemKey>>,
    starts: Vec<usize>,
    reverse: bool,
    hide_gutters: bool,
    revision: u64,
    flat: OnceCell<Flat>,
}

/// The text of the list as a caret reads it, made once for these rows.
pub struct Flat {
    pub text: Rc<str>,
    pub buffer: TextBuffer,
    pub stops: Vec<Range<usize>>,
}

impl Flat {
    /// The index of the stop that has `offset` in it, the end of the line included.
    pub fn index_at(&self, offset: usize) -> Option<usize> {
        let at = self.stops.partition_point(|line| line.end < offset);
        self.stops
            .get(at)
            .filter(|line| line.start <= offset)
            .map(|_| at)
    }

    /// The stop that has `offset` in it.
    pub fn line_at(&self, offset: usize) -> Option<&Range<usize>> {
        self.index_at(offset).map(|at| &self.stops[at])
    }

    /// The byte after the grapheme at `offset`, within `line`.
    pub fn grapheme_end(&self, offset: usize, line: &Range<usize>) -> usize {
        if offset >= line.end {
            return offset;
        }
        self.buffer
            .character_end_after_in(offset, line.start, line.end)
    }
}

impl RowTexts {
    pub(crate) fn new(
        rows: Vec<Rc<RowText>>,
        keys: Vec<Option<ItemKey>>,
        reverse: bool,
        hide_gutters: bool,
        revision: u64,
    ) -> RowTexts {
        let mut at = 0;
        let starts = rows
            .iter()
            .map(|row| {
                let start = at;
                at += row.text.len() + 1;
                start
            })
            .collect();
        RowTexts {
            rows,
            keys,
            starts,
            reverse,
            hide_gutters,
            revision,
            flat: OnceCell::new(),
        }
    }

    /// The text of the list as a caret reads it.
    pub fn flat(&self) -> &Flat {
        self.flat.get_or_init(|| {
            let mut text = String::new();
            let mut stops = Vec::new();
            for row in &self.rows {
                let mut at = text.len();
                for (nth, line) in row.text.split('\n').enumerate() {
                    if !row.gutters.get(nth).copied().unwrap_or(false) {
                        stops.push(at..at + line.len());
                    }
                    at += line.len() + 1;
                }
                text.push_str(&row.text);
                text.push('\n');
            }
            text.pop();
            let buffer = TextBuffer::new(&text);
            Flat {
                text: buffer.text(),
                buffer,
                stops,
            }
        })
    }

    /// The row that has byte `offset` of the list's text, and the byte of that row's text.
    pub fn row_at(&self, offset: usize) -> (usize, usize) {
        let row = self.starts.partition_point(|start| *start <= offset);
        let row = row.saturating_sub(1);
        (row, offset - self.starts.get(row).copied().unwrap_or(0))
    }

    /// Byte `offset` of row `row`'s text, as a byte of the list's text.
    pub fn flat_offset(&self, row: usize, offset: usize) -> usize {
        self.starts.get(row).copied().unwrap_or(0) + offset
    }

    /// How many rows there are.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The text of row `row` (oldest first): empty past the last.
    pub fn row_text(&self, row: usize) -> &str {
        self.rows.get(row).map_or("", |row| row.text.as_str())
    }

    pub(crate) fn scan_text(&self, row: usize) -> Cow<'_, str> {
        let Some(row) = self.rows.get(row) else {
            return Cow::Borrowed("");
        };
        if self.hide_gutters {
            row.without_gutters()
        } else {
            Cow::Borrowed(&row.text)
        }
    }

    /// The transcript item whose row this is, if the row has one.
    pub(crate) fn item_key(&self, row: usize) -> Option<&ItemKey> {
        self.keys.get(row)?.as_ref()
    }

    /// The current logical row of this item, following any older history that joined.
    pub(crate) fn row_of_item(&self, key: &ItemKey) -> Option<usize> {
        self.keys.iter().position(|item| item.as_ref() == Some(key))
    }

    /// Whether line `line` of row `row` is a gutter.
    pub fn is_gutter(&self, row: usize, line: usize) -> bool {
        self.rows
            .get(row)
            .and_then(|row| row.gutters.get(line))
            .copied()
            .unwrap_or(false)
    }

    /// The revision of the transcript the rows were read from.
    pub fn revision_of(&self) -> u64 {
        self.revision
    }

    /// The place in the list's text of the byte `offset` of row `row`: the list's own point
    /// (`ListController::selection_point`), none while the list is not laid out.
    pub fn point(
        &self,
        scroll: &ListController,
        row: usize,
        offset: usize,
    ) -> Option<SelectionPoint> {
        scroll.selection_point(self.index_of(row), offset)
    }

    /// Selects bytes `start` to `end` of row `row`'s text in the area (what a search shows its
    /// match by); false while the list is not laid out.
    pub fn select_in_row(
        &self,
        scroll: &ListController,
        controller: &SelectionAreaController,
        row: usize,
        start: usize,
        end: usize,
    ) -> bool {
        match self
            .point(scroll, row, start)
            .zip(self.point(scroll, row, end))
        {
            Some((from, to)) => {
                controller.select_between(from, to);
                true
            }
            None => false,
        }
    }

    /// The `ListController`'s index of row `row` (oldest first): a reverse list counts from its
    /// bottom.
    pub fn index_of(&self, row: usize) -> usize {
        if self.reverse {
            self.rows.len() - 1 - row
        } else {
            row
        }
    }
}

impl PartialEq for RowTexts {
    fn eq(&self, other: &RowTexts) -> bool {
        self.reverse == other.reverse
            && self.hide_gutters == other.hide_gutters
            && self.rows == other.rows
            && self.keys == other.keys
    }
}

impl Rows for RowTexts {
    fn count(&self) -> usize {
        self.rows.len()
    }

    fn text(&self, row: usize) -> Cow<'_, str> {
        self.scan_text(row)
    }
}

// ---- Markdown copy marks ---------------------------------------------------------------------

/// What a run of a node's text is wrapped in, outermost first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Inline {
    Link(Arc<str>),
    Delimiter(&'static str),
    Code,
    Ignored,
}

/// The semantic annotations of one Markdown node, in byte offsets of the node's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub prefix: String,
    pub continuation: String,
    pub item_prefix: String,
    pub code: bool,
    pub table: bool,
    pub heading: usize,
    pub hard_breaks: Vec<usize>,
    pub(crate) runs: Vec<(Range<usize>, Vec<Inline>)>,
    pub(crate) literal: Vec<Range<usize>>,
}

/// One `Text` leaf of a `MarkdownView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub text: String,
    pub before: &'static str,
    pub copy: Line,
}

/// The Markdown bodies of the transcript's rows and the selection area that reads them.
#[derive(Clone, Default)]
pub struct Marks(pub(crate) Rc<MarksShared>);

#[derive(Default)]
pub(crate) struct MarksShared {
    pub(crate) rows: RefCell<Vec<Rc<[Node]>>>,
    pub(crate) area: RefCell<Option<SelectionAreaController>>,
}

impl PartialEq for Marks {
    fn eq(&self, other: &Marks) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

// ---- Activity focus (F4 folds & cells) -------------------------------------------------------

/// Which folds the reader opened.
#[derive(Clone, Debug, Default)]
pub struct Unfolded {
    keys: HashSet<ItemKey>,
}

impl Unfolded {
    pub fn is_open(&self, ids: &[ItemKey]) -> bool {
        ids.iter().any(|id| self.keys.contains(id))
    }

    /// Opens a closed fold, closes an open one.
    pub fn toggle(&mut self, ids: &[ItemKey]) {
        if self.is_open(ids) {
            for id in ids {
                self.keys.remove(id);
            }
        } else {
            self.keys.extend(ids.iter().cloned());
        }
    }
}

/// A stop of the F4 walk: a fold of turn details or a disclosing cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub ids: Vec<ItemKey>,
    pub cell: bool,
}

impl Stop {
    pub fn fold(ids: Vec<ItemKey>) -> Stop {
        Stop { ids, cell: false }
    }

    pub fn cell(key: ItemKey) -> Stop {
        Stop {
            ids: vec![key],
            cell: true,
        }
    }

    pub(crate) fn overlaps(&self, ids: &[ItemKey]) -> bool {
        ids.iter().any(|id| self.ids.contains(id))
    }
}

pub(crate) type Stops = Vec<(usize, Stop)>;

/// The printed rows that F4 can visit, prepared lazily on first navigation request.
pub(crate) struct Walk(LazyCell<Stops, Box<dyn FnOnce() -> Stops>>);

impl Walk {
    pub(crate) fn new(collect: impl FnOnce() -> Stops + 'static) -> Self {
        Self(LazyCell::new(Box::new(collect)))
    }

    pub(crate) fn stops(&self) -> &[(usize, Stop)] {
        &self.0
    }

    pub(crate) fn row(&self, ids: &[ItemKey]) -> Option<usize> {
        self.stops()
            .iter()
            .find_map(|(row, stop)| stop.overlaps(ids).then_some(*row))
    }
}

/// The folds and disclosing cells of a thread's transcript: which are open, which has focus.
#[derive(Clone)]
pub struct Activity(pub(crate) Rc<ActivityShared>);

pub(crate) struct ActivityShared {
    pub(crate) focused: RefCell<Option<Stop>>,
    pub(crate) folds: RefCell<Vec<Weak<Walk>>>,
    pub(crate) disclosed: Disclosed,
    pub(crate) open: RefCell<Unfolded>,
    pub(crate) revision: Cell<u64>,
    pub(crate) reveal: Cell<bool>,
    pub(crate) ticks: Rc<ValueNotifier<u32>>,
}

impl PartialEq for Activity {
    fn eq(&self, other: &Activity) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Activity {
    /// Creates an activity controller linked to `disclosed`.
    pub fn new(disclosed: Disclosed) -> Activity {
        let ticks = Rc::new(ValueNotifier::new(0u32));
        let heard = ticks.clone();
        disclosed.listenable().add_listener(Rc::new(move || {
            heard.set_value(heard.value().wrapping_add(1));
        }));
        Activity(Rc::new(ActivityShared {
            focused: RefCell::default(),
            folds: RefCell::default(),
            disclosed,
            open: RefCell::default(),
            revision: Cell::new(0),
            reveal: Cell::new(false),
            ticks,
        }))
    }
}

// ---- Select mode controller ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectUnit {
    Character,
    Line,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectMark {
    pub(crate) anchor: usize,
    pub(crate) unit: SelectUnit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectMotion {
    Left,
    Right,
    Rows(isize),
    WordForward,
    WordBackward,
    WordEnd,
    LineStart,
    LineEnd,
    Beginning,
    End,
}

pub(crate) struct KeyboardEndpoint {
    pub(crate) item: ItemKey,
    pub(crate) offset: usize,
}

pub(crate) enum KeyboardRange {
    Starting {
        text: String,
        offset: Option<usize>,
        motion: Vec<SelectMotion>,
    },
    Extending {
        anchor: KeyboardEndpoint,
        end: KeyboardEndpoint,
        column: Option<usize>,
        motion: Vec<SelectMotion>,
    },
}

#[derive(Default)]
pub(crate) struct SelectData {
    pub(crate) active: bool,
    pub(crate) keyboard: Option<KeyboardRange>,
    pub(crate) placed: bool,
    pub(crate) adopt: bool,
    pub(crate) cursor: usize,
    pub(crate) mark: Option<SelectMark>,
    pub(crate) column: Option<usize>,
    pub(crate) follow: Option<Follow>,
    pub(crate) rows: Option<Rc<RowTexts>>,
    pub(crate) shown: Option<(Range<usize>, u64)>,
    pub(crate) decorated: Option<(Range<usize>, u64)>,
    pub(crate) reveal: bool,
    pub(crate) watched: bool,
    pub(crate) refused: bool,
    pub(crate) query: String,
    pub(crate) beginning: bool,
}

pub(crate) struct SelectInner {
    pub(crate) data: RefCell<SelectData>,
    pub(crate) ticks: Rc<ValueNotifier<u32>>,
    pub(crate) attached: Cell<bool>,
}

/// The keyboard select mode controller of one thread's transcript.
#[derive(Clone)]
pub struct Select(pub(crate) Rc<SelectInner>);

impl PartialEq for Select {
    fn eq(&self, other: &Select) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for Select {
    fn default() -> Select {
        Select(Rc::new(SelectInner {
            data: RefCell::default(),
            ticks: Rc::new(ValueNotifier::new(0)),
            attached: Cell::new(false),
        }))
    }
}

impl Select {
    /// Notifies when select mode starts, moves, marks, or exits.
    pub fn ticks(&self) -> Rc<ValueNotifier<u32>> {
        self.0.ticks.clone()
    }
}

// ---- Copy mode controller --------------------------------------------------------------------

/// A block written in the Markdown source of a message, as the copy feature cuts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Code(String),
    Quote { source: String, copied: String },
}

/// What copy mode reads of a message's source: handed in by the feature that begins it.
#[derive(Clone, Copy)]
pub struct Cutter {
    pub pieces: fn(&str) -> Vec<Piece>,
    pub whole: fn(&str, &str) -> Option<String>,
}

/// What a cell fills for the copy target it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Row,
    Block(usize),
}

/// One piece the reader can copy in copy mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub row: usize,
    pub fill: Option<Fill>,
    pub range: Range<usize>,
    pub label: &'static str,
    pub payload: Option<String>,
}

impl Target {
    pub(crate) fn same_source(&self, other: &Self) -> bool {
        std::ptr::eq(self, other) || self.label == other.label && self.payload == other.payload
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PieceId {
    pub(crate) item: ItemKey,
    pub(crate) ordinal: usize,
}

/// What the transcript read for copy mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets {
    pub(crate) list: Vec<(PieceId, Rc<Target>)>,
    pub(crate) response: Option<(ItemKey, Rc<Target>)>,
}

/// What a copy of the target answers with where it is not what the area selects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyPayload {
    pub text: String,
    pub format: CopyFormat,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CopyCursor {
    Response,
    Piece {
        id: PieceId,
        source: Rc<Target>,
        at: Option<usize>,
    },
}

pub(crate) struct CopyData {
    pub(crate) active: bool,
    pub(crate) placed: bool,
    pub(crate) at: CopyCursor,
    pub(crate) response: Option<(ItemKey, Rc<Target>)>,
    pub(crate) targets: Rc<Targets>,
    pub(crate) follow: Option<Follow>,
    pub(crate) cutter: Option<Cutter>,
    pub(crate) shown: Option<(usize, Range<usize>, u64)>,
    pub(crate) reveal: bool,
    pub(crate) pending: Option<CopyPayload>,
}

pub(crate) struct CopyInner {
    pub(crate) data: RefCell<CopyData>,
    pub(crate) marks: Marks,
    pub(crate) ticks: Rc<ValueNotifier<u32>>,
}

/// The copy mode controller of one thread's transcript.
#[derive(Clone)]
pub struct CopyMode(pub(crate) Rc<CopyInner>);

impl PartialEq for CopyMode {
    fn eq(&self, other: &CopyMode) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl CopyMode {
    pub fn new(marks: Marks, ticks: Rc<ValueNotifier<u32>>) -> CopyMode {
        CopyMode(Rc::new(CopyInner {
            data: RefCell::new(CopyData {
                active: false,
                placed: false,
                at: CopyCursor::Response,
                response: None,
                targets: Rc::default(),
                follow: None,
                cutter: None,
                shown: None,
                reveal: false,
                pending: None,
            }),
            marks,
            ticks,
        }))
    }
}
