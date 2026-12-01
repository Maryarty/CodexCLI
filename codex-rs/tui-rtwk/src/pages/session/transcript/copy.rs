//! Copy mode (`/copy`): a cursor walks what the thread lets the reader copy alone, marks it, and
//! Enter hands its source to whoever asks for the copy.
//!
//! The walk is the thread's visible rows, oldest first: a prompt as a whole, then the code blocks
//! and quotes of its Markdown; an assistant message's code blocks and quotes; last, the whole of
//! the latest response (where the cursor begins). It is cut once, when the mode begins
//! ([`CopyController::begin`]), from the plan's rows and the items' *source* — never the
//! rendering — so what is copied is what the author wrote and a message replaced under the
//! cursor does not change it (the oracle freezes the revision the same way). The blocks are
//! rtwk's `parse_markdown` of the source: the same top-level blocks, in the same order, that the
//! cell draws, so a block's index is the cell's own (`Fill::Block`).
//!
//! The mark is not a selection decoration: it fills the target's cells, padding and blank rows
//! included, which no text range can. Each row asks [`CopyController::fill_of`] for its item and
//! gives the answer to its cell (`Place::fill`); the cells draw it ([`reversed`]). The row
//! rebuilds when [`CopyController::target`] changes, no other does.
//!
//! The keys are a table ([`KEYS`]) to [`Step`]s that the controller's methods run; the composer's
//! mode layer maps a key to its step and turns [`Keyed::Copy`] into a `CopyJob`. Marking a block
//! inside a tall item shows the item (`list.ensure_index_visible`: rtwk gives the list no rect
//! inside an item).

use std::cell::Cell;
use std::rc::Rc;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use rtwk::foundation::ValueNotifier;
use rtwk::layout::{CellPainter, CustomPaint};
use rtwk::render::Pen;
use rtwk::style::Attrs;
use rtwk_core::canvas::Canvas;
use rtwk_rich::markdown::{Block, MdBlock, MdInline, parse_markdown};

use codex_tui_core::threads::{Item, ItemKey, Transcript};

use super::plan::{Plan, Row};
use super::strings::Strings;
use crate::widgets::measure::{self, Measure};
use rtwk::scroll::ListController;

/// What a cell fills for the copy target it holds: the whole row of its item, or one top-level
/// block of its Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Row,
    Block(usize),
}

/// What a target is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Whole,
    User,
    Code,
    Quote,
}

impl Label {
    /// The words of the footer (`Copy <words>`).
    pub fn words(self, table: &Strings) -> &'static str {
        match self {
            Label::Whole => table.copy_whole,
            Label::User => table.copy_user,
            Label::Code => table.copy_code,
            Label::Quote => table.copy_quote,
        }
    }
}

/// One stop of the walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The row the mark is in; none for the whole response of a thread that has none.
    pub item: Option<ItemKey>,
    /// The item's revision when the walk was cut, so a replacement does not highlight another block.
    pub revision: Option<u64>,
    pub fill: Fill,
    pub label: Label,
    /// What Enter copies.
    pub payload: String,
}

/// What copy mode asks of the feature that begins it (a page does not name that feature).
#[derive(Clone, Copy)]
pub struct Cutter {
    /// The visible Markdown of a response (its source and the session's directory).
    pub whole: fn(&str, &str) -> Option<String>,
    /// A line of a quote without its file directive (a line of directives only becomes empty).
    pub strip: fn(&str) -> String,
}

/// `/copy` asked in place: the feature (outside the page) leaves the wish here and the page's
/// copy mode begins it, over the rows it holds (the plan is the page's). A mailbox with a
/// listener, as a controller of the thread (`ThreadUi`): none listens while no page stands.
#[derive(Clone, Default)]
pub struct CopyWish(Rc<WishInner>);

#[derive(Default)]
struct WishInner {
    pending: std::cell::Cell<Option<Cutter>>,
    taken: std::cell::Cell<bool>,
    changed: Rc<rtwk::foundation::ChangeNotifier>,
}

impl PartialEq for CopyWish {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl CopyWish {
    /// Asks for copy mode; false where no page stands to begin it.
    pub fn ask(&self, cutter: Cutter) -> bool {
        if !self.0.taken.get() {
            return false;
        }
        self.0.pending.set(Some(cutter));
        self.0.changed.notify_listeners();
        true
    }

    /// The page that begins the mode is there (or gone).
    pub fn attach(&self, there: bool) {
        self.0.taken.set(there);
    }

    /// The wish, once.
    pub fn take(&self) -> Option<Cutter> {
        self.0.pending.take()
    }

    /// What the page listens to.
    pub fn listenable(&self) -> Rc<dyn rtwk::foundation::Listenable> {
        self.0.changed.clone()
    }
}

/// What the walk is cut from: the thread's rows now, and where the list shows them.
pub struct Doc<'a> {
    pub transcript: &'a Transcript,
    pub plan: &'a Plan,
    pub list: &'a ListController,
    /// The session's directory (the response's file directives read against it).
    pub cwd: &'a str,
}

/// What a step of the mode asks of the one who owns the modes.
#[derive(Debug, PartialEq, Eq)]
pub enum Keyed {
    /// Not a step of the mode (the paging keys scroll the list).
    Pass,
    /// Taken: the cursor moved.
    Taken,
    /// Copy `payload` and follow the transcript's tail once the copy is confirmed (`whole`: the
    /// payload is a response's Markdown source, offered as Markdown). The mode stays until its
    /// owner calls [`CopyController::end`].
    Copy { payload: String, whole: bool },
    /// The mode ended (already cleaned): back to reading.
    Leave,
}

/// What a key of the mode asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    First,
    Last,
    Copy,
    Leave,
    Page,
}

/// The keys of the mode, spelled as in a keymap file (`keymap::meaning` reads them).
pub const KEYS: &[(&[&str], Step)] = &[
    (&["up", "k"], Step::Up),
    (&["down", "j"], Step::Down),
    (&["home", "g"], Step::First),
    (&["end", "shift+g"], Step::Last),
    (
        &["enter", "ctrl+c", "super+c", "ctrl+shift+c", "ctrl+insert"],
        Step::Copy,
    ),
    (&["escape"], Step::Leave),
    (&["pageup", "pagedown"], Step::Page),
];

#[derive(Clone)]
pub struct CopyController {
    /// The stop of the walk under the cursor; none while the mode is off.
    pub target: Rc<ValueNotifier<Option<usize>>>,
    /// The stops, cut when the mode began.
    walk: Rc<ValueNotifier<Rc<[Target]>>>,
    /// Whether the active target's item has been replaced since the walk was cut.
    stale: Rc<Cell<bool>>,
    /// The transcript viewport's latest `(width, height)` in cells (set by `Rows`).
    viewport: Rc<Cell<(usize, usize)>>,
    /// The viewport's text measurement handle (`rtwk::text::segmenter_of`).
    measure: Rc<Cell<Measure>>,
}

impl Default for CopyController {
    fn default() -> Self {
        CopyController {
            target: Rc::new(ValueNotifier::new(None)),
            walk: Rc::new(ValueNotifier::new(Rc::from([]))),
            stale: Rc::new(Cell::new(false)),
            viewport: Rc::new(Cell::new((0, 0))),
            measure: Rc::new(Cell::new(Measure::default())),
        }
    }
}

impl CopyController {
    /// Records the transcript viewport's dimensions in cells so target reveal can place blocks
    /// inside the oracle's central context band.
    pub fn set_viewport(&self, width: i32, height: i32, seg: Measure) {
        self.viewport.set((
            usize::try_from(width).unwrap_or(0),
            usize::try_from(height).unwrap_or(0),
        ));
        self.measure.set(seg);
    }

    /// The transcript viewport's latest width in cells, if known.
    pub(super) fn viewport_width(&self) -> Option<(usize, Measure)> {
        let (width, _) = self.viewport.get();
        (width > 0).then_some((width, self.measure.get()))
    }

    /// Checks whether the active target's item revision changed since copy mode began; if so,
    /// clears its visual highlight while keeping the frozen payload intact.
    pub fn sync_revisions(&self, transcript: &Transcript) {
        let Some(target) = self.current() else {
            self.stale.set(false);
            return;
        };
        let is_stale = target
            .item
            .as_ref()
            .is_some_and(|item| transcript.item_revision(item) != target.revision);
        self.stale.set(is_stale);
    }

    /// Cuts the walk and puts the cursor on its last stop: the whole response, which is there (and
    /// copies nothing) when the thread has none.
    pub fn begin(&self, cutter: Cutter, doc: &Doc) {
        let walk = walk_of(cutter, doc);
        let last = walk.len().saturating_sub(1);
        self.stale.set(false);
        self.walk.set_value(walk.into());
        self.go(doc, last);
    }

    /// Ends the mode: nothing is marked.
    pub fn end(&self) {
        self.stale.set(false);
        self.walk.set_value(Rc::from([]));
        self.target.set_value(None);
    }

    /// One step of the mode. Without a cursor (the mode is off) the step is not the mode's.
    pub fn run(&self, doc: &Doc, step: Step) -> Keyed {
        let Some(at) = self.target.value() else {
            return Keyed::Pass;
        };
        let last = self.walk.with(|walk| walk.len().saturating_sub(1));
        let go = |to| {
            self.go(doc, to);
            Keyed::Taken
        };
        match step {
            Step::Up => go(at.saturating_sub(1)),
            Step::Down => go((at + 1).min(last)),
            Step::First => go(0),
            Step::Last => go(last),
            Step::Copy => match self.current() {
                Some(target) if !target.payload.is_empty() => Keyed::Copy {
                    whole: target.label == Label::Whole,
                    payload: target.payload,
                },
                // nothing to copy: the mode ends as it does when something was
                _ => {
                    self.end();
                    Keyed::Leave
                }
            },
            Step::Leave => {
                self.end();
                Keyed::Leave
            }
            Step::Page => Keyed::Pass,
        }
    }

    /// The stop under the cursor.
    pub fn current(&self) -> Option<Target> {
        let at = self.target.value()?;
        self.walk.with(|walk| walk.get(at).cloned())
    }

    /// What the cell of `item` fills: the target's mark, when the target is in it and its
    /// revision still matches the frozen copy source.
    pub fn fill_of(&self, item: &ItemKey) -> Option<Fill> {
        if self.stale.get() {
            return None;
        }
        self.current()
            .filter(|t| t.item.as_ref() == Some(item))
            .map(|t| t.fill)
    }

    /// The cursor to stop `to`, its row shown inside the oracle's context band.
    fn go(&self, doc: &Doc, to: usize) {
        self.target.set_value(Some(to));
        self.sync_revisions(doc.transcript);
        let Some(target) = self.current() else {
            return;
        };
        let Some(item) = target.item.as_ref() else {
            return;
        };
        let Some(row) = doc.plan.position(&rtwk::Key::value(item.clone())) else {
            return;
        };
        if let Fill::Block(block_idx) = target.fill
            && let (width, height) = self.viewport.get()
            && height > 0
            && width > 0
            && let Some((first_row, last_row)) =
                block_span(doc, row, block_idx, width, self.measure.get())
        {
            reveal_block(doc.list, row, first_row, last_row, height);
            return;
        }
        let tall_shown = doc
            .list
            .visible_items()
            .is_some_and(|seen| seen.first == row && seen.last == row);
        if !tall_shown {
            doc.list.ensure_index_visible(row);
        }
    }
}

/// Oracle `reveal_copy_context` for a block `(first_row..=last_row)` inside item `row`.
fn reveal_block(
    list: &ListController,
    row: usize,
    first_row: usize,
    last_row: usize,
    height: usize,
) {
    let target_height = last_row.saturating_sub(first_row) + 1;
    let margin = (height / 4)
        .max(1)
        .min(height.saturating_sub(target_height) / 2);
    let bottom_margin = (height / 4)
        .max(1)
        .min(height.saturating_sub(target_height).div_ceil(2));
    let seen = list.visible_items();
    if let Some(seen) = seen
        && seen.first == row
    {
        let rows_above = usize::try_from(seen.first_rows_above).unwrap_or(0);
        let screen_first = first_row as isize - rows_above as isize;
        let screen_last = last_row as isize - rows_above as isize;
        let inner_top = margin as isize;
        let inner_bottom = height.saturating_sub(bottom_margin + 1) as isize;
        if target_height < height && screen_first >= inner_top && screen_last <= inner_bottom {
            return;
        }
        let inset = if target_height >= height {
            height / 4
        } else if screen_first < inner_top {
            margin
        } else {
            height.saturating_sub(bottom_margin + target_height)
        };
        list.jump_to_index_rows(row, first_row.saturating_sub(inset));
        return;
    }
    let inset = if target_height >= height {
        height / 4
    } else if seen.is_some_and(|seen| row < seen.first) {
        margin
    } else {
        height.saturating_sub(bottom_margin + target_height)
    };
    list.jump_to_index_rows(row, first_row.saturating_sub(inset));
}

/// Row span `(first_row, last_row)` of top-level Markdown block `block_idx` inside `plan.rows[row]`.
fn block_span(
    doc: &Doc,
    row_idx: usize,
    block_idx: usize,
    width: usize,
    seg: Measure,
) -> Option<(usize, usize)> {
    let Row::Cell {
        at, joins, first, ..
    } = doc.plan.rows.get(row_idx)?
    else {
        return None;
    };
    let head = at.first()?;
    let (_, item) = doc
        .transcript
        .get(head.index)
        .filter(|(k, _)| **k == head.key)?;
    let (lead, source): (usize, String) = match item {
        Item::User(prompt) => {
            let sep = usize::from(!first && !joins);
            let images = if prompt.images.is_empty() {
                0
            } else {
                prompt.images.len() + 1
            };
            (sep + 1 + images, prompt.shown().text.trim_end().to_owned())
        }
        Item::Agent { text, .. } | Item::Plan { text } => (usize::from(!first), text.clone()),
        _ => return None,
    };
    let text_width = width.saturating_sub(3).max(1);
    let blocks = parse_markdown(&source);
    if block_idx >= blocks.len() {
        return None;
    }
    let mut y = lead;
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            y += 1;
        }
        let h = block_rows(seg, block, text_width);
        if i == block_idx {
            return Some((y, y + h.saturating_sub(1)));
        }
        y += h;
    }
    None
}

/// Number of rows occupied by a prompt `Row::Cell` before any trailing completion separator
/// (`Worked for ...`). Used by `PromptHeader` to tell whether a partially scrolled prompt row has
/// any of its own content still in view or only its trailing completion separator.
pub(super) fn prompt_own_rows(
    transcript: &Transcript,
    row: &Row,
    width: usize,
    seg: Measure,
) -> Option<usize> {
    let Row::Cell {
        at, joins, first, ..
    } = row
    else {
        return None;
    };
    let head = at.first()?;
    let (_, item) = transcript
        .get(head.index)
        .filter(|(k, _)| **k == head.key)?;
    let text_width = width.saturating_sub(3).max(1);
    match item {
        Item::User(prompt) => {
            let sep = usize::from(!first && !joins);
            let images = if prompt.images.is_empty() {
                0
            } else {
                prompt.images.len() + 1
            };
            let shown = prompt.shown();
            let text = shown.text.trim_end();
            let body = if text.is_empty() {
                0
            } else if prompt.elements.is_empty() {
                let blocks = parse_markdown(text);
                let mut rows = 0;
                for (i, block) in blocks.iter().enumerate() {
                    if i > 0 {
                        rows += 1;
                    }
                    rows += block_rows(seg, block, text_width);
                }
                rows.max(1)
            } else {
                measured_lines(seg, text, text_width)
            };
            // Top separator + top padding + image labels + body + bottom padding.
            Some(sep + 1 + images + body + 1)
        }
        Item::VoiceTranscript { text, .. } => {
            let sep = usize::from(!first);
            let body = measured_lines(seg, text.trim_end(), text_width);
            Some(sep + 1 + body + 1)
        }
        _ => None,
    }
}

const HEADING_MARKS: &str = "######";

fn block_rows(seg: Measure, block: &MdBlock, width: usize) -> usize {
    match block {
        MdBlock::Paragraph(inlines) => {
            let mut text = String::new();
            inline_screen(inlines, &mut text);
            measured_lines(seg, &text, width)
        }
        MdBlock::Heading { level, children } => {
            let marks = &HEADING_MARKS[..usize::from(*level).clamp(1, HEADING_MARKS.len())];
            let mut text = format!("{marks} ");
            inline_screen(children, &mut text);
            measured_lines(seg, &text, width)
        }
        MdBlock::CodeBlock(code) => measured_lines(seg, code.code.trim_end_matches('\n'), width),
        MdBlock::BlockQuote(inside) | MdBlock::Alert { children: inside, .. } => {
            let inner = width.saturating_sub(2).max(1);
            let mut total = 0;
            for (i, child) in inside.iter().enumerate() {
                if i > 0 {
                    total += 1;
                }
                total += block_rows(seg, child, inner);
            }
            total.max(1)
        }
        MdBlock::List(list) => {
            let inner = width.saturating_sub(2).max(1);
            let mut total = 0;
            for item in &list.items {
                for (i, child) in item.children.iter().enumerate() {
                    if i > 0 {
                        total += 1;
                    }
                    total += block_rows(seg, child, inner);
                }
            }
            total.max(1)
        }
        MdBlock::Table(table) => 2 + table.rows.len(),
        _ => 1,
    }
}

fn measured_lines(seg: Measure, text: &str, width: usize) -> usize {
    let width = width.max(1);
    text.split('\n')
        .map(|line| measure::rows(seg, line, width).len().max(1))
        .sum::<usize>()
        .max(1)
}

fn inline_screen(inlines: &[MdInline], out: &mut String) {
    for part in inlines {
        match part {
            MdInline::Text(text) => out.push_str(text.as_str()),
            MdInline::Code(code) => out.push_str(code),
            MdInline::Emphasis(children)
            | MdInline::Strong(children)
            | MdInline::Strikethrough(children)
            | MdInline::Link { children, .. }
            | MdInline::Image { children, .. }
            | MdInline::Reference { children, .. } => inline_screen(children, out),
            MdInline::SoftBreak | MdInline::HardBreak => out.push('\n'),
            _ => {}
        }
    }
}

/// The walk: what the rows show, oldest first, the whole latest response last.
fn walk_of(cutter: Cutter, doc: &Doc) -> Vec<Target> {
    let mut walk = Vec::new();
    let mut response = None;
    for row in &doc.plan.rows {
        let Row::Cell { at, .. } = row else { continue };
        let Some(first) = at.first() else { continue };
        let Some((key, item)) = doc
            .transcript
            .get(first.index)
            .filter(|(key, _)| **key == first.key)
        else {
            continue;
        };
        let revision = doc.transcript.item_revision(key);
        let stop = |fill, label, payload: String| Target {
            item: Some(key.clone()),
            revision,
            fill,
            label,
            payload,
        };
        match item {
            Item::User(prompt) if !prompt.text.trim().is_empty() => {
                walk.push(stop(Fill::Row, Label::User, prompt.text.replace('\r', "")));
                // typed text with elements in it is not Markdown the cell draws as blocks
                if prompt.elements.is_empty() {
                    walk.extend(
                        blocks_of(&prompt.text, cutter.strip).into_iter().map(
                            |(block, label, payload)| stop(Fill::Block(block), label, payload),
                        ),
                    );
                }
            }
            Item::Agent { text, .. } | Item::Plan { text } => {
                walk.extend(
                    blocks_of(text, cutter.strip)
                        .into_iter()
                        .map(|(block, label, payload)| stop(Fill::Block(block), label, payload)),
                );
                response = Some((key, revision, text));
            }
            _ => {}
        }
    }
    let whole = response
        .and_then(|(key, revision, text)| Some((key, revision, (cutter.whole)(text, doc.cwd)?)));
    // a thread with nothing in it still begins the mode, on a whole response that copies nothing
    if whole.is_some() || walk.is_empty() {
        walk.push(Target {
            item: whole.as_ref().map(|(key, _, _)| (*key).clone()),
            revision: whole.as_ref().and_then(|(_, revision, _)| *revision),
            fill: Fill::Row,
            label: Label::Whole,
            payload: whole.map(|(_, _, payload)| payload).unwrap_or_default(),
        });
    }
    walk
}

/// Verbatim bodies of fenced code blocks in `source`, preserving `\r\n` and trailing spaces.
fn fenced_code_bodies(source: &str) -> Vec<String> {
    let mut codes = Vec::new();
    let mut current: Option<String> = None;
    for (event, range) in Parser::new(source).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => {
                current = Some(String::new());
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(content) = &mut current {
                    if text.starts_with('\n')
                        && range.start > 0
                        && source.as_bytes()[range.start - 1] == b'\r'
                    {
                        content.push('\r');
                    }
                    content.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(content) = current.take() {
                    codes.push(content);
                }
            }
            _ => {}
        }
    }
    codes
}

/// The code blocks and quotes among the top-level blocks of `source`'s Markdown, each with its
/// index (the cell's own `Fill::Block`) and what Enter copies: the code as written (preserving
/// verbatim CRLF/raw body of fenced blocks), the quote's text without its directive lines (a quote
/// of directives only is no stop).
fn blocks_of(source: &str, strip: fn(&str) -> String) -> Vec<(usize, Label, String)> {
    let mut fenced = fenced_code_bodies(source);
    let normalize = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    parse_markdown(source)
        .into_iter()
        .enumerate()
        .filter_map(move |(index, block)| match &*block {
            MdBlock::CodeBlock(code) => {
                let want = normalize(&code.code);
                let payload =
                    if let Some(at) = fenced.iter().position(|raw| normalize(raw) == want) {
                        fenced.remove(at)
                    } else {
                        code.code.clone()
                    };
                Some((index, Label::Code, payload))
            }
            MdBlock::BlockQuote(inside) => {
                let mut text = String::new();
                plain(inside, &mut text);
                let copied: String = text.split_inclusive('\n').map(strip).collect();
                (!copied.trim().is_empty()).then_some((index, Label::Quote, copied))
            }
            _ => None,
        })
        .collect()
}

/// The text of `blocks`, a line for each paragraph (what a quote says without its marks).
///
/// Markdown to plain text is app code, by the person's decision (2026-11-30): rtwk parses the
/// blocks (`parse_markdown`, as the cell does) and gives no text of a document that is not
/// mounted, and what `/copy` puts on the clipboard is the oracle's wording of a quote.
fn plain(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match &**block {
            MdBlock::Paragraph(inlines)
            | MdBlock::Heading {
                children: inlines, ..
            } => {
                inline(inlines, out);
                out.push('\n');
            }
            MdBlock::CodeBlock(code) => out.push_str(&code.code),
            MdBlock::BlockQuote(inside)
            | MdBlock::Alert {
                children: inside, ..
            } => {
                plain(inside, out);
            }
            MdBlock::List(list) => {
                for item in &list.items {
                    plain(&item.children, out);
                }
            }
            _ => {}
        }
    }
}

fn inline(inlines: &[MdInline], out: &mut String) {
    for part in inlines {
        match part {
            MdInline::Text(text) => out.push_str(text.as_str()),
            MdInline::Code(code) => out.push_str(code),
            MdInline::Emphasis(children)
            | MdInline::Strong(children)
            | MdInline::Strikethrough(children)
            | MdInline::Link { children, .. }
            | MdInline::Image { children, .. }
            | MdInline::Reference { children, .. } => inline(children, out),
            MdInline::SoftBreak => out.push(' '),
            MdInline::HardBreak => out.push('\n'),
            _ => {}
        }
    }
}

/// Every cell of its box reversed over what the child drew (a foreground painter): the copy
/// mode's target fill, the oracle's selection style on all of the target's cells, blanks, tables
/// and padding included. A cell keeps its other attributes and colors.
#[derive(Debug)]
struct Reversed;

impl CellPainter for Reversed {
    fn paint(&self, canvas: &mut Canvas<'_>, width: i32, height: i32) {
        let (ox, oy) = (canvas.origin_x(), canvas.origin_y());
        let (cx0, cy0, cx1, cy1) = canvas.clip_bounds();
        let (x0, x1) = (ox.max(cx0), (ox + width).min(cx1));
        for ay in oy.max(cy0)..(oy + height).min(cy1) {
            for ax in x0..x1 {
                let at = (ax as usize, ay as usize);
                let id = canvas.surface().style(at.0, at.1);
                let attrs = canvas.styles().attrs_of(id);
                if attrs & Attrs::REVERSE != Attrs::NONE {
                    continue;
                }
                let pen = canvas
                    .styles_mut()
                    .pen(&Pen::new().attrs(attrs | Attrs::REVERSE));
                let style = canvas.styles_mut().compose(id, pen);
                let width = canvas.surface().width();
                canvas.surface_mut().cells_styles_mut().1[at.1 * width + at.0] = style.0;
            }
            canvas
                .surface_mut()
                .mark_dirty(ay as usize, x0 as usize, x1.max(x0) as usize);
        }
    }

    fn should_repaint(&self, _old: &dyn CellPainter) -> bool {
        false
    }
}

/// `child` with every cell of its box reversed ([`Reversed`]).
pub fn reversed(child: impl Into<rtwk::AnyWidget>) -> rtwk::AnyWidget {
    CustomPaint::new()
        .foreground_painter(Reversed)
        .child(child)
        .into()
}
