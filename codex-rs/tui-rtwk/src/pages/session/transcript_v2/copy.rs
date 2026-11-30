//! Copy mode (`/copy`): a cursor walks what the thread lets the reader copy alone, marks it, and
//! Enter hands its source to whoever asks for the copy.
//!
//! The walk is the thread's visible rows, oldest first: a prompt as a whole, then the code blocks
//! and quotes of its Markdown source; an assistant message's code blocks and quotes; last, the
//! whole of the latest response (where the cursor begins). It is cut once, when the mode begins
//! ([`CopyController::begin`]), from the plan's rows and the items' *source* — never the
//! rendering — so what is copied is what the author wrote and a message replaced under the
//! cursor does not change it (the oracle freezes the revision the same way).
//!
//! The mark is not a selection decoration: it fills the target's cells, padding and blank rows
//! included, which no text range can. Each row asks [`CopyController::fill_of`] for its item and
//! gives the answer to its cell (`Place::fill`); the cells draw it ([`reversed`]). The row
//! rebuilds when [`CopyController::target`] changes, no other does.
//!
//! The mode's keys are the controller's own ([`CopyController::key`]): the composer's mode layer
//! hands them over while `Mode::Copy` is on, and turns [`Keyed::Copy`] into a `CopyJob`. Marking a
//! block inside a tall item scrolls to the item (rtwk gives the list no rect inside an item).

use std::cell::RefCell;
use std::rc::Rc;

use pulldown_cmark::{Event, Parser};
use rtwk::focus::KeyPress;
use rtwk::foundation::ValueNotifier;
use rtwk::scroll::ListController;
use rtwk::layout::BoxWidget;
use rtwk::style::{Attrs, Style};
use rtwk::text::DefaultTextStyle;


use codex_tui_core::threads::{Item, ItemKey, Transcript};

use super::plan::{Plan, Row};
use crate::keymap::meaning;
use crate::oracle_strings::transcript::{
    COPY_MODE_BLOCKQUOTE, COPY_MODE_CODE_BLOCK, COPY_MODE_WHOLE_RESPONSE,
};

/// What a cell fills for the copy target it holds: the whole row of its item, or one top-level
/// block of its Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Row,
    Block(usize),
}

/// A thing of a message the reader copies alone, as the feature that begins the mode cuts it from
/// the message's Markdown (a page does not name that feature).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Code(String),
    /// `source` without its `>` marks; `copied` the same without the directive lines.
    Quote {
        source: String,
        copied: String,
    },
}

/// What copy mode reads of a message's source: handed in by the feature that begins it.
#[derive(Clone, Copy)]
pub struct Cutter {
    pub pieces: fn(&str) -> Vec<Piece>,
    /// The visible Markdown of a response (its source and the session's directory).
    pub whole: fn(&str, &str) -> Option<String>,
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
    /// The words of the footer (`Copy <words>`), the oracle's.
    pub fn words(self) -> &'static str {
        match self {
            Label::Whole => COPY_MODE_WHOLE_RESPONSE,
            Label::User => "User message",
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

/// What the walk is cut from: the thread's rows now, and the list that shows them.
pub struct Doc<'a> {
    pub transcript: &'a Transcript,
    pub plan: &'a Plan,
    pub list: &'a ListController,
    pub cutter: Cutter,
    /// The session's directory (the response's file directives read against it).
    pub cwd: &'a str,
}

/// What a key of the mode asks of the one who owns the modes.
#[derive(Debug, PartialEq, Eq)]
pub enum Keyed {
    /// Not a key of the mode (the paging keys scroll the list).
    Pass,
    /// Taken: the cursor moved, or the key means nothing here.
    Taken,
    /// Copy `payload` and follow the transcript's tail once the copy is confirmed. The mode stays
    /// until its owner calls [`CopyController::end`].
    Copy { payload: String },
    /// The mode ended (already cleaned): back to reading.
    Leave,
}

#[derive(Clone, Copy)]
enum Step {
    Up,
    Down,
    First,
    Last,
    Copy,
    Leave,
    Page,
}

const KEYS: &[(&[&str], Step)] = &[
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
    walk: Rc<RefCell<Rc<[Target]>>>,
}

impl CopyController {
    /// Cuts the walk and puts the cursor on its last stop; false when there is nothing to copy.
    pub fn begin(&self, doc: &Doc) -> bool {
        let walk = walk_of(doc);
        let Some(last) = walk.len().checked_sub(1) else {
            return false;
        };
        *self.walk.borrow_mut() = walk.into();
        self.go(doc, last);
        true
    }

    /// Ends the mode: nothing is marked.
    pub fn end(&self) {
        *self.walk.borrow_mut() = Rc::from([]);
        self.target.set_value(None);
    }

    /// A key of the mode.
    pub fn key(&self, doc: &Doc, key: &KeyPress) -> Keyed {
        let Some(at) = self.target.value() else {
            return Keyed::Pass;
        };
        let last = self.walk.borrow().len().saturating_sub(1);
        let go = |to| {
            self.go(doc, to);
            Keyed::Taken
        };
        match meaning(KEYS, key) {
            Some(Step::Up) => go(at.saturating_sub(1)),
            Some(Step::Down) => go((at + 1).min(last)),
            Some(Step::First) => go(0),
            Some(Step::Last) => go(last),
            Some(Step::Copy) => self.copying(at),
            Some(Step::Leave) => {
                self.end();
                Keyed::Leave
            }
            Some(Step::Page) => Keyed::Pass,
            // the mode takes every key: nothing else reaches the composer under it
            None => Keyed::Taken,
        }
    }

    /// The stop under the cursor.
    pub fn current(&self) -> Option<Target> {
        let at = self.target.value()?;
        self.walk.borrow().get(at).cloned()
    }

    /// What the cell of `item` fills: the target's mark, when the target is in it.
    pub fn fill_of(&self, item: &ItemKey) -> Option<Fill> {
        self.current().filter(|t| t.item == *item).map(|t| t.fill)
    }

    fn copying(&self, at: usize) -> Keyed {
        match self.walk.borrow().get(at) {
            Some(target) => Keyed::Copy {
                payload: target.payload.clone(),
            },
            None => Keyed::Taken,
        }
    }

    /// The cursor to stop `to`, its row in view.
    fn go(&self, doc: &Doc, to: usize) {
        self.target.set_value(Some(to));
        let item = self.walk.borrow().get(to).map(|t| t.item.clone());
        let row = item.and_then(|item| {
            doc.plan
                .rows
                .iter()
                .position(|row| row.items().iter().any(|at| at.key == item))
        });
        if let Some(row) = row {
            doc.list
                .ensure_index_visible(doc.plan.rows.len().saturating_sub(row + 1));
        }
    }
}

impl Default for CopyController {
    fn default() -> Self {
        CopyController {
            target: Rc::new(ValueNotifier::new(None)),
            walk: Rc::new(RefCell::new(Rc::from([]))),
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
        match item {
            Item::User(prompt) if !prompt.text.trim().is_empty() => {
                let source = prompt.text.as_str();
                let stop = |label, payload: String| Target {
                    item: key.clone(),
                    fill: Fill::Row,
                    label,
                    payload,
                };
                walk.push(stop(Label::User, source.to_owned()));
                // typed text with elements in it is not Markdown the cell draws as blocks
                if prompt.elements.is_empty() {
                    for (_, raw, piece) in blocks_of(source, doc.cutter.pieces) {
                        walk.push(match piece {
                            Piece::Code(code) => stop(Label::Code, code),
                            Piece::Quote { .. } => stop(Label::Quote, raw.to_owned()),
                        });
                    }
                }
            }
            Item::Agent { text, .. } | Item::Plan { text } => {
                for (block, _, piece) in blocks_of(text, doc.cutter.pieces) {
                    let (label, payload) = match piece {
                        Piece::Code(code) => (Label::Code, code),
                        Piece::Quote { copied, .. } => (Label::Quote, copied),
                    };
                    walk.push(Target {
                        item: key.clone(),
                        fill: Fill::Block(block),
                        label,
                        payload,
                    });
                }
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

/// The pieces of `source` with the top-level block of the Markdown each stands in (the block's
/// index among the document's, the cell's `Fill::Block`) and the block's own source.
fn blocks_of(source: &str, pieces: fn(&str) -> Vec<Piece>) -> Vec<(usize, &str, Piece)> {
    let (mut depth, mut block, mut found) = (0usize, 0usize, Vec::new());
    for (event, range) in Parser::new(source).into_offset_iter() {
        let opens = matches!(event, Event::Start(_) | Event::Rule | Event::Html(_));
        if depth == 0 && opens {
            let raw = &source[range];
            found.extend(pieces(raw).into_iter().map(|piece| (block, raw, piece)));
            block += 1;
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    found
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
