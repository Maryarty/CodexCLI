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
//! `OBJECT`) says what each means to the engine and [`crate::keymap`] says which key is the
//! action's (so the user's `tui.keymap` holds, chords too). Normal mode is a read-only field
//! (the composer builds it so: the caret, a selection and Ctrl+C still work, plain characters
//! stop being input) under a `Shortcuts` of the table's keys, sequences included (`g g`, `d i (`,
//! one second, `UnmatchedKeys::Replay`), whose `Actions` call the controller. Insert and Replace
//! are the field's input: one `EditingKeys` that only tells the engine what was typed or done
//! for `.`. The one other `EditingKeys` is for a command waiting for a key the table cannot list
//! (the character of `r` and `f`; any other key ends a waiting operator).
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

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::StatelessWidget;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextBuffer;
use rtwk::editing::TextEditingController;
use rtwk::editing::TextEditingValue;
use rtwk::editing::TextField;
use rtwk::editing::TextSelection;
use rtwk::focus::Action;
use rtwk::focus::ActionCx;
use rtwk::focus::Actions;
use rtwk::focus::AnyIntent;
use rtwk::focus::FocusScope;
use rtwk::focus::Intent;
use rtwk::focus::KeyPress;
use rtwk::focus::Shortcuts;
use rtwk::focus::UnmatchedKeys;
use rtwk::foundation::ChangeNotifier;
use rtwk::foundation::Listenable;
use rtwk::foundation::ListenableBuilder;
use rtwk::foundation::VoidCallback;
use rtwk::impl_widget;
use rtwk::layout::Expanded;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Style;
use rtwk::text::Text;

use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::*;
use codex_tui_core::keymap::fixed::ENTER;
use codex_tui_core::keymap::fixed::ESCAPE;
use codex_tui_core::keymap::fixed::SEARCH_ACCEPT;
use codex_tui_core::keymap::fixed::SEARCH_CANCEL;
use codex_tui_core::keymap::fixed::SEARCH_CANCEL_BYTE;
use codex_tui_core::keymap::fixed::SEARCH_ERASE;
use codex_tui_core::keymap::fixed::SLASH_COMPLETE;
use codex_tui_core::kit::vim::EditorAction;
use codex_tui_core::kit::vim::Find;
use codex_tui_core::kit::vim::Input;
use codex_tui_core::kit::vim::Motion;
use codex_tui_core::kit::vim::Normal;
use codex_tui_core::kit::vim::Object;
use codex_tui_core::kit::vim::Operator;
use codex_tui_core::kit::vim::OperatorKey;
use codex_tui_core::kit::vim::Register;
use codex_tui_core::kit::vim::RegisterKind;
use codex_tui_core::kit::vim::UndoHistory;
use codex_tui_core::kit::vim::Vim;
use codex_tui_core::kit::vim::VimDirection;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::kit::vim::VimPending;
use codex_tui_core::kit::vim::VimScope;
use codex_tui_core::kit::vim::VimText;
use codex_tui_core::kit::vim::matching_ranges;

use super::box_::TypingNote;
use super::draft::DraftController;
use super::edit_keys::editor_action;
use crate::keymap::c0_ctrl_h;
use crate::keymap::chords_of;
use crate::keymap::first_of_each;
use crate::keymap::fixed_names;
use crate::keymap::keymap;
use crate::keymap::names;
use crate::keymap::pressed;
use crate::keymap::pressed_fixed;
use crate::keymap::types_text;
use crate::keymap::unmodified;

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
    /// Enters or leaves shell mode; whether it changed (a draft with none says no).
    fn set_shell(&self, _on: bool) -> bool {
        false
    }
    /// Whether the draft is currently in shell mode.
    fn shell(&self) -> bool {
        false
    }
    /// Runs `f` without auto-absorbing a leading `!` into shell mode until after `f` finishes.
    fn defer_shell(&self, f: &mut dyn FnMut()) {
        f();
    }
    /// Absorbs a leading `!` into shell mode if present (returning the absorbed prefix length, 1).
    fn absorb_shell_prefix(&self) -> Option<usize> {
        None
    }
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
    /// The `/` and `?` query, the footer field's controller.
    query: TextEditingController,
    changes: ChangeNotifier,
}

/// Vim's mode and commands over `text`, kept per draft (mod.rs). Clones share it; it tells its
/// listeners when the mode, a waiting command or the search changes.
#[derive(Clone)]
pub struct VimController(Rc<Inner>);

impl PartialEq for VimController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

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

    /// An edit of the draft's own that changed something (`f` says so) is one undoable step of
    /// Vim's history, whatever it changed: the text, or only the shell mode.
    pub fn direct(&self, f: impl FnOnce() -> bool) -> bool {
        self.begin();
        let changed = f();
        self.settle(changed);
        changed
    }

    /// Text typed or pasted in Insert or Replace mode, for `.`.
    pub fn record_text(&self, text: &str) {
        self.edit(|vim, _| vim.record_text(text));
    }

    /// A paste in Replace mode overwrites what it covers, as typing does (`.` hears of it from
    /// [`record_text`](Self::record_text)).
    pub fn paste_text(&self, text: &str) {
        self.edit(|vim, host| vim.insert_pasted(host, text));
    }

    /// Characters the burst held back, typed now in Insert or Replace mode: they go in as the
    /// mode types them (Replace overwrites) and `.` hears of them.
    pub fn type_text(&self, text: &str) {
        // over a selection Replace mode inserts: what it covered is not overwritten
        if self.mode() == VimMode::Replace && self.clear_selection() {
            self.edit(|_, host| host.text.insert(text));
            return;
        }
        let was_shell = self.0.draft.shell();
        let mut cell = Some(text);
        self.0.draft.defer_shell(&mut || {
            if let Some(text) = cell.take() {
                self.edit(|vim, host| {
                    vim.type_text(host, text);
                    if !was_shell
                        && !host.draft.shell()
                        && host.text.text().starts_with('!')
                        && host.text.selection().extent_offset == 1
                    {
                        let caret = host.text.selection().extent_offset;
                        vim.absorb_prompt_prefix(caret, 1);
                        host.draft.absorb_shell_prefix();
                    }
                });
            }
        });
    }

    /// In Normal mode, rests the caret at the start of the last character or element of the draft.
    pub fn rest_at_end(&self) {
        if !self.enabled() || self.mode() != VimMode::Normal {
            return;
        }
        let text = &self.0.text;
        let len = text.text().len();
        if len == 0 {
            return;
        }
        let at = self
            .0
            .draft
            .elements()
            .into_iter()
            .find(|e| e.end == len)
            .map_or_else(|| text.buffer().character_start_before(len), |e| e.start);
        text.set_selection(TextSelection::collapsed(at));
    }

    /// A selection a typed character or a yank is about to replace (made by the pointer: the
    /// keys of Insert and Replace make none): its text goes. What `.` repeats and what Replace
    /// could put back go with it, for the edit is no command of the keys (`forget_commands`).
    /// Whether there was a selection.
    fn clear_selection(&self) -> bool {
        let selection = self.0.text.selection();
        if selection.is_collapsed() {
            return false;
        }
        self.edit(|vim, host| {
            host.text.replace(selection.start(), selection.end(), "");
            vim.forget_commands();
        });
        true
    }

    /// Escape in Insert or Replace.
    pub fn escape(&self) {
        self.edit(|vim, host| vim.escape(host));
    }

    /// The text changed under Replace mode by a pick (a completion): what it overwrote is not
    /// what Backspace restores.
    pub fn forget_recovery(&self) {
        self.0.vim.borrow_mut().forget_recovery();
    }

    /// What waits for its next key (a command, a text object, a query) is let go of: Normal
    /// mode, nothing pending, the query empty.
    pub fn cancel_pending(&self) {
        if self.is_operator_pending() {
            self.edit(|vim, host| vim.enter_normal(host));
            self.0.query.clear();
        }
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

    /// The table of what waits now: Normal's commands, a waiting operator's motions (its own
    /// doubled key first: `dd`), a text object's kinds; none while a character is waited for.
    fn waiting_for(&self) -> Vec<ActionId> {
        match self.pending() {
            VimPending::None => NORMAL.iter().map(|(id, _)| *id).collect(),
            VimPending::Operator(operator) => std::iter::once(line_key(operator))
                .chain(OPERATOR.iter().copied())
                .map(|(id, _)| id)
                .collect(),
            VimPending::TextObject { .. } => OBJECT.iter().map(|(id, _)| *id).collect(),
            VimPending::Replace | VimPending::Find { .. } => Vec::new(),
        }
    }

    /// The keys of [`waiting_for`](Self::waiting_for), each bound to its row: what `VimKeys`
    /// gives its `Shortcuts`. `/` on a draft is the search's, on an empty one the commands'
    /// ([`VimSlash`]).
    fn bindings(&self, km: &Keymap) -> Vec<(String, AnyIntent)> {
        let slash = fixed_names(SLASH_COMPLETE);
        let normal = matches!(self.pending(), VimPending::None);
        let named = self.waiting_for().into_iter().flat_map(|id| {
            let slash = (normal && id == VIM_SEARCH_FORWARD).then_some(&slash);
            names(km, id).into_iter().map(move |name| {
                let intent = if slash.is_some_and(|keys| keys.contains(&name)) {
                    AnyIntent::new(VimSlash)
                } else {
                    AnyIntent::new(VimKey(id))
                };
                (name, intent)
            })
        });
        let mut keys = first_of_each(named.collect());
        if normal {
            keys.push(("!".to_owned(), AnyIntent::new(VimBang)));
        }
        keys
    }

    /// Does the row of `id` in the table that waits now (what a key of `VimKeys` does; a debug
    /// entry sets a prompt up with it).
    pub fn run(&self, id: ActionId) {
        match self.pending() {
            VimPending::None => {
                if let Some((_, cmd)) = NORMAL.iter().find(|(row, _)| *row == id) {
                    self.command(*cmd);
                }
            }
            VimPending::Operator(operator) => {
                let rows = std::iter::once(line_key(operator)).chain(OPERATOR.iter().copied());
                match rows.into_iter().find(|(row, _)| *row == id) {
                    Some((_, Op::Key(what))) => {
                        self.edit(|vim, host| vim.input(host, Input::Operator(what)));
                    }
                    Some((_, Op::Search(direction))) => self.begin_search(direction),
                    None => {}
                }
            }
            VimPending::TextObject { .. } => {
                if let Some((_, what)) = OBJECT.iter().find(|(row, _)| *row == id) {
                    self.edit(|vim, host| vim.input(host, *what));
                }
            }
            VimPending::Replace | VimPending::Find { .. } => {}
        }
    }

    fn command(&self, cmd: Cmd) {
        match cmd {
            Cmd::Do(what) => self.edit(|vim, host| vim.input(host, Input::Normal(what))),
            Cmd::Undo => self.undo(),
            Cmd::Redo => self.redo(),
            Cmd::Search(direction) => self.begin_search(direction),
            Cmd::Repeat { reverse } => {
                self.edit(|vim, host| vim.repeat_search(host, reverse));
            }
        }
    }

    /// `!` in Normal mode on an empty draft: shell mode, typed in Insert mode.
    fn bang(&self) {
        if self.0.draft.set_shell(true) {
            self.edit(|vim, host| vim.enter_insert(host));
        }
    }

    /// `/` in Normal mode: on an empty draft it opens the commands, in Insert mode; else it is
    /// the forward search.
    fn slash(&self) {
        if self.0.text.text().is_empty() {
            self.edit(|vim, host| {
                vim.enter_insert(host);
                vim.type_text(host, "/");
            });
        } else {
            self.begin_search(VimDirection::Forward);
        }
    }

    /// The key a waiting command takes that the table cannot list, before the field and the
    /// `Shortcuts` see it: the character of `r` and `f` (Esc and any key that is no character end
    /// the command), and a key that is none of the waiting table's ends the operator or the text
    /// object (a printable key, Enter and Esc are spent on it; a submit is not).
    fn waited_key(&self, km: &Keymap, key: &KeyPress) -> bool {
        match self.pending() {
            VimPending::None => false,
            VimPending::Replace | VimPending::Find { .. } => {
                let ch = key.ch.filter(|_| types_text(key));
                self.edit(|vim, host| vim.input(host, Input::Char(ch)));
                ch.is_some() || pressed_fixed(ESCAPE, key)
            }
            VimPending::Operator(_) | VimPending::TextObject { .. } => {
                // any stroke of a row's binding is the table's (a chord's second key too)
                let listed = self.waiting_for().into_iter().any(|id| {
                    pressed(km, id, key)
                        || chords_of(km, id)
                            .iter()
                            .any(|(a, b)| a.accepts_press(key) || b.accepts_press(key))
                });
                if listed {
                    return false;
                }
                self.edit(|vim, host| vim.input(host, Input::Other));
                types_text(key) || pressed_fixed(ENTER, key) || pressed_fixed(ESCAPE, key)
            }
        }
    }

    /// Insert mode's key: the field types it or the editor's layers do it; this layer only tells
    /// the engine, which records it for `.`. Esc is Vim's.
    fn insert(&self, km: &Keymap, key: &KeyPress, submits: bool) -> bool {
        if pressed_fixed(ESCAPE, key) {
            self.escape();
            return true;
        }
        if let Some(action) = editor_action(km, key) {
            if action == EditorAction::Yank {
                self.clear_selection();
            }
            return self.edit(|vim, host| vim.insert_action(host, action));
        }
        if breaks_line(km, key, submits) {
            self.record_text("\n");
        } else if types_text(key)
            && let Some(text) = key.text()
        {
            self.record_text(text);
        }
        false
    }

    /// Replace mode's key: typing overwrites, Backspace puts back what it overwrote.
    fn replace(&self, km: &Keymap, key: &KeyPress, submits: bool) -> bool {
        if pressed_fixed(ESCAPE, key) {
            self.escape();
            return true;
        }
        // with nothing to put back (a completion replaced it) Backspace deletes, as in Insert;
        // at the start of a shell line it leaves shell mode after Replace puts back what the
        // hidden `!` had covered
        let deleting_backward = pressed(km, EDITOR_DELETE_BACKWARD, key)
            || c0_ctrl_h(key).is_some_and(|c0| pressed(km, EDITOR_DELETE_BACKWARD, &c0));
        if deleting_backward && self.0.text.selection().is_collapsed() {
            let at_start = self.0.text.selection().extent_offset == 0;
            let done = self.edit(|vim, host| {
                let hidden = host.draft.shell() && at_start;
                let put_back = vim.replace_backspace(host);
                if hidden {
                    host.draft.set_shell(false);
                    true
                } else {
                    put_back
                }
            });
            if done {
                return true;
            }
        }
        if let Some(action) = editor_action(km, key) {
            if action == EditorAction::Yank {
                self.clear_selection();
            }
            return self.edit(|vim, host| vim.insert_action(host, action));
        }
        let text = if breaks_line(km, key, submits) {
            Some("\n")
        } else if types_text(key) {
            key.text()
        } else {
            None
        };
        match text {
            Some(text) => {
                self.type_text(text);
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

/// A key of Normal mode, or of a command waiting for its next key: the row of the table that
/// waits (`VimController::waiting_for`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VimKey(pub ActionId);
impl Intent for VimKey {}

/// `/` in Normal mode (the key of `slash_complete`): the commands on an empty draft, else the
/// search.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VimSlash;
impl Intent for VimSlash {}

/// `!` in Normal mode on an empty draft (shell commands on): shell mode in Insert mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VimBang;
impl Intent for VimBang {}

/// The action of [`VimKey`]: the controller does the row. `redo` is Normal mode's only while it
/// has a step to redo.
struct Run(VimController);

impl Action<VimKey> for Run {
    fn is_enabled(&self, key: &VimKey) -> bool {
        key.0 != VIM_NORMAL_REDO || self.0.can_redo()
    }

    fn invoke(&self, key: &VimKey, _cx: &mut ActionCx<'_>) {
        self.0.run(key.0);
    }
}

/// The action of [`VimBang`].
struct Bang(VimController);

impl Action<VimBang> for Bang {
    fn is_enabled(&self, _key: &VimBang) -> bool {
        self.0.0.text.text().is_empty()
    }

    fn invoke(&self, _key: &VimBang, _cx: &mut ActionCx<'_>) {
        self.0.bang();
    }
}

/// The action of [`VimSlash`].
struct Slash(VimController);

impl Action<VimSlash> for Slash {
    fn invoke(&self, _key: &VimSlash, _cx: &mut ActionCx<'_>) {
        self.0.slash();
    }
}

/// Vim's keys over the field below, made again as the mode or a waiting command moves; the
/// composer mounts it while Vim is on (with Vim off it is the field itself, and the composer
/// makes the field read-only in Normal mode). Normal: `Shortcuts` of the waiting table's keys
/// over `Actions` over the field; Insert and Replace: one `EditingKeys` each.
#[derive(Clone)]
pub struct VimKeys {
    pub vim: VimController,
    /// The composer sends its draft: its submit key shadows the editor's `insert_newline`
    /// (Enter), which is no typing then.
    pub submits: bool,
    pub child: AnyWidget,
}

impl_widget!(stateless VimKeys);

impl StatelessWidget for VimKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let (vim, submits) = (self.vim.clone(), self.submits);
        let child = self.child.clone();
        ListenableBuilder::new(self.vim.listenable(), move |_, _| {
            let keys = vim.clone();
            let text = vim.0.text.clone();
            let km = km.clone();
            match (vim.enabled(), vim.mode()) {
                (false, _) => child.clone(),
                (true, VimMode::Insert) => {
                    EditingKeys::new(move |_, key, _| keys.insert(&km, key, submits), child.clone())
                        .controller(text)
                        .into()
                }
                (true, VimMode::Replace) => EditingKeys::new(
                    move |_, key, _| keys.replace(&km, key, submits),
                    child.clone(),
                )
                .controller(text)
                .into(),
                (true, VimMode::Normal) => {
                    let bindings = vim.bindings(&km);
                    let waited = vim.clone();
                    let field =
                        EditingKeys::new(move |_, key, _| waited.waited_key(&km, key), child.clone())
                            .controller(text);
                    let actions = Actions::new(field)
                        .action(Run(vim.clone()))
                        .action(Slash(vim.clone()))
                        .action(Bang(vim.clone()));
                    Shortcuts::new(bindings, actions)
                        .unmatched(UnmatchedKeys::Replay)
                        .debug_label("vim normal")
                        .into()
                }
            }
        })
        .into()
    }
}

/// Whether `key` breaks the line: `editor.insert_newline`, unless the composer's submit takes it
/// (Enter is both; the Composer context shadows the editor's).
fn breaks_line(km: &Keymap, key: &KeyPress, submits: bool) -> bool {
    pressed(km, EDITOR_INSERT_NEWLINE, key) && !(submits && pressed(km, COMPOSER_SUBMIT, key))
}

/// The row that stands in the footer's place while a `/` or `?` query is typed: its key, then
/// the query's own field, which takes the focus and gives it back when the query ends.
#[derive(Clone)]
pub struct VimSearchFooter {
    pub vim: VimController,
    /// The draft the query's typing is noted on (the approvals wait for it).
    pub draft: DraftController,
}

impl_widget!(stateless VimSearchFooter);

impl StatelessWidget for VimSearchFooter {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        search_row(self.vim.clone(), self.draft.clone(), 2)
    }
}

/// The row of Vim's `/` or `?` query at `indent` cells in (2 for the page footer, 0 for an inline
/// question editor).
pub(super) fn search_row(vim: VimController, draft: DraftController, indent: i32) -> AnyWidget {
    ListenableBuilder::new(vim.listenable(), move |_, _| {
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
        let field = TypingNote {
            draft: draft.clone(),
            text: vim.query().clone(),
            child: field.into(),
        };
        let mut line = Row::new();
        if indent > 0 {
            line = line.child(SizedBox::new(Some(indent), None, None));
        }
        let line = line.child(Text::line(sign)).child(Expanded::new(1, field));
        FocusScope::new(SizedBox::new(None, Some(1), Some(line.into()))).into()
    })
    .into()
}
