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

use std::rc::Rc;

use rtwk::foundation::ValueNotifier;
use rtwk::layout::BoxWidget;
use rtwk::style::{Attrs, Style};
use rtwk::text::DefaultTextStyle;
use rtwk_rich::markdown::{Block, MdBlock, MdInline, parse_markdown};

use codex_tui_core::threads::{Item, ItemKey, Transcript};

use super::plan::{Plan, Row};
use crate::oracle_strings::transcript::{
    COPY_MODE_BLOCKQUOTE, COPY_MODE_CODE_BLOCK, COPY_MODE_WHOLE_RESPONSE,
};
use crate::pages::session::cells::strings::Strings;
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
    pub fn words(self, cells: &Strings) -> &'static str {
        match self {
            Label::Whole => COPY_MODE_WHOLE_RESPONSE,
            Label::User => cells.copy_user_message,
            Label::Code => COPY_MODE_CODE_BLOCK,
            Label::Quote => COPY_MODE_BLOCKQUOTE,
        }
    }
}

/// One stop of the walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub item: ItemKey,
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

/// What the walk is cut from: the thread's rows now, and where the list shows them.
pub struct Doc<'a> {
    /// What the feature that begins the mode says of a message's text.
    pub cutter: Cutter,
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
    /// Copy `payload` and follow the transcript's tail once the copy is confirmed. The mode stays
    /// until its owner calls [`CopyController::end`].
    Copy { payload: String },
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
}

impl Default for CopyController {
    fn default() -> Self {
        CopyController {
            target: Rc::new(ValueNotifier::new(None)),
            walk: Rc::new(ValueNotifier::new(Rc::from([]))),
        }
    }
}

impl CopyController {
    /// Cuts the walk and puts the cursor on its last stop; false when there is nothing to copy.
    pub fn begin(&self, doc: &Doc) -> bool {
        let walk = walk_of(doc);
        let Some(last) = walk.len().checked_sub(1) else {
            return false;
        };
        self.walk.set_value(walk.into());
        self.go(doc, last);
        true
    }

    /// Ends the mode: nothing is marked.
    pub fn end(&self) {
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
            Step::Copy => self.current().map_or(Keyed::Taken, |target| Keyed::Copy {
                payload: target.payload,
            }),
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

    /// What the cell of `item` fills: the target's mark, when the target is in it.
    pub fn fill_of(&self, item: &ItemKey) -> Option<Fill> {
        self.current().filter(|t| t.item == *item).map(|t| t.fill)
    }

    /// The cursor to stop `to`, its row shown.
    fn go(&self, doc: &Doc, to: usize) {
        self.target.set_value(Some(to));
        let row = self
            .current()
            .and_then(|target| doc.plan.position(&rtwk::Key::value(target.item)));
        if let Some(row) = row {
            doc.list.ensure_index_visible(row);
        }
    }
}

/// The walk: what the rows show, oldest first, the whole latest response last.
fn walk_of(doc: &Doc) -> Vec<Target> {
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
        let stop = |fill, label, payload: String| Target {
            item: key.clone(),
            fill,
            label,
            payload,
        };
        match item {
            Item::User(prompt) if !prompt.text.trim().is_empty() => {
                walk.push(stop(Fill::Row, Label::User, prompt.text.clone()));
                // typed text with elements in it is not Markdown the cell draws as blocks
                if prompt.elements.is_empty() {
                    walk.extend(
                        blocks_of(&prompt.text, doc.cutter.strip).map(|(block, label, payload)| {
                            stop(Fill::Block(block), label, payload)
                        }),
                    );
                }
            }
            Item::Agent { text, .. } | Item::Plan { text } => {
                walk.extend(
                    blocks_of(text, doc.cutter.strip)
                        .map(|(block, label, payload)| stop(Fill::Block(block), label, payload)),
                );
                response = Some((key, text));
            }
            _ => {}
        }
    }
    if let Some((key, text)) = response
        && let Some(payload) = (doc.cutter.whole)(text, doc.cwd)
    {
        walk.push(Target {
            item: key.clone(),
            fill: Fill::Row,
            label: Label::Whole,
            payload,
        });
    }
    walk
}

/// The code blocks and quotes among the top-level blocks of `source`'s Markdown, each with its
/// index (the cell's own `Fill::Block`) and what Enter copies: the code as written, the quote's
/// text without its directive lines (a quote of directives only is no stop).
fn blocks_of(
    source: &str,
    strip: fn(&str) -> String,
) -> impl Iterator<Item = (usize, Label, String)> {
    parse_markdown(source)
        .into_iter()
        .enumerate()
        .filter_map(move |(index, block)| match &*block {
            MdBlock::CodeBlock(code) => Some((index, Label::Code, code.code.clone())),
            MdBlock::BlockQuote(inside) => {
                let mut text = String::new();
                plain(inside, &mut text);
                let copied: String = text.split_inclusive('\n').map(strip).collect();
                (!copied.trim().is_empty()).then_some((index, Label::Quote, copied))
            }
            _ => None,
        })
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

/// `child` with every cell of its box reversed, once: the blanks, the padding rows and the glyphs
/// (a panel in the reversed style, its text taking the same style: no painter).
pub fn reversed(child: impl Into<rtwk::AnyWidget>) -> rtwk::AnyWidget {
    let reverse = Style::new().attrs(Attrs::REVERSE);
    BoxWidget::new()
        .style(reverse.clone())
        .child(DefaultTextStyle::new(reverse, child))
        .into()
}
