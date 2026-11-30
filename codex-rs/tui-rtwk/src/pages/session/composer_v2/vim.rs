//! Modal (Vim) editing of the composer: a controller over core's `kit::vim` engine and the
//! layers that give it keys (mod.rs: `VimKeys`, `VimSearchFooter`).
//!
//! In Flutter terms `VimController` is a `ChangeNotifier` that owns one concern (the mode and
//! what waits for the next key) the way a `TextEditingController` owns the value. It holds its
//! collaborators (the `text` controller, the draft as [`VimDraft`]) so that a layer or a footer
//! asks it for one thing and passes nothing else. The text it edits is the one `text` holds:
//! the engine's `VimText` is [`Host`], a view over `text` and the draft, made for one command.
//!
//! The keys are not matched here but looked up: a table of keymap actions (`NORMAL`, `OPERATOR`,
//! `OBJECT`) says what each means to the engine, [`crate::keymap`] says which key is
//! the action's (so the user's `tui.keymap` holds, chords too), and `VimKeys` mounts one
//! `EditingKeys` per mode (Normal, Insert, Replace) over the field. The layer is asked ahead of
//! the field, so a Normal key never types; Insert's own keys stay the field's and the layers'
//! outside this one, and Insert only tells the engine what was typed or done for `.`.
//!
//! Undo: every command and every Insert session is one step of the controller's own
//! `UndoHistory` (whole drafts) until the text controller has undo groups
//! (`G-new-undo-group`); the draft's own additions go in a step through
//! [`VimDraft::capture`]/[`VimDraft::restore`].
//!
//! Not here (the draft's, C1): the register itself and the elements, which [`VimDraft`] asks;
//! the footer slot (`footer.rs` mounts [`VimSearchFooter`] while [`VimController::searching`]).
//! Delta: `j`/`k` move over the logical lines (the text area has no public row motion, G65).

use std::any::Any;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::{
    EditingKeys, TextBuffer, TextEditingController, TextEditingValue, TextField, TextSelection,
};
use rtwk::focus::{FocusScope, KeyPress};
use rtwk::foundation::{ChangeNotifier, Listenable, ListenableBuilder, VoidCallback};
use rtwk::layout::{Expanded, Row, SizedBox};
use rtwk::style::Style;
use rtwk::text::Text;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::keymap::actions::*;
use codex_tui_core::keymap::fixed::{
    ENTER, ESCAPE, SEARCH_ACCEPT, SEARCH_CANCEL, SEARCH_CANCEL_BYTE, SEARCH_ERASE, SLASH_COMPLETE,
};
use codex_tui_core::keymap::{ActionId, Keymap};
use codex_tui_core::kit::vim::{
    EditorAction, Find, Input, Motion, Normal, Object, Operator, OperatorKey, Register,
    RegisterKind, UndoHistory, Vim, VimDirection, VimMode, VimPending, VimScope, VimText,
    matching_ranges,
};

use super::edit_keys::editor_action;
use crate::keymap::{chords_of, keymap, pressed, pressed_fixed, types_text, unmodified};

// ---------------------------------------------------------------- the draft --

/// What the draft keeps beside the text that Vim's commands touch: its atomic elements
/// (placeholders, images), the register (shared with the kill ring) and the editor's own
/// actions. `DraftController` implements it; the controllers are `&self` as the text one is.
pub trait VimDraft {
    /// The atomic ranges: never split by a command.
    fn elements(&self) -> Vec<Range<usize>>;
    fn register(&self) -> Register;
    /// Stores `range` (its text and the elements in it) as the register.
    fn store_register(&self, range: Range<usize>, kind: RegisterKind);
    fn set_register_kind(&self, kind: RegisterKind);
    /// The register's elements go back into the text it was pasted as, from `start`.
    fn paste_register_elements(&self, start: usize);
    /// The editor's own action (delete, kill, move); `false` when it did nothing.
    fn editor(&self, action: EditorAction) -> bool;
    /// What a history step restores besides the text (elements, shell mode).
    fn capture(&self) -> Rc<dyn Any> {
        Rc::new(())
    }
    fn restore(&self, _captured: &dyn Any) {}
}

/// The engine's text: `text` and what the draft keeps, for one command.
struct Host<'a> {
    text: &'a TextEditingController,
    draft: &'a dyn VimDraft,
}

impl VimText for Host<'_> {
    fn text(&self) -> Rc<str> {
        self.text.text()
    }

    fn cursor(&self) -> usize {
        self.text.selection().extent_offset
    }

    fn set_cursor(&mut self, pos: usize) {
        let buffer = self.text.buffer();
        let mut pos = pos.min(buffer.len());
        let whole = pos == 0
            || pos == buffer.len()
            || buffer.character_end_after(buffer.character_start_before(pos)) == pos;
        if !whole {
            pos = buffer.character_start_before(pos);
        }
        // inside an element: at its nearer end
        if let Some(e) = self
            .draft
            .elements()
            .into_iter()
            .find(|e| e.start < pos && pos < e.end)
        {
            pos = if pos - e.start <= e.end - pos {
                e.start
            } else {
                e.end
            };
        }
        self.text.set_selection(TextSelection::collapsed(pos));
    }

    fn elements(&self) -> Vec<Range<usize>> {
        self.draft.elements()
    }

    fn replace(&mut self, range: Range<usize>, with: &str) {
        let caret = self.cursor();
        let (start, end) = (range.start, range.end);
        let after = if caret < start {
            caret
        } else if caret >= end {
            caret + with.len() - (end - start)
        } else {
            start + with.len()
        };
        self.text.replace(start, end, with);
        self.text.set_selection(TextSelection::collapsed(after));
    }

    fn prev_grapheme(&self, pos: usize) -> usize {
        self.text.buffer().character_start_before(pos)
    }

    fn next_grapheme(&self, pos: usize) -> usize {
        self.text.buffer().character_end_after(pos)
    }

    fn grapheme_ends(&self, s: &str) -> Vec<usize> {
        let buffer = TextBuffer::new(s);
        let (mut ends, mut at) = (Vec::new(), 0);
        while at < buffer.len() {
            at = buffer.character_end_after(at).max(at + 1);
            ends.push(at.min(buffer.len()));
        }
        ends
    }

    fn register(&self) -> Register {
        self.draft.register()
    }

    fn store_register(&mut self, range: Range<usize>, kind: RegisterKind) {
        self.draft.store_register(range, kind);
    }

    fn set_register_kind(&mut self, kind: RegisterKind) {
        self.draft.set_register_kind(kind);
    }

    fn paste_register_elements(&mut self, start: usize) {
        self.draft.paste_register_elements(start);
    }

    fn move_vertical(&mut self, down: bool) {
        let buffer = self.text.buffer();
        let at = self.cursor();
        let line = buffer.line_of(at);
        if (down && line + 1 >= buffer.line_count()) || (!down && line == 0) {
            return;
        }
        let target = if down { line + 1 } else { line - 1 };
        let column = self
            .grapheme_ends(&buffer.text()[buffer.line_start(line)..at])
            .len();
        let (start, end) = (buffer.line_start(target), buffer.line_end(target));
        let mut to = start;
        for _ in 0..column {
            if to >= end {
                break;
            }
            to = buffer.character_end_after(to).min(end);
        }
        self.set_cursor(to);
    }

    fn editor(&mut self, action: EditorAction) -> bool {
        self.draft.editor(action)
    }
}

// ---------------------------------------------------------------- the keys --

/// What a key of Normal mode asks (`vim_normal` and `vim_search`).
#[derive(Clone, Copy)]
enum Cmd {
    Do(Normal),
    Undo,
    Redo,
    Search(VimDirection),
    Repeat { reverse: bool },
}

/// What a key of a waiting operator asks (`vim_operator`, the search keys).
#[derive(Clone, Copy)]
enum Op {
    Key(OperatorKey),
    Search(VimDirection),
}

const fn row<T>(id: ActionId, what: T) -> (ActionId, T) {
    (id, what)
}

#[rustfmt::skip]
const NORMAL: &[(ActionId, Cmd)] = &[
    row(VIM_NORMAL_ENTER_INSERT, Cmd::Do(Normal::EnterInsert)),
    row(VIM_NORMAL_APPEND_AFTER_CURSOR, Cmd::Do(Normal::AppendAfterCursor)),
    row(VIM_NORMAL_APPEND_LINE_END, Cmd::Do(Normal::AppendLineEnd)),
    row(VIM_NORMAL_INSERT_LINE_START, Cmd::Do(Normal::InsertLineStart)),
    row(VIM_NORMAL_OPEN_LINE_BELOW, Cmd::Do(Normal::OpenLineBelow)),
    row(VIM_NORMAL_OPEN_LINE_ABOVE, Cmd::Do(Normal::OpenLineAbove)),
    row(VIM_NORMAL_ENTER_REPLACE_MODE, Cmd::Do(Normal::EnterReplaceMode)),
    row(VIM_NORMAL_MOVE_LEFT, Cmd::Do(Normal::MoveLeft)),
    row(VIM_NORMAL_MOVE_RIGHT, Cmd::Do(Normal::MoveRight)),
    row(VIM_NORMAL_MOVE_UP, Cmd::Do(Normal::MoveUp)),
    row(VIM_NORMAL_MOVE_DOWN, Cmd::Do(Normal::MoveDown)),
    row(VIM_NORMAL_MOVE_WORD_FORWARD, Cmd::Do(Normal::MoveWordForward)),
    row(VIM_NORMAL_MOVE_WORD_BACKWARD, Cmd::Do(Normal::MoveWordBackward)),
    row(VIM_NORMAL_MOVE_WORD_END, Cmd::Do(Normal::MoveWordEnd)),
    row(VIM_NORMAL_MOVE_LINE_START, Cmd::Do(Normal::MoveLineStart)),
    row(VIM_NORMAL_MOVE_LINE_END, Cmd::Do(Normal::MoveLineEnd)),
    row(VIM_NORMAL_FIND_FORWARD, Cmd::Do(Normal::Find(Find::Forward))),
    row(VIM_NORMAL_FIND_BACKWARD, Cmd::Do(Normal::Find(Find::Backward))),
    row(VIM_NORMAL_TILL_FORWARD, Cmd::Do(Normal::Find(Find::TillForward))),
    row(VIM_NORMAL_TILL_BACKWARD, Cmd::Do(Normal::Find(Find::TillBackward))),
    row(VIM_NORMAL_JUMP_TOP, Cmd::Do(Normal::JumpTop)),
    row(VIM_NORMAL_JUMP_BOTTOM, Cmd::Do(Normal::JumpBottom)),
    row(VIM_NORMAL_DELETE_CHAR, Cmd::Do(Normal::DeleteChar)),
    row(VIM_NORMAL_REPLACE_CHAR, Cmd::Do(Normal::ReplaceChar)),
    row(VIM_NORMAL_REPEAT_LAST_CHANGE, Cmd::Do(Normal::RepeatLastChange)),
    row(VIM_NORMAL_SUBSTITUTE_CHAR, Cmd::Do(Normal::SubstituteChar)),
    row(VIM_NORMAL_DELETE_TO_LINE_END, Cmd::Do(Normal::DeleteToLineEnd)),
    row(VIM_NORMAL_CHANGE_TO_LINE_END, Cmd::Do(Normal::ChangeToLineEnd)),
    row(VIM_NORMAL_YANK_LINE, Cmd::Do(Normal::YankLine)),
    row(VIM_NORMAL_PASTE_AFTER, Cmd::Do(Normal::PasteAfter)),
    row(VIM_NORMAL_START_DELETE_OPERATOR, Cmd::Do(Normal::StartOperator(Operator::Delete))),
    row(VIM_NORMAL_START_YANK_OPERATOR, Cmd::Do(Normal::StartOperator(Operator::Yank))),
    row(VIM_NORMAL_START_CHANGE_OPERATOR, Cmd::Do(Normal::StartOperator(Operator::Change))),
    row(VIM_NORMAL_UNDO, Cmd::Undo),
    row(VIM_NORMAL_REDO, Cmd::Redo),
    row(VIM_SEARCH_FORWARD, Cmd::Search(VimDirection::Forward)),
    row(VIM_SEARCH_BACKWARD, Cmd::Search(VimDirection::Backward)),
    row(VIM_SEARCH_NEXT, Cmd::Repeat { reverse: false }),
    row(VIM_SEARCH_PREVIOUS, Cmd::Repeat { reverse: true }),
];

#[rustfmt::skip]
const OPERATOR: &[(ActionId, Op)] = &[
    row(VIM_OPERATOR_CANCEL, Op::Key(OperatorKey::Cancel)),
    row(VIM_OPERATOR_SELECT_INNER_TEXT_OBJECT, Op::Key(OperatorKey::VimScope(VimScope::Inner))),
    row(VIM_OPERATOR_SELECT_AROUND_TEXT_OBJECT, Op::Key(OperatorKey::VimScope(VimScope::Around))),
    row(VIM_OPERATOR_MOTION_LEFT, Op::Key(OperatorKey::Motion(Motion::Left))),
    row(VIM_OPERATOR_MOTION_RIGHT, Op::Key(OperatorKey::Motion(Motion::Right))),
    row(VIM_OPERATOR_MOTION_UP, Op::Key(OperatorKey::Motion(Motion::Up))),
    row(VIM_OPERATOR_MOTION_DOWN, Op::Key(OperatorKey::Motion(Motion::Down))),
    row(VIM_OPERATOR_MOTION_WORD_FORWARD, Op::Key(OperatorKey::Motion(Motion::WordForward))),
    row(VIM_OPERATOR_MOTION_WORD_BACKWARD, Op::Key(OperatorKey::Motion(Motion::WordBackward))),
    row(VIM_OPERATOR_MOTION_WORD_END, Op::Key(OperatorKey::Motion(Motion::WordEnd))),
    row(VIM_OPERATOR_MOTION_LINE_START, Op::Key(OperatorKey::Motion(Motion::LineStart))),
    row(VIM_OPERATOR_MOTION_LINE_END, Op::Key(OperatorKey::Motion(Motion::LineEnd))),
    row(VIM_OPERATOR_MOTION_FIND_FORWARD, Op::Key(OperatorKey::Find(Find::Forward))),
    row(VIM_OPERATOR_MOTION_FIND_BACKWARD, Op::Key(OperatorKey::Find(Find::Backward))),
    row(VIM_OPERATOR_MOTION_TILL_FORWARD, Op::Key(OperatorKey::Find(Find::TillForward))),
    row(VIM_OPERATOR_MOTION_TILL_BACKWARD, Op::Key(OperatorKey::Find(Find::TillBackward))),
    row(VIM_OPERATOR_MOTION_JUMP_TOP, Op::Key(OperatorKey::JumpTop)),
    row(VIM_OPERATOR_MOTION_JUMP_BOTTOM, Op::Key(OperatorKey::JumpBottom)),
    row(VIM_SEARCH_FORWARD, Op::Search(VimDirection::Forward)),
    row(VIM_SEARCH_BACKWARD, Op::Search(VimDirection::Backward)),
];

/// The key that doubles an operator is its own line: `dd`, `yy`, `cc`.
const fn line_key(operator: Operator) -> (ActionId, Op) {
    match operator {
        Operator::Delete => row(VIM_OPERATOR_DELETE_LINE, Op::Key(OperatorKey::Line)),
        Operator::Yank => row(VIM_OPERATOR_YANK_LINE, Op::Key(OperatorKey::Line)),
        Operator::Change => row(VIM_NORMAL_START_CHANGE_OPERATOR, Op::Key(OperatorKey::Line)),
    }
}

#[rustfmt::skip]
const OBJECT: &[(ActionId, Input)] = &[
    row(VIM_TEXT_OBJECT_CANCEL, Input::Cancel),
    row(VIM_TEXT_OBJECT_WORD, Input::Object(Object::Word)),
    row(VIM_TEXT_OBJECT_BIG_WORD, Input::Object(Object::BigWord)),
    row(VIM_TEXT_OBJECT_PARENTHESES, Input::Object(Object::Parentheses)),
    row(VIM_TEXT_OBJECT_BRACKETS, Input::Object(Object::Brackets)),
    row(VIM_TEXT_OBJECT_BRACES, Input::Object(Object::Braces)),
    row(VIM_TEXT_OBJECT_DOUBLE_QUOTE, Input::Object(Object::DoubleQuote)),
    row(VIM_TEXT_OBJECT_SINGLE_QUOTE, Input::Object(Object::SingleQuote)),
    row(VIM_TEXT_OBJECT_BACKTICK, Input::Object(Object::Backtick)),
];

/// What a key is among the rows of a table.
enum Hit<T> {
    Matched(T),
    /// The first key of a chord of some row: the next completes it.
    Held,
    Miss,
}

// ---------------------------------------------------------------- the controller --

/// A snapshot of the draft, one step of Vim's history.
#[derive(Clone)]
struct Snapshot {
    text: Rc<str>,
    selection: TextSelection,
    extra: Rc<dyn Any>,
}

struct Inner {
    text: TextEditingController,
    draft: Rc<dyn VimDraft>,
    vim: RefCell<Vim>,
    history: RefCell<UndoHistory<Snapshot>>,
    /// The first key of a chord the table has a row for, until the next key.
    held: RefCell<Option<KeyPress>>,
    /// The `/` and `?` query, the footer field's controller.
    query: TextEditingController,
    changes: ChangeNotifier,
}

/// Vim's mode and commands over `text`, kept per draft (mod.rs). Clones share it; it tells its
/// listeners when the mode, a waiting command or the search changes.
#[derive(Clone)]
pub struct VimController(Rc<Inner>);

impl Listenable for VimController {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.changes.add_listener(listener);
    }
    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.changes.remove_listener(listener);
    }
}

/// What a listener of the controller sees of it.
type Shown = (bool, VimMode, VimPending, Option<VimDirection>);

impl VimController {
    /// Vim off, over `text` and the draft's own parts.
    pub fn new(text: TextEditingController, draft: Rc<dyn VimDraft>) -> VimController {
        VimController(Rc::new(Inner {
            text,
            draft,
            vim: RefCell::new(Vim::new()),
            history: RefCell::new(UndoHistory::default()),
            held: RefCell::new(None),
            query: TextEditingController::default(),
            changes: ChangeNotifier::new(),
        }))
    }

    /// What a `ListenableBuilder` listens to: the mode, a waiting command, the search.
    pub fn listenable(&self) -> Rc<VimController> {
        Rc::new(self.clone())
    }

    /// The search query the footer edits.
    pub fn query(&self) -> &TextEditingController {
        &self.0.query
    }

    // -- what it is

    pub fn enabled(&self) -> bool {
        self.0.vim.borrow().is_enabled()
    }
    pub fn mode(&self) -> VimMode {
        self.0.vim.borrow().mode()
    }
    pub fn pending(&self) -> VimPending {
        self.0.vim.borrow().pending()
    }
    /// The direction of the query being typed.
    pub fn searching(&self) -> Option<VimDirection> {
        self.0.vim.borrow().searching()
    }
    /// The footer's word for the mode; none while Vim is off.
    pub fn label(&self) -> Option<&'static str> {
        self.0.vim.borrow().label()
    }
    /// A command, a text object or a query waits for its next key.
    pub fn is_operator_pending(&self) -> bool {
        self.0.vim.borrow().is_operator_pending()
    }
    /// Esc is the editor's: Insert or Replace, or a command waiting.
    pub fn owns_escape(&self) -> bool {
        self.0.vim.borrow().owns_escape()
    }
    /// Typing goes in as characters at the caret (Normal mode takes keys as commands).
    pub fn types_text(&self) -> bool {
        self.0.vim.borrow().types_text()
    }
    /// Redo has a step: Normal's `redo` key is the controller's only then (Ctrl+R is history
    /// search's otherwise).
    pub fn can_redo(&self) -> bool {
        self.0.history.borrow().can_redo()
    }
    /// Where the query being typed is in the text.
    pub fn matches(&self) -> Vec<Range<usize>> {
        if self.searching().is_none() {
            return Vec::new();
        }
        let host = Host {
            text: &self.0.text,
            draft: &*self.0.draft,
        };
        matching_ranges(&host, &self.0.query.text())
    }

    fn shown(&self) -> Shown {
        let vim = self.0.vim.borrow();
        (vim.is_enabled(), vim.mode(), vim.pending(), vim.searching())
    }

    // -- changes

    /// Vim on (Normal mode) or off (Insert); what was recorded and the history are forgotten.
    pub fn set_enabled(&self, on: bool) {
        self.0.vim.borrow_mut().set_enabled(on);
        self.0.history.borrow_mut().reset();
        self.0.held.borrow_mut().take();
        self.0.changes.notify_listeners();
    }

    /// The draft put in whole (a history entry, an editor's answer): a waiting command and the
    /// last change are gone.
    pub fn text_replaced(&self) {
        self.0.vim.borrow_mut().text_replaced();
        self.0.history.borrow_mut().reset();
        self.0.changes.notify_listeners();
    }

    /// A fresh draft after a submission: Insert mode, nothing recorded; the register stays.
    pub fn reset_for_new_buffer(&self) {
        self.edit(|vim, host| vim.reset_for_new_buffer(host));
        self.0.history.borrow_mut().reset();
    }

    /// Runs `f` as one undoable step of Vim's history (a draft's own edit made while Vim is on:
    /// a paste in Normal mode, a removed image); in an Insert session it joins the session.
    pub fn transaction<R>(&self, f: impl FnOnce() -> R) -> R {
        self.begin();
        let out = f();
        self.settle(true);
        out
    }

    /// Text typed or pasted in Insert or Replace mode, for `.`.
    pub fn record_text(&self, text: &str) {
        self.edit(|vim, _| vim.record_text(text));
    }

    /// Escape in Insert or Replace.
    pub fn escape(&self) {
        self.edit(|vim, host| vim.escape(host));
    }

    pub fn undo(&self) {
        let now = self.snapshot();
        let bytes = now.text.len();
        let step = self.0.history.borrow_mut().undo(now, bytes);
        self.go_to(step);
    }

    pub fn redo(&self) {
        let now = self.snapshot();
        let bytes = now.text.len();
        let step = self.0.history.borrow_mut().redo(now, bytes);
        self.go_to(step);
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.0.text.text(),
            selection: self.0.text.selection(),
            extra: self.0.draft.capture(),
        }
    }

    fn go_to(&self, step: Option<Snapshot>) {
        let Some(step) = step else { return };
        self.0
            .text
            .set_value(TextEditingValue::new(&step.text).selection(step.selection));
        self.0.draft.restore(&*step.extra);
    }

    /// A transaction of the history starts with the draft as it is, unless one is under way.
    fn begin(&self) {
        if !self.enabled() || self.0.history.borrow().has_pending() {
            return;
        }
        let snapshot = self.snapshot();
        let bytes = snapshot.text.len();
        self.0.history.borrow_mut().begin(snapshot, bytes);
    }

    /// The transaction ends when no Insert session or waiting command holds it open: a step
    /// unless the text is as it was (`always`: a direct edit is a step by itself).
    fn settle(&self, always: bool) {
        let done = {
            let vim = self.0.vim.borrow();
            vim.is_enabled() && vim.mode() == VimMode::Normal && !vim.is_operator_pending()
        };
        if done {
            let text = self.0.text.text();
            self.0
                .history
                .borrow_mut()
                .commit(|before| !always && *before.text == *text);
        }
    }

    /// One engine call on the text: a transaction, the listeners told of what it changed.
    fn edit<R>(&self, f: impl FnOnce(&mut Vim, &mut Host<'_>) -> R) -> R {
        let before = self.shown();
        self.begin();
        let mut host = Host {
            text: &self.0.text,
            draft: &*self.0.draft,
        };
        let out = f(&mut self.0.vim.borrow_mut(), &mut host);
        self.settle(false);
        if self.shown() != before {
            self.0.held.borrow_mut().take();
            self.0.changes.notify_listeners();
        }
        out
    }

    // -- search

    pub fn begin_search(&self, direction: VimDirection) {
        self.0.query.clear();
        self.edit(|vim, _| vim.begin_search(direction));
    }

    /// The query is taken: the caret goes to the match (an operator waiting acts on it).
    pub fn accept_search(&self) {
        let query = self.0.query.text();
        self.edit(|vim, host| vim.accept_search(host, &query));
        self.0.query.clear();
    }

    /// The query is dropped, and a command waiting for it.
    pub fn abort_search(&self) {
        self.edit(|vim, _| vim.abort_search());
        self.0.query.clear();
    }

    // -- keys

    /// Which of `rows` the key is: one key of the user's keymap, or the second of a chord whose
    /// first the previous key held.
    fn resolve<T: Copy>(
        &self,
        km: &Keymap,
        rows: impl Iterator<Item = (ActionId, T)> + Clone,
        key: &KeyPress,
    ) -> Hit<T> {
        if let Some(first) = self.0.held.borrow_mut().take() {
            for (id, what) in rows.clone() {
                let done = chords_of(km, id)
                    .iter()
                    .any(|(prefix, rest)| prefix.accepts_press(&first) && rest.accepts_press(key));
                if done {
                    return Hit::Matched(what);
                }
            }
        }
        for (id, what) in rows.clone() {
            if pressed(km, id, key) {
                return Hit::Matched(what);
            }
        }
        for (id, _) in rows {
            if chords_of(km, id)
                .iter()
                .any(|(prefix, _)| prefix.accepts_press(key))
            {
                *self.0.held.borrow_mut() = Some(key.clone());
                return Hit::Held;
            }
        }
        Hit::Miss
    }

    /// A printable key no command is bound to: Normal mode takes it, and types nothing.
    fn swallows(key: &KeyPress) -> bool {
        types_text(key)
    }

    /// Normal mode's key: the command, or what a waiting one takes. A key it does not take
    /// (Ctrl+C, an Esc with nothing to cancel) is the layers' outside.
    fn normal(&self, km: &Keymap, key: &KeyPress) -> bool {
        match self.pending() {
            VimPending::None => self.normal_command(km, key),
            VimPending::Operator(operator) => {
                let rows = std::iter::once(line_key(operator)).chain(OPERATOR.iter().copied());
                match self.resolve(km, rows, key) {
                    Hit::Matched(Op::Key(what)) => {
                        self.edit(|vim, host| vim.input(host, Input::Operator(what)));
                        true
                    }
                    Hit::Matched(Op::Search(direction)) => {
                        self.begin_search(direction);
                        true
                    }
                    Hit::Held => true,
                    Hit::Miss => self.ends_pending(key),
                }
            }
            VimPending::TextObject { .. } => match self.resolve(km, OBJECT.iter().copied(), key) {
                Hit::Matched(what) => {
                    self.edit(|vim, host| vim.input(host, what));
                    true
                }
                Hit::Held => true,
                Hit::Miss => self.ends_pending(key),
            },
            VimPending::Replace | VimPending::Find { .. } => {
                let ch = key.ch.filter(|_| types_text(key));
                self.edit(|vim, host| vim.input(host, Input::Char(ch)));
                ch.is_some() || pressed_fixed(ESCAPE, key)
            }
        }
    }

    fn normal_command(&self, km: &Keymap, key: &KeyPress) -> bool {
        match self.resolve(km, NORMAL.iter().copied(), key) {
            Hit::Matched(Cmd::Do(what)) => {
                self.edit(|vim, host| vim.input(host, Input::Normal(what)));
                true
            }
            Hit::Matched(Cmd::Undo) => {
                self.undo();
                true
            }
            // Ctrl+R is the history search's while there is nothing to redo
            Hit::Matched(Cmd::Redo) => {
                let redo = self.can_redo();
                if redo {
                    self.redo();
                }
                redo
            }
            Hit::Matched(Cmd::Search(direction)) => {
                let slash =
                    pressed_fixed(SLASH_COMPLETE, key) && direction == VimDirection::Forward;
                if slash && self.0.text.text().is_empty() {
                    // an empty draft: `/` opens the commands, in Insert mode
                    self.edit(|vim, host| {
                        vim.enter_insert(host);
                        vim.type_text(host, "/");
                    });
                } else {
                    self.begin_search(direction);
                }
                true
            }
            Hit::Matched(Cmd::Repeat { reverse }) => {
                self.edit(|vim, host| vim.repeat_search(host, reverse));
                true
            }
            Hit::Held => true,
            Hit::Miss => Self::swallows(key),
        }
    }

    /// A key no row of the waiting command's table is: the command ends; a printable key, Enter
    /// and Esc are taken by it (a submit is not one), the others go on.
    fn ends_pending(&self, key: &KeyPress) -> bool {
        self.edit(|vim, host| vim.input(host, Input::Other));
        Self::swallows(key) || pressed_fixed(ENTER, key) || pressed_fixed(ESCAPE, key)
    }

    /// Insert mode's key: the field types it or the editor's layers do it; this layer only tells
    /// the engine, which records it for `.`. Esc is Vim's.
    fn insert(&self, km: &Keymap, key: &KeyPress) -> bool {
        if pressed_fixed(ESCAPE, key) {
            self.escape();
            return true;
        }
        if let Some(action) = editor_action(km, key) {
            return self.edit(|vim, host| vim.insert_action(host, action));
        }
        if pressed(km, EDITOR_INSERT_NEWLINE, key) {
            self.record_text("\n");
        } else if types_text(key)
            && let Some(text) = key.text()
        {
            self.record_text(text);
        }
        false
    }

    /// Replace mode's key: typing overwrites, Backspace puts back what it overwrote.
    fn replace(&self, km: &Keymap, key: &KeyPress) -> bool {
        if pressed_fixed(ESCAPE, key) {
            self.escape();
            return true;
        }
        if pressed(km, EDITOR_DELETE_BACKWARD, key) {
            self.edit(|vim, host| {
                if !vim.replace_backspace(host) {
                    host.set_cursor(host.prev_grapheme(host.cursor()));
                }
            });
            return true;
        }
        if let Some(action) = editor_action(km, key) {
            return self.edit(|vim, host| vim.insert_action(host, action));
        }
        let text = if pressed(km, EDITOR_INSERT_NEWLINE, key) {
            Some("\n")
        } else if types_text(key) {
            key.text()
        } else {
            None
        };
        match text {
            Some(text) => {
                self.edit(|vim, host| vim.type_text(host, text));
                true
            }
            None => false,
        }
    }

    /// A key of the search query's field: Enter takes the query, Esc, Ctrl+C and Backspace on
    /// an empty query drop it. The others are the field's.
    fn search_key(&self, query: &TextEditingController, key: &KeyPress) -> bool {
        if pressed_fixed(SEARCH_ACCEPT, key) && unmodified(key) {
            self.accept_search();
        } else if pressed_fixed(SEARCH_CANCEL, key)
            || pressed_fixed(SEARCH_CANCEL_BYTE, key)
            || (pressed_fixed(SEARCH_ERASE, key) && query.text().is_empty())
        {
            self.abort_search();
        } else {
            return false;
        }
        true
    }
}

// ---------------------------------------------------------------- the layers --

/// Vim's keys over the field below: Normal's commands, Insert's record, Replace's overwrite. One
/// `EditingKeys` whose handler is the mode's; with Vim off the handler takes nothing, so the
/// field below keeps its place in the tree when Vim is switched.
#[derive(Clone)]
pub struct VimKeys {
    pub vim: VimController,
    pub child: AnyWidget,
}

impl_widget!(stateless VimKeys);

impl StatelessWidget for VimKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let vim = self.vim.clone();
        let child = self.child.clone();
        ListenableBuilder::new(self.vim.listenable(), move |_, _| {
            let keys = vim.clone();
            let km = km.clone();
            let layer = match (vim.enabled(), vim.mode()) {
                (false, _) => EditingKeys::new(|_, _, _| false, child.clone()),
                (true, VimMode::Normal) => {
                    EditingKeys::new(move |_, key, _| keys.normal(&km, key), child.clone())
                }
                (true, VimMode::Insert) => {
                    EditingKeys::new(move |_, key, _| keys.insert(&km, key), child.clone())
                }
                (true, VimMode::Replace) => {
                    EditingKeys::new(move |_, key, _| keys.replace(&km, key), child.clone())
                }
            };
            layer.controller(vim.0.text.clone()).into()
        })
        .into()
    }
}

/// The row that stands in the footer's place while a `/` or `?` query is typed: its key, then
/// the query's own field, which takes the focus and gives it back when the query ends.
#[derive(Clone)]
pub struct VimSearchFooter {
    pub vim: VimController,
}

impl_widget!(stateless VimSearchFooter);

impl StatelessWidget for VimSearchFooter {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        let vim = self.vim.clone();
        ListenableBuilder::new(self.vim.listenable(), move |_, _| {
            let Some(direction) = vim.searching() else {
                return SizedBox::shrink().into();
            };
            let sign = match direction {
                VimDirection::Forward => "/",
                VimDirection::Backward => "?",
            };
            let field = TextField::new()
                .controller(vim.query().clone())
                .style(Style::new())
                .focused_style(Style::new())
                .key_hints(false)
                .autofocus(true);
            let keys = vim.clone();
            let field = EditingKeys::new(move |query, key, _| keys.search_key(query, key), field)
                .controller(vim.query().clone());
            let line = Row::new()
                .child(SizedBox::new(Some(2), None, None))
                .child(Text::line(sign))
                .child(Expanded::new(1, field));
            FocusScope::new(SizedBox::new(None, Some(1), Some(line.into()))).into()
        })
        .into()
    }
}
