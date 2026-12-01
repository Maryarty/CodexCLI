//! The editor of the questions that wait (oracle `bottom_pane/async_questions`): the questions the
//! model asked while it keeps working, answered in place of the composer. One question shows at a
//! time: a progress row (`2 of 3`), the question as Markdown, its choices (a cursor list whose last
//! row, Other, is a text input of its own) or, for a question without choices, the input; the tips
//! under it. The rows each part gets are the oracle's `layout_sections` ([`layout`]), decided from
//! the measured rows ([`measure`]); the parts are composed in boxes of those heights (Flutter: a
//! `Column` of `SizedBox`es under a `LayoutBuilder`). What the user has typed and chosen is the
//! state's (the controllers of a plain-text composer for each question, so moving between questions
//! keeps each draft, its Vim state and its history walk); what the question asks is the widget's,
//! and what the user decides leaves as an [`Outcome`].

mod entries;
mod layout;
mod measure;
mod options;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::{AppBinding, Timer};
use rtwk::editing::{TextEditingController, TextSelection};
use rtwk::focus::{Focus, FocusNode, KeyEventResult, KeyPress};
use rtwk::foundation::{Listenable, Listening};
use rtwk::gestures::YieldMouse;
use rtwk::layout::{
    Alignment, BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisAlignment,
    MainAxisSize, OverflowBox, Padding, Positioned, Row, SizedBox, SizedOverflowBox, Stack,
    StackFit,
};
use rtwk::navigation::Route;
use rtwk::provider::read;
use rtwk::scroll::{NeverScrollableScrollPhysics, ScrollController, SingleChildScrollView};
use rtwk::style::{Span, Style};
use rtwk::text::{DefaultTextStyle, Text, TextWrap, segmenter_of};
use rtwk::{AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, impl_widget};

use codex_protocol::user_input::MAX_USER_INPUT_TEXT_CHARS;
use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{
    CHAT_EDIT_QUEUED_MESSAGE, CHAT_INTERRUPT_TURN, CHAT_PROMPT_STACK_BACK, CHAT_SKIP_QUESTION,
    COMPOSER_SUBMIT, LIST_ACCEPT, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP, LIST_MOVE_DOWN,
    LIST_MOVE_LEFT, LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::question_reply as reply;

pub use entries::debug_entries;

pub use options::OptionViewport;

use super::strings::{self, Strings};
use crate::app::theme::Tokens;
use crate::keymap::press::is_escape;
use crate::keymap::{only_shift, pressed, primary_label as label, unmodified};
use crate::l10n::Lang;
use crate::pages::session::composer::ComposerControllers;
use crate::pages::session::composer::box_::flush_burst;
use crate::pages::session::composer::variants::{Look, PlainComposer};
use crate::pages::session::footer::strings as footer_strings;
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::markdown;
use crate::widgets::measure::Measure;

/// The longest a choice may be (bytes): what the oracle bounds the model's suggestions to.
pub const MAX_OPTION_BYTES: usize = 512;
/// The rows the input of a freeform answer or of Other grows to.
const MAX_INPUT_ROWS: u16 = 8;
/// The cells the editor is inset: two on each side, one above and below.
const INSET_X: i32 = 2;
const INSET_Y: i32 = 1;

/// One question that waits.
#[derive(Clone, Debug, PartialEq)]
pub struct AQuestion {
    /// What the question is called to the model: the reply says which question it answers.
    pub id: String,
    /// The question, Markdown.
    pub title: String,
    /// The suggested answers; none for a question that is answered freely.
    pub options: Vec<String>,
}

/// What the editor starts with (the debug menu's states): the question on show, the choice of
/// each question and what has been typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seed {
    pub current: usize,
    /// The row each question's cursor is on, in the order of the questions; missing: the first.
    pub selected: Vec<Option<usize>>,
    pub drafts: Vec<String>,
}

/// What the editor keeps for the next time it opens (the parent holds it between closings, as the
/// oracle keeps the drafts of the questions while the editor is collapsed): the question on show
/// and, of each question by its id, the row of its cursor and what was typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub current: Option<String>,
    kept: BTreeMap<String, Slot>,
}

impl Kept {
    /// Read the draft underneath any history preview, including keys held by paste detection.
    pub fn take_answer(&mut self, id: &str) -> Option<String> {
        let Slot { c, .. } = self.take_slot(id)?;
        if c.history.searching() {
            c.history.cancel();
        }
        flush_burst(&c);
        Some(c.draft.sent_text())
    }

    pub fn discard_answer(&mut self, id: &str) {
        self.take_slot(id);
    }

    fn take_slot(&mut self, id: &str) -> Option<Slot> {
        if self.current.as_deref() == Some(id) {
            self.current = None;
        }
        self.kept.remove(id)
    }
}

/// What one question keeps while the editor is closed: the row of its cursor and the controllers
/// of its answer (the text, the draft with its Vim state, its history walk).
#[derive(Clone)]
struct Slot {
    selected: Option<usize>,
    c: ComposerControllers,
    /// How many of the chat's remembered messages this answer has copied for its recall.
    learned: Rc<Cell<usize>>,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slot")
            .field("selected", &self.selected)
            .field("text", &self.c.text.text())
            .finish()
    }
}

impl PartialEq for Slot {
    fn eq(&self, other: &Slot) -> bool {
        self.selected == other.selected && self.c.text == other.c.text
    }
}

/// The chat's own controllers: whether Vim is on and what its composer remembers (an answer is
/// edited the way the chat is, and recalls what the chat sent).
#[derive(Clone)]
pub struct Host(pub Rc<ThreadUi>);

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

impl PartialEq for Host {
    fn eq(&self, other: &Host) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the user decided; the parent applies it (a reply, a skip, a move out of the editor).
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The answer of the question `id`, as the reply text to send (`queue`: after the turn).
    Submit {
        id: String,
        reply: String,
        queue: bool,
    },
    /// The question `id` is skipped.
    Skip { id: String },
    /// A move past the first or the last question (`forward`).
    Edge { forward: bool },
    /// The chat's interrupt key.
    Interrupt,
    /// The editor is in front of the questions (it opened, a question came in while it is
    /// open): their countdown stops.
    Seen,
}

/// The editor over the questions `questions`.
#[derive(Clone, Debug, PartialEq)]
pub struct AsyncQuestions {
    pub questions: Rc<Vec<AQuestion>>,
    pub seed: Seed,
    /// Messages wait in the queue: the last question's `⇧←` leads to them.
    pub queued: bool,
    /// Only the part of the choices, over the whole area and without the surface (what the
    /// oracle's test of Other in two rows draws).
    pub options_only: bool,
    /// The pane is as tall as the editor wants (`desired_height`) instead of the whole area: the
    /// editor that stands in the composer's place.
    pub fit: bool,
    /// Where the editor leaves its drafts when it closes, and where it starts from.
    pub saved: Option<Rc<RefCell<Kept>>>,
    /// The chat's controllers (none: a debug entry, Vim off, no history).
    pub host: Option<Host>,
    pub on_outcome: Option<Handler<Outcome>>,
}

/// What one question holds while the editor is open.
struct QState {
    id: String,
    /// The row the cursor is on (the `›` mark); Other is the row after the choices.
    selected: Option<usize>,
    c: ComposerControllers,
    learned: Rc<Cell<usize>>,
}

pub struct AsyncState {
    questions: Vec<QState>,
    current: usize,
    /// The options viewport: visual-line offset, visible choices, horizontal clipping, and read lines.
    viewport: OptionViewport,
    /// Drives `SingleChildScrollView` to `viewport.offset` after layout.
    scroll: ScrollController,
    flash: Option<&'static str>,
    flash_age: u32,
    timer: Option<Timer>,
    node: FocusNode,
    keymap: Rc<Keymap>,
    saved: Option<Rc<RefCell<Kept>>>,
    /// The editor has not told the parent that it is in front of the questions.
    unseen: bool,
    /// The answer on show: what it says when its text, its mode or its search change.
    heard: Option<Listening>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Press(KeyPress),
    /// Enter in the input.
    Submitted,
    /// The answer changed (text, mode, search).
    Edited,
    /// The frame that built the input is done: it takes the keys.
    FocusInput,
    /// The frame that laid out the options is done: store the measured viewport and sync scroll.
    Layout(OptionViewport),
    /// A second of a flash passed.
    Tick,
}

/// The controllers of an answer that starts with `text`.
fn field(text: &str) -> ComposerControllers {
    let c = ComposerControllers::plain(Lang::default());
    if !text.is_empty() {
        c.text.reset(text);
        c.text.set_selection(TextSelection::collapsed(text.len()));
    }
    c
}

/// What a question's state takes over: its choice, its field and what the field has learned.
type Parts = (Option<Option<usize>>, ComposerControllers, Rc<Cell<usize>>);

fn qstate(question: &AQuestion, parts: Parts, host: Option<&Host>) -> QState {
    let (selected, c, learned) = parts;
    let q = QState {
        id: question.id.clone(),
        selected: selected.unwrap_or_else(|| (!question.options.is_empty()).then_some(0)),
        c,
        learned,
    };
    follow(&q.c, &q.learned, host);
    q
}

/// An answer is edited the way the chat is (Vim on or off) and recalls what the chat's composer
/// remembers (`copy_history_for_key`: the messages it learned since the last time).
fn follow(c: &ComposerControllers, learned: &Cell<usize>, host: Option<&Host>) {
    let Some(Host(chat)) = host else {
        return;
    };
    let on = chat.composer.vim.enabled();
    if c.vim.enabled() != on {
        c.vim.set_enabled(on);
    }
    let known = chat.composer.history.local();
    if known.len() > learned.get() {
        for entry in known.iter().skip(learned.get()) {
            c.history.record_replayed(entry.clone());
        }
        learned.set(known.len());
    }
}

impl StatefulWidget for AsyncQuestions {
    type State = AsyncState;

    fn create_state(&self) -> AsyncState {
        let saved = self.saved.as_ref().map(|saved| saved.borrow().clone());
        let questions: Vec<QState> = self
            .questions
            .iter()
            .enumerate()
            .map(
                |(at, question)| match saved.as_ref().and_then(|s| s.kept.get(&question.id)) {
                    Some(slot) => {
                        let parts = (Some(slot.selected), slot.c.clone(), slot.learned.clone());
                        qstate(question, parts, self.host.as_ref())
                    }
                    None => {
                        let text = self.seed.drafts.get(at).map_or("", String::as_str);
                        let parts = (
                            self.seed.selected.get(at).copied(),
                            field(text),
                            Rc::default(),
                        );
                        qstate(question, parts, self.host.as_ref())
                    }
                },
            )
            .collect();
        let current = saved
            .as_ref()
            .and_then(|s| s.current.as_ref())
            .and_then(|id| self.questions.iter().position(|q| q.id == *id))
            .unwrap_or(self.seed.current);
        AsyncState {
            questions,
            current: current.min(self.questions.len().saturating_sub(1)),
            viewport: OptionViewport::default(),
            scroll: ScrollController::new(),
            flash: None,
            flash_age: 0,
            timer: None,
            node: FocusNode::new(),
            keymap: Rc::new(Keymap::defaults()),
            saved: self.saved.clone(),
            unseen: true,
            heard: None,
        }
    }
}

impl_widget!(stateful eq AsyncQuestions);

/// Whether `key` types text a plain list does not read (a letter, a digit, a symbol).
fn printable(key: &KeyPress) -> bool {
    key.text().is_some() && (unmodified(key) || only_shift(key))
}

/// The list action `key` is bound to, if the keymap's list has one.
fn list_action(keymap: &Keymap, key: &KeyPress) -> Option<ActionId> {
    [
        LIST_MOVE_UP,
        LIST_MOVE_DOWN,
        LIST_PAGE_UP,
        LIST_PAGE_DOWN,
        LIST_JUMP_TOP,
        LIST_JUMP_BOTTOM,
        LIST_ACCEPT,
        LIST_CANCEL,
        LIST_MOVE_LEFT,
        LIST_MOVE_RIGHT,
    ]
    .into_iter()
    .find(|id| pressed(keymap, *id, key))
}

/// Whether the user bound the list action `id` to something else than its default (a printable
/// key keeps its meaning of typing, unless the user remapped it).
fn remapped(keymap: &Keymap, id: ActionId) -> bool {
    keymap.specs(id) != Keymap::defaults().specs(id)
}

/// The keys the input hands up before the text area reads them: the moves between questions,
/// the skip and, while Other holds the input, the arrows that move the choices.
fn input_takes(keymap: &Keymap, key: &KeyPress, other: bool) -> bool {
    pressed(keymap, CHAT_SKIP_QUESTION, key)
        || pressed(keymap, CHAT_EDIT_QUEUED_MESSAGE, key)
        || pressed(keymap, CHAT_PROMPT_STACK_BACK, key)
        || (other
            && (pressed(keymap, LIST_MOVE_UP, key) || pressed(keymap, LIST_MOVE_DOWN, key))
            && !printable(key))
}

/// The keys the editor reads on its own node: those the choices and the chat use.
fn root_takes(keymap: &Keymap, key: &KeyPress) -> bool {
    input_takes(keymap, key, true)
        || pressed(keymap, CHAT_INTERRUPT_TURN, key)
        || list_action(keymap, key).is_some()
        || printable(key)
}

impl AsyncState {
    fn question<'a>(&self, w: &'a AsyncQuestions) -> Option<&'a AQuestion> {
        w.questions.get(self.current)
    }

    fn options<'a>(&self, w: &'a AsyncQuestions) -> &'a [String] {
        self.question(w).map_or(&[], |q| q.options.as_slice())
    }

    fn selected(&self) -> Option<usize> {
        self.questions.get(self.current).and_then(|q| q.selected)
    }

    fn other_selected(&self, w: &AsyncQuestions) -> bool {
        let options = self.options(w);
        !options.is_empty() && self.selected() == Some(options.len())
    }

    fn focus_is_input(&self, w: &AsyncQuestions) -> bool {
        self.options(w).is_empty() || self.other_selected(w)
    }

    fn select(&mut self, w: &AsyncQuestions, row: usize) {
        if self.selected() != Some(row) {
            self.viewport.selected = None;
        }
        if let Some(q) = self.questions.get_mut(self.current) {
            q.selected = Some(row);
        }
        self.after_select(w);
    }

    /// What the answer on show says when it changes: its text, Vim's mode, the search, the draft's
    /// parts.
    fn heard_by(&self) -> Rc<dyn Listenable> {
        let parts: Vec<Option<Rc<dyn Listenable>>> = self
            .questions
            .get(self.current)
            .map(|q| {
                vec![
                    Some(q.c.text.listenable() as Rc<dyn Listenable>),
                    Some(Rc::new(q.c.vim.clone()) as Rc<dyn Listenable>),
                    Some(Rc::new(q.c.history.clone()) as Rc<dyn Listenable>),
                    Some(Rc::new(q.c.draft.clone()) as Rc<dyn Listenable>),
                ]
            })
            .unwrap_or_default();
        Rc::new(<dyn Listenable>::merge(parts))
    }

    /// Another answer is on show: listen to it.
    fn rehear(&mut self) {
        let now = self.heard_by();
        if let Some(heard) = &mut self.heard {
            heard.set(&now);
        }
    }

    fn after_select(&mut self, w: &AsyncQuestions) {
        if self.focus_is_input(w)
            && let Some(q) = self.questions.get(self.current)
        {
            q.c.node.request_focus();
        } else {
            self.node.request_focus();
        }
    }

    fn navigate(&mut self, w: &AsyncQuestions, forward: bool, cx: &mut Cx<'_, Self>) {
        let next = if forward {
            self.current.checked_add(1)
        } else {
            self.current.checked_sub(1)
        };
        match next.filter(|at| *at < w.questions.len()) {
            Some(at) => {
                self.leave_field();
                self.current = at;
                self.rehear();
                self.viewport = OptionViewport::default();
                self.after_select(w);
            }
            None => self.emit(w, Outcome::Edge { forward }, cx),
        }
    }

    /// Another answer takes the field: what typing ahead the paste detector holds goes into this
    /// one first (`flush_pending_input`), and its history walk and search start over when it is
    /// shown again (`restore_inline_draft`).
    fn leave_field(&self) {
        let Some(q) = self.questions.get(self.current) else {
            return;
        };
        flush_burst(&q.c);
        q.c.history.forget_walk();
        if q.c.history.searching() {
            q.c.history.cancel();
        }
    }

    fn emit(&self, w: &AsyncQuestions, outcome: Outcome, cx: &mut Cx<'_, Self>) {
        if let Some(handler) = &w.on_outcome {
            cx.emit(handler, outcome);
        }
    }

    fn flash(&mut self, text: &'static str, cx: &mut Cx<'_, Self>) {
        self.flash = Some(text);
        self.flash_age = 0;
        if self.timer.is_none()
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            self.timer =
                Some(binding.start_periodic(Duration::from_secs(1), cx.map(|(): ()| Msg::Tick)));
        }
    }

    /// The oracle's `go_next_or_submit`: the answer of the question on show leaves, unless a
    /// choice is not shown whole (it must be read before it speaks for the user) or the reply
    /// is too long.
    fn submit(&mut self, w: &AsyncQuestions, queue: bool, cx: &mut Cx<'_, Self>) {
        let s = strings::of(cx);
        let Some(question) = self.question(w) else {
            return;
        };
        let Some(state) = self.questions.get(self.current) else {
            return;
        };
        let input = self.focus_is_input(w);
        let at = state.selected.unwrap_or(0);
        if !input && !self.viewport.option_fully_seen(at) {
            self.flash(s.aq_expand, cx);
            return;
        }
        let text = if input {
            state.c.draft.sent_text()
        } else {
            question.options.get(at).cloned().unwrap_or_default()
        };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let id = question.id.clone();
        let reply = reply::render(&id, &question.title, text);
        if reply.chars().take(MAX_USER_INPUT_TEXT_CHARS + 1).count() > MAX_USER_INPUT_TEXT_CHARS {
            self.flash(s.aq_too_long, cx);
            return;
        }
        self.emit(w, Outcome::Submit { id, reply, queue }, cx);
    }

    /// Pages within an oversized selected choice, or waits for the newly selected choice to be
    /// measured before paging the list (oracle `page_content`).
    fn page_content(&mut self, w: &AsyncQuestions, key: &KeyPress) -> bool {
        if self.focus_is_input(w) {
            return false;
        }
        let down = match list_action(&self.keymap, key) {
            Some(a) if a == LIST_PAGE_UP => false,
            Some(a) if a == LIST_PAGE_DOWN => true,
            _ => return false,
        };
        if !self.options(w).is_empty() && self.viewport.selected != self.selected() {
            return true;
        }
        let Some(rows) = self.viewport.selected_page(down) else {
            return false;
        };
        self.viewport.scroll(rows);
        true
    }

    /// A key the list reads: the cursor moves, the page moves, the jumps.
    fn list_key(&mut self, w: &AsyncQuestions, key: &KeyPress, cx: &mut Cx<'_, Self>) -> bool {
        let count = self.options(w).len() + 1;
        let visible = self.viewport.visible.len().max(1);
        let Some(action) = list_action(&self.keymap, key) else {
            return false;
        };
        let current = self.selected();
        let clamp = |at: usize| at.min(count - 1);
        let next = match action {
            a if a == LIST_MOVE_UP => Some(match current {
                Some(at) if at > 0 => at - 1,
                Some(_) => count - 1,
                None => 0,
            }),
            a if a == LIST_MOVE_DOWN => Some(match current {
                Some(at) if at + 1 < count => at + 1,
                _ => 0,
            }),
            a if a == LIST_PAGE_UP => Some(clamp(current.unwrap_or(0)).saturating_sub(visible)),
            a if a == LIST_PAGE_DOWN => Some(clamp(clamp(current.unwrap_or(0)) + visible)),
            a if a == LIST_JUMP_TOP => Some(0),
            a if a == LIST_JUMP_BOTTOM => Some(count - 1),
            a if a == LIST_CANCEL => {
                // The oracle collapses the editor; the chat page owns that.
                self.emit(w, Outcome::Edge { forward: false }, cx);
                return true;
            }
            a if a == LIST_MOVE_LEFT || a == LIST_MOVE_RIGHT => return true,
            _ => None,
        };
        match next {
            Some(row) => {
                self.select(w, row);
                true
            }
            None => false,
        }
    }

    fn press(&mut self, key: &KeyPress, w: &AsyncQuestions, cx: &mut Cx<'_, Self>) {
        // A focused search or Vim edit has already had its chance to take Esc.
        // On the chat page it closes the question editor before interrupt actions.
        if w.host.is_some() && is_escape(key) {
            self.leave_field();
            self.emit(w, Outcome::Edge { forward: false }, cx);
            return;
        }
        let keymap = Rc::clone(&self.keymap);
        let input = self.focus_is_input(w);
        let options = !self.options(w).is_empty();
        if pressed(&keymap, CHAT_INTERRUPT_TURN, key) && !(input && printable(key)) {
            self.emit(w, Outcome::Interrupt, cx);
            return;
        }
        if pressed(&keymap, CHAT_SKIP_QUESTION, key) {
            if let Some(question) = self.question(w) {
                let id = question.id.clone();
                self.emit(w, Outcome::Skip { id }, cx);
            }
            return;
        }
        if pressed(&keymap, CHAT_EDIT_QUEUED_MESSAGE, key) {
            self.navigate(w, true, cx);
            return;
        }
        if pressed(&keymap, CHAT_PROMPT_STACK_BACK, key) {
            self.navigate(w, false, cx);
            return;
        }
        if self.page_content(w, key) {
            return;
        }
        if options {
            // Plain letters start Other; a list key the user remapped to a letter keeps its
            // meaning.
            let action = list_action(&keymap, key);
            let is_remapped = action.is_some_and(|id| remapped(&keymap, id));
            let up_down =
                pressed(&keymap, LIST_MOVE_UP, key) || pressed(&keymap, LIST_MOVE_DOWN, key);
            if (!printable(key) || is_remapped)
                && (!input || up_down)
                && action.is_some_and(|id| id != LIST_ACCEPT)
                && self.list_key(w, key, cx)
            {
                return;
            }
        }
        if input {
            return;
        }
        if pressed(&keymap, LIST_ACCEPT, key) {
            self.submit(w, false, cx);
        } else if printable(key) && unmodified(key) | only_shift(key) {
            let text = key.text().unwrap_or_default().to_string();
            let digit = text
                .chars()
                .next()
                .and_then(|c| c.to_digit(10))
                .and_then(|d| usize::try_from(d).ok())
                .and_then(|d| d.checked_sub(1))
                .filter(|at| *at <= self.options(w).len());
            match digit {
                Some(row) => {
                    self.select(w, row);
                    if !self.other_selected(w) {
                        self.submit(w, false, cx);
                    }
                }
                None => {
                    let other = self.options(w).len();
                    self.select(w, other);
                    if let Some(state) = self.questions.get(self.current) {
                        state.c.text.insert(&text);
                    }
                }
            }
        }
    }
}

impl AsyncState {
    fn keep_answers(&self) {
        if let Some(saved) = &self.saved {
            *saved.borrow_mut() = Kept {
                current: self.questions.get(self.current).map(|q| q.id.clone()),
                kept: self
                    .questions
                    .iter()
                    .map(|q| {
                        (
                            q.id.clone(),
                            Slot {
                                selected: q.selected,
                                c: q.c.clone(),
                                learned: q.learned.clone(),
                            },
                        )
                    })
                    .collect(),
            };
        }
    }
}

impl State for AsyncState {
    type Widget = AsyncQuestions;
    type Msg = Msg;

    fn init_state(&mut self, w: &AsyncQuestions, cx: &mut Cx<'_, Self>) {
        self.keep_answers();
        self.heard = Some(Listening::new(cx, self.heard_by(), Msg::Edited));
        let send = cx.local_sender();
        self.keymap = read::<Keymap, _>(cx);
        let keymap = Rc::clone(&self.keymap);
        let hosted = w.host.is_some();
        self.node
            .set_on_key_event(Some(Rc::new(move |_, key: KeyPress| {
                if (hosted && is_escape(&key)) || root_takes(&keymap, &key) {
                    send(Msg::Press(key));
                    KeyEventResult::Handled
                } else {
                    KeyEventResult::Ignored
                }
            })));
        if self.focus_is_input(w) {
            self.after_select(w);
        }
        // mounted inside a page, where something else may hold the focus: take it once the
        // frame has put the nodes in the tree
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::FocusInput));
        }
    }

    fn did_update_widget(
        &mut self,
        _old: &AsyncQuestions,
        w: &AsyncQuestions,
        cx: &mut Cx<'_, Self>,
    ) {
        // The parent drops a question that was answered or skipped: the state follows by id.
        let before = self.questions.get(self.current).map(|q| q.id.clone());
        let kept_before = self
            .questions
            .iter()
            .take(self.current)
            .filter(|q| w.questions.iter().any(|next_q| next_q.id == q.id))
            .count();
        let mut next = Vec::new();
        let mut arrived = false;
        for question in w.questions.iter() {
            match self.questions.iter().position(|q| q.id == question.id) {
                Some(at) => next.push(self.questions.remove(at)),
                None => {
                    arrived = true;
                    let parts = (None, field(""), Rc::default());
                    next.push(qstate(question, parts, w.host.as_ref()));
                }
            }
        }
        self.questions = next;
        let fallback = if kept_before < self.questions.len() {
            kept_before
        } else {
            0
        };
        self.current = before
            .as_deref()
            .and_then(|id| self.questions.iter().position(|q| q.id == id))
            .unwrap_or(fallback);
        for q in &self.questions {
            follow(&q.c, &q.learned, w.host.as_ref());
        }
        self.keep_answers();
        // a question that came in while the editor is open is seen at once
        if arrived {
            self.unseen = true;
        }
        // the answer on show was answered or skipped: the field that takes its place is a new
        // one and takes the focus once the frame has put it in the tree
        let now = self.questions.get(self.current).map(|q| q.id.clone());
        if before != now {
            self.viewport = OptionViewport::default();
            self.rehear();
        }
        if (arrived || before != now)
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::FocusInput));
        }
    }

    fn dispose(&mut self) {
        if let Some(heard) = &self.heard {
            heard.cancel();
        }
        self.leave_field();
        if let Some(saved) = &self.saved {
            let mut saved = saved.borrow_mut();
            saved.current = self
                .questions
                .get(self.current)
                .filter(|q| saved.kept.contains_key(&q.id))
                .map(|q| q.id.clone());
            for q in &self.questions {
                if let Some(slot) = saved.kept.get_mut(&q.id) {
                    slot.selected = q.selected;
                }
            }
        }
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
        self.scroll.dispose();
        self.node.set_on_key_event(None);
    }

    fn update(&mut self, msg: Msg, w: &AsyncQuestions, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Press(key) => self.press(&key, w, cx),
            Msg::Submitted => {
                let blank = self
                    .questions
                    .get(self.current)
                    .is_none_or(|q| q.c.draft.sent_text().trim().is_empty());
                if blank {
                    return Rebuild::No;
                }
                self.submit(w, false, cx);
            }
            Msg::Edited => {
                if let Some(heard) = &self.heard {
                    heard.handled();
                }
                // the chat's idle clock hears of what is typed here, as the oracle's pane notes
                // the activity of the composer it hands the keys to
                if let (Some(Host(chat)), Some(state)) = (&w.host, self.questions.get(self.current))
                    && let Some(at) = state.c.draft.last_keyed()
                {
                    chat.composer.draft.keyed(at);
                }
            }
            Msg::FocusInput => {
                if self.unseen {
                    self.unseen = false;
                    self.emit(w, Outcome::Seen, cx);
                }
                if self.focus_is_input(w)
                    && let Some(q) = self.questions.get(self.current)
                {
                    // While searching, the query field manages focus within this answer.
                    if !q.c.history.searching() {
                        q.c.node.request_focus();
                    }
                } else {
                    self.node.request_focus();
                }
                return Rebuild::No;
            }
            Msg::Layout(next) => {
                let changed = self.viewport != next;
                let target = i64::try_from(next.offset).unwrap_or(0);
                self.viewport = next;
                if self.scroll.has_clients() {
                    self.scroll.jump_to(target);
                }
                return if changed { Rebuild::Yes } else { Rebuild::No };
            }
            Msg::Tick => {
                self.flash_age += 1;
                if self.flash_age >= 5 {
                    self.flash = None;
                    if let Some(timer) = self.timer.take() {
                        timer.cancel();
                    }
                }
            }
        }
        if self.focus_is_input(w)
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            binding.add_post_frame_callback(cx.map(|_: Duration| Msg::FocusInput));
        }
        Rebuild::Yes
    }

    fn build(&self, w: &AsyncQuestions, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let s = strings::of(cx);
        let surface = tokens.prompt_surface(cx, false);
        let Some(question) = self.question(w) else {
            return BoxWidget::new().style(surface).into();
        };
        let state = &self.questions[self.current];
        let keymap = crate::keymap::keymap(cx);
        let send = cx.local_sender();
        let other = self.other_selected(w);
        let view = View {
            title: question.title.clone(),
            options: question.options.clone(),
            selected: state.selected,
            at: self.current,
            total: w.questions.len(),
            key: question.id.clone(),
            c: state.c.clone(),
            viewport: self.viewport.clone(),
            scroll: self.scroll.clone(),
            on_layout: cx.map(Msg::Layout),
            surface: surface.clone(),
            flash: self.flash,
            queued: w.queued,
            options_only: w.options_only,
            fit: w.fit,
            tokens: tokens.clone(),
            s,
            keymap: Rc::clone(&keymap),
            markdown: tokens.transcript_markdown(cx),
            math: markdown::math_preference(cx),
            on_submit: cx.send(Msg::Submitted),
            take: {
                let keymap = Rc::clone(&keymap);
                let (c, learned, host) = (state.c.clone(), state.learned.clone(), w.host.clone());
                Rc::new(move |key: &KeyPress| {
                    // the chat may have sent a message since: a recall starting now has it
                    follow(&c, &learned, host.as_ref());
                    // a search, a pending Vim command or a query owns the keys
                    // The focused editor also gets first chance at hosted Esc.
                    if (host.is_some() && is_escape(key)) || modal_keys(&c) {
                        return false;
                    }
                    if input_takes(&keymap, key, other) {
                        send(Msg::Press(key.clone()));
                        true
                    } else {
                        false
                    }
                })
            },
        };
        let options_only = w.options_only;
        let body: AnyWidget =
            LayoutBuilder::new(move |cx, constraints| view.layout(cx, constraints)).into();
        if options_only {
            return body;
        }
        let focus = Focus::new(
            BoxWidget::new()
                .style(surface)
                .child(Padding::new(EdgeInsets::symmetric(INSET_X, INSET_Y), body)),
        )
        .focus_node(self.node.clone());
        let editor: AnyWidget = if self.focus_is_input(w) {
            focus.into()
        } else {
            focus.autofocus().into()
        };
        let route_in_front = Route::is_current_of(cx) || Route::maybe_of(cx).is_none();
        // Expanded questions yield mouse tracking to the terminal so long URL titles remain
        // terminal-clickable, except while a modal dialog or route covers this page. Keeping
        // `YieldMouse` in a zero-sized positioned sibling lets it mount/unmount without
        // remounting `editor` (preserving focus and draft controllers across modal transitions).
        let mouse_guard: AnyWidget = if route_in_front {
            YieldMouse::new(SizedBox::shrink()).into()
        } else {
            SizedBox::shrink().into()
        };
        Stack::new()
            .fit(StackFit::Passthrough)
            .child(editor)
            .child(Positioned::new(mouse_guard).width(0).height(0))
            .into()
    }
}

/// Everything the layout needs of the question on show, owned (the closure of a `LayoutBuilder`
/// outlives the build).
struct View {
    title: String,
    options: Vec<String>,
    selected: Option<usize>,
    at: usize,
    total: usize,
    /// What keys the answer's composer.
    key: String,
    c: ComposerControllers,
    viewport: OptionViewport,
    scroll: ScrollController,
    on_layout: Handler<OptionViewport>,
    surface: Style,
    flash: Option<&'static str>,
    queued: bool,
    options_only: bool,
    fit: bool,
    tokens: Tokens,
    s: &'static Strings,
    keymap: Rc<Keymap>,
    markdown: rtwk_rich::markdown::MarkdownTheme,
    /// `tui.rendering.math`: a formula in a question or a choice is measured as it is drawn.
    math: bool,
    on_submit: Handler<()>,
    take: Rc<dyn Fn(&KeyPress) -> bool>,
}

/// Whether the answer's composer holds the keys: the history search is open, Vim types a `/`
/// query or waits for the rest of a command (`handles_key_as_editing`).
fn modal_keys(c: &ComposerControllers) -> bool {
    c.history.searching()
        || c.vim.searching().is_some()
        || !matches!(c.vim.pending(), codex_tui_core::kit::vim::VimPending::None)
}

fn rows_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

fn px(n: u16) -> i32 {
    i32::from(n)
}

impl View {
    fn has_options(&self) -> bool {
        !self.options.is_empty()
    }

    fn other_selected(&self) -> bool {
        self.has_options() && self.selected == Some(self.options.len())
    }

    fn focus_is_input(&self) -> bool {
        !self.has_options() || self.other_selected()
    }

    /// Whether a row under the text shows a history search or a Vim query.
    fn query_open(&self) -> bool {
        self.c.history.searching() || self.c.vim.searching().is_some()
    }

    /// The label Other shows while it is not the row on: what was typed, cut, else its name.
    fn other_label(&self) -> String {
        let typed = self.c.text.text();
        let typed = typed.trim();
        if self.other_selected() || typed.is_empty() {
            return self.other_placeholder().to_owned();
        }
        let bounded = &typed[..typed.floor_char_boundary(MAX_OPTION_BYTES)];
        cut_graphemes(bounded, 128)
    }

    fn other_placeholder(&self) -> &'static str {
        if self
            .options
            .iter()
            .any(|o| o.eq_ignore_ascii_case(self.s.aq_other))
        {
            self.s.aq_other_named
        } else {
            self.s.aq_other
        }
    }

    fn placeholder(&self) -> &'static str {
        if self.other_selected() {
            self.other_placeholder()
        } else {
            self.s.aq_placeholder
        }
    }

    /// The width of `› N. `, the mark and the number of a row.
    fn prefix_width(&self, seg: Measure) -> usize {
        seg.width(&format!("› {}. ", self.options.len() + 1))
    }

    fn row_prefix(&self, at: usize) -> String {
        let mark = if self.selected == Some(at) {
            '›'
        } else {
            ' '
        };
        format!("{mark} {}. ", at + 1)
    }

    /// The display width of each visual row of each choice at `width` (not Other).
    fn choice_line_widths(&self, seg: Measure, width: usize) -> Vec<Vec<usize>> {
        self.options
            .iter()
            .enumerate()
            .map(|(at, label)| {
                let prefix = self.row_prefix(at);
                let indent = seg.width(&prefix);
                if width > indent {
                    let mut lines =
                        measure::markdown_line_widths(seg, label, width - indent, self.math);
                    if lines.is_empty() {
                        lines.push(0);
                    }
                    for w in &mut lines {
                        *w += indent;
                    }
                    lines
                } else {
                    measure::line_widths(seg, &format!("{prefix}{label}"), width)
                }
            })
            .collect()
    }

    fn other_line_widths(&self, seg: Measure, width: usize) -> Vec<usize> {
        let prefix = self.row_prefix(self.options.len());
        let indent = seg.width(&prefix);
        if width > indent {
            let mut lines = measure::line_widths(seg, &self.other_label(), width - indent);
            for w in &mut lines {
                *w += indent;
            }
            lines
        } else {
            measure::line_widths(seg, &format!("{prefix}{}", self.other_label()), width)
        }
    }

    /// The rows of each choice at `width` (not Other).
    fn choice_rows(&self, seg: Measure, width: usize) -> Vec<usize> {
        self.choice_line_widths(seg, width)
            .into_iter()
            .map(|lines| lines.len())
            .collect()
    }

    fn other_rows(&self, seg: Measure, width: usize) -> usize {
        self.other_line_widths(seg, width).len()
    }

    fn other_prefix_width(&self, seg: Measure, width: u16) -> u16 {
        let full = rows_u16(self.prefix_width(seg));
        if full + 2 <= width {
            full
        } else {
            width.saturating_sub(2).min(2)
        }
    }

    fn input_rows(&self, seg: Measure, width: usize) -> u16 {
        // the flash of a refused answer takes a row under the input (`inline_input_height`)
        let flash = u16::from(self.flash.is_some() && !self.has_options());
        // the row of a history search or of the Vim query under the text
        let query = u16::from(self.query_open());
        (rows_u16(measure::rows(seg, &self.c.text.text(), width.max(1))) + query + flash)
            .clamp(1, MAX_INPUT_ROWS)
    }

    /// The rows the choices take at `width`, with the input of Other when it is the row on.
    fn options_rows(&self, seg: Measure, width: u16) -> u16 {
        if !self.has_options() {
            return 0;
        }
        let named: usize = self.choice_rows(seg, usize::from(width)).iter().sum();
        if self.other_selected() {
            let prefix = self.other_prefix_width(seg, width);
            let input = self.input_rows(seg, usize::from(width.saturating_sub(prefix).max(1)));
            rows_u16(named) + input
        } else {
            rows_u16(named + self.other_rows(seg, usize::from(width)))
        }
    }

    fn markdown_source(&self) -> String {
        self.title.clone()
    }

    fn question_rows(&self, seg: Measure, width: u16) -> u16 {
        rows_u16(measure::markdown_rows(
            seg,
            &self.markdown_source(),
            usize::from(width.max(1)),
            self.math,
        ))
    }

    fn tip(&self, keys: &str, text: &str) -> Vec<Span> {
        vec![
            Span::styled(
                keys.to_owned(),
                self.tokens.bold().attrs(rtwk::style::Attrs::DIM),
            ),
            Span::styled(self.s.key_gap, self.tokens.dim()),
            Span::styled(text.to_owned(), self.tokens.dim()),
        ]
    }

    /// The tips under the question (`footer_lines`), packed into rows `width` wide.
    fn footer(&self, seg: Measure, width: u16, option_tip: bool) -> Vec<Vec<Span>> {
        if !self.focus_is_input()
            && let Some(flash) = self.flash
        {
            return vec![vec![Span::styled(flash, self.tokens.dim())]];
        }
        let s = self.s;
        let mut tips: Vec<Vec<Span>> = Vec::new();
        let input = self.focus_is_input();
        let submit = if input { COMPOSER_SUBMIT } else { LIST_ACCEPT };
        // A chat key bound to the same stroke wins over the list's accept.
        let taken = |id: ActionId| {
            let own = self.keymap.specs(submit);
            self.keymap.specs(id).iter().any(|spec| own.contains(spec))
        };
        if let Some(key) = label(&self.keymap, submit)
            && (input || !(taken(CHAT_INTERRUPT_TURN) || taken(CHAT_EDIT_QUEUED_MESSAGE)))
        {
            tips.push(self.tip(&key, s.aq_tip_submit));
        }
        if let Some(key) = label(&self.keymap, CHAT_SKIP_QUESTION) {
            tips.push(self.tip(&key, s.aq_tip_skip));
        }
        if option_tip {
            tips.push(vec![Span::styled(
                s.aq_tip_option(self.selected.unwrap_or(0) + 1, self.options.len() + 1)
                    .to_string(),
                self.tokens.dim(),
            )]);
        }
        if let Some(key) = label(&self.keymap, CHAT_PROMPT_STACK_BACK) {
            let text = if self.at > 0 {
                s.aq_tip_prev
            } else {
                s.aq_tip_main
            };
            tips.push(self.tip(&key, text));
        }
        let next = if self.at + 1 < self.total {
            Some(s.aq_tip_next)
        } else if self.queued {
            Some(s.aq_tip_queued)
        } else {
            None
        };
        if let Some(text) = next
            && let Some(key) = label(&self.keymap, CHAT_EDIT_QUEUED_MESSAGE)
        {
            tips.push(self.tip(&key, text));
        }
        measure::pack(seg, tips, s.aq_tip_gap, usize::from(width))
    }

    fn sync_viewport(&self, child: AnyWidget, viewport: OptionViewport, sync: bool) -> AnyWidget {
        ViewportSync {
            viewport,
            sync,
            on_layout: self.on_layout.clone(),
            child,
        }
        .into()
    }

    fn layout(&self, cx: &mut Cx<'_>, constraints: rtwk::layout::BoxConstraints) -> AnyWidget {
        let seg = segmenter_of(cx);
        let width = constraints.max_width.max(0);
        let height = constraints.max_height.max(0);
        if width == 0 || height == 0 {
            let next = OptionViewport::default();
            let sync = next != self.viewport;
            return self.sync_viewport(AnyWidget::default(), next, sync);
        }
        let (w16, h16) = (
            rows_u16(usize::try_from(width).unwrap_or(0)),
            rows_u16(usize::try_from(height).unwrap_or(0)),
        );
        if self.options_only {
            let (widget, next, sync) = self.options_widget(seg, width, h16);
            return self.sync_viewport(widget, next, sync);
        }
        let facts = layout::Facts {
            has_options: self.has_options(),
            other_selected: self.other_selected(),
            several: self.total > 1,
            question_rows: self.question_rows(seg, w16),
            options_rows: self.options_rows(seg, w16),
            input_rows: self.input_rows(seg, usize::from(w16)),
            footer_rows: rows_u16(self.footer(seg, w16, false).len()),
            footer_rows_with_tip: rows_u16(self.footer(seg, w16, true).len()),
        };
        // the pane the oracle sizes to its content (`desired_height`): the question, the choices
        // or the input, the spacers, the progress row and the footer
        let h16 = if self.fit {
            let wanted = facts.question_rows
                + facts.options_rows
                + if facts.has_options {
                    0
                } else {
                    facts.input_rows.clamp(1, 8)
                }
                + layout::DESIRED_SPACERS
                + u16::from(!facts.has_options && facts.several)
                + facts.footer_rows
                + u16::from(facts.several);
            h16.min(wanted)
        } else {
            h16
        };
        let sections = layout::sections(h16, facts);
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        let blank = |rows: u16| -> AnyWidget {
            SizedBox::new(None, Some(px(rows)), None::<AnyWidget>).into()
        };
        if sections.progress > 0 {
            let text = self.s.aq_progress(self.at + 1, self.total).to_string();
            column = column.child(boxed(
                width,
                sections.progress,
                1,
                Text::new(text)
                    .style(self.tokens.dim())
                    .wrap(TextWrap::None),
            ));
        }
        if sections.spacer_before_question > 0 {
            column = column.child(blank(sections.spacer_before_question));
        }
        if sections.question > 0 {
            let md = DefaultTextStyle::new(
                self.tokens.accent(),
                markdown::source(self.markdown_source(), self.markdown.clone()),
            );
            column = column.child(boxed(width, sections.question, facts.question_rows, md));
        }
        if sections.spacer_after_question > 0 {
            column = column.child(blank(sections.spacer_after_question));
        }
        let (next_viewport, sync_viewport) = if sections.options > 0 {
            let (widget, next, sync) = self.options_widget(seg, width, sections.options);
            column = column.child(widget);
            (next, sync)
        } else if self.has_options() {
            let next = OptionViewport::default();
            let sync = next != self.viewport;
            (next, sync)
        } else {
            (self.viewport.clone(), false)
        };
        // the Vim mode stands right-aligned in the last spacer row above the footer, while the
        // input holds the focus and there is a row between them (`vim_mode_indicator_span`)
        let mode = self.focus_is_input().then(|| self.mode_label(cx)).flatten();
        let mode_in_options = sections.spacer_after_input == 0;
        if sections.spacer_after_options > 0 {
            let mode = mode
                .clone()
                .filter(|_| mode_in_options && self.other_selected());
            column = column.child(self.spacer(sections.spacer_after_options, mode));
        }
        if sections.notes > 0 {
            column = column.child(self.input_widget(sections.notes, self.placeholder()));
        }
        if sections.spacer_after_input > 0 {
            column = column.child(self.spacer(sections.spacer_after_input, mode));
        }
        if sections.footer > 0 {
            let lines = self.footer(seg, w16, sections.show_option_tip);
            let mut footer = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            let count = lines.len();
            for line in lines {
                let cut = measure::truncate(seg, line, usize::from(w16));
                footer = footer.child(Text::rich(cut).wrap(TextWrap::None));
            }
            column = column.child(boxed(width, sections.footer, rows_u16(count), footer));
        }
        self.sync_viewport(column.into(), next_viewport, sync_viewport)
    }

    /// The words of the Vim mode (`Vim: Normal`) in the colour of the chat's footer; none with
    /// Vim off.
    fn mode_label(&self, cx: &mut Cx<'_>) -> Option<Span> {
        let mode = self.c.vim.label()?;
        let table = footer_strings::of(cx);
        let (text, style) = match mode {
            "Normal" => (table.vim_normal, self.tokens.accent()),
            "Replace" => (table.vim_replace, self.tokens.info()),
            _ => (table.vim_insert, self.tokens.success()),
        };
        Some(Span::styled(text, style))
    }

    /// `rows` blank rows; the Vim mode, when there is one, ends the last of them.
    fn spacer(&self, rows: u16, mode: Option<Span>) -> AnyWidget {
        let Some(mode) = mode else {
            return SizedBox::new(None, Some(px(rows)), None::<AnyWidget>).into();
        };
        let label = Row::new()
            .main_axis_alignment(MainAxisAlignment::End)
            .child(Text::rich_line(vec![mode]).wrap(TextWrap::None));
        let whole = Column::new()
            .main_axis_size(MainAxisSize::Max)
            .main_axis_alignment(MainAxisAlignment::End)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(label);
        SizedBox::new(None, Some(px(rows)), Some(AnyWidget::from(whole))).into()
    }

    /// The input of a freeform answer or of Other, `rows` high: the text, under it the row of a
    /// history search or of the Vim query, and under that the flash of a refused answer
    /// (`render_inline_input`).
    fn input_widget(&self, rows: u16, placeholder: &'static str) -> AnyWidget {
        let flash = self.flash.filter(|_| !self.has_options());
        // the row of a search that stands: Ctrl+R's or Vim's `/` (unindented: the answer's box
        // already sits at the question's inset)
        let query: Option<AnyWidget> = self.query_open().then(|| {
            crate::pages::session::composer::footer::inline(
                self.c.history.clone(),
                self.c.vim.clone(),
                self.c.draft.clone(),
            )
        });
        let below = u16::from(query.is_some()) + u16::from(flash.is_some());
        if below == 0 || rows <= below {
            return self.input_widget_rows(rows, placeholder);
        }
        let row = |child: AnyWidget| -> AnyWidget {
            SizedBox::new(None, Some(px(1)), Some(child)).into()
        };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(self.input_widget_rows(rows - below, placeholder));
        if let Some(query) = query {
            column = column.child(row(query));
        }
        if let Some(flash) = flash {
            column = column.child(row(Text::new(flash).wrap(TextWrap::None).into()));
        }
        column.into()
    }

    fn input_widget_rows(&self, rows: u16, placeholder: &'static str) -> AnyWidget {
        let take = Rc::clone(&self.take);
        let composer = PlainComposer {
            c: self.c.clone(),
            look: Look {
                placeholder: Some(placeholder),
                unprompted: true,
                max_lines: Some(usize::from(MAX_INPUT_ROWS)),
                ..Look::default()
            },
            on_submit: Some(self.on_submit.clone()),
            on_too_long: None,
            owner: Some(Rc::new(move |_: &TextEditingController, key, _| take(key))),
        };
        SizedBox::new(
            None,
            Some(px(rows)),
            Some(AnyWidget::from(composer).with_key(self.key.clone())),
        )
        .into()
    }

    /// Renders the scrollable choices list into `rows` rows and returns the next `OptionViewport`
    /// along with whether the state or scroll position needs a post-frame sync.
    fn scrollable_options(
        &self,
        width: i32,
        rows: u16,
        selected: usize,
        line_widths: &[Vec<usize>],
        include_other: bool,
    ) -> (AnyWidget, OptionViewport, bool) {
        let w = usize::try_from(width).unwrap_or(0);
        let available = usize::from(rows);
        let mut next = self.viewport.clone();
        let (offset, bottom_padding) = next.update(w, available, selected, line_widths);
        if available == 0 {
            let sync = next != self.viewport;
            return (AnyWidget::default(), next, sync);
        }
        let count = self.options.len();
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        if bottom_padding > 0 {
            column = column.child(SizedBox::new(
                None,
                Some(i32::try_from(bottom_padding).unwrap_or(i32::MAX)),
                None::<AnyWidget>,
            ));
        }
        for (at, widths) in line_widths.iter().enumerate() {
            let height = widths.len();
            column = if at < count {
                column.child(self.choice_widget(at, height))
            } else if include_other {
                column.child(self.other_widget(height))
            } else {
                column
            };
        }
        let mut view = SingleChildScrollView::new(column)
            .controller(self.scroll.clone())
            .physics(Rc::new(NeverScrollableScrollPhysics::new()))
            .can_request_focus(false)
            .key_hints(false);
        if !self.options_only {
            view = view.style(self.surface.clone());
        }
        let target = i64::try_from(offset).unwrap_or(0);
        let current = self.scroll.try_position().ok().map(|p| p.pixels());
        let sync = next != self.viewport || current != Some(target);
        (
            SizedBox::new(Some(width), Some(px(rows)), Some(AnyWidget::from(view))).into(),
            next,
            sync,
        )
    }

    /// The choices (and Other) in the `rows` the layout gave them.
    fn options_widget(
        &self,
        seg: Measure,
        width: i32,
        rows: u16,
    ) -> (AnyWidget, OptionViewport, bool) {
        let w16 = rows_u16(usize::try_from(width).unwrap_or(0));
        let available = usize::from(rows);
        let choice_widths = self.choice_line_widths(seg, usize::from(w16));
        let count = self.options.len();
        if self.other_selected() {
            let prefix = self.other_prefix_width(seg, w16);
            let input_rows = self
                .input_rows(seg, usize::from(w16.saturating_sub(prefix).max(1)))
                .min(rows);
            let named = available - usize::from(input_rows);
            let (named_widget, next, sync) =
                self.scrollable_options(width, rows_u16(named), count, &choice_widths, false);
            let mark = if i32::from(prefix) < i32::try_from(self.prefix_width(seg)).unwrap_or(0) {
                "› ".to_owned()
            } else {
                format!("› {}. ", count + 1)
            };
            let input = Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(
                    Some(i32::from(prefix)),
                    Some(1),
                    Some(AnyWidget::from(
                        Text::new(mark)
                            .style(self.tokens.accent())
                            .wrap(TextWrap::None),
                    )),
                ))
                .child(Expanded::new(
                    1,
                    self.input_widget(input_rows, self.placeholder()),
                ));
            let mut whole = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            if named > 0 {
                whole = whole.child(named_widget);
            }
            return (
                whole
                    .child(SizedBox::new(
                        None,
                        Some(px(input_rows)),
                        Some(AnyWidget::from(input)),
                    ))
                    .into(),
                next,
                sync,
            );
        }
        let selected = self.selected.unwrap_or(0).min(count);
        let mut widths = choice_widths;
        widths.push(self.other_line_widths(seg, usize::from(w16)));
        self.scrollable_options(width, rows, selected, &widths, true)
    }

    fn row_style(&self, at: usize) -> Style {
        if self.selected == Some(at) {
            self.tokens.accent()
        } else {
            Style::new()
        }
    }

    fn choice_widget(&self, at: usize, rows: usize) -> AnyWidget {
        let prefix = Text::new(self.row_prefix(at))
            .style(self.row_style(at))
            .wrap(TextWrap::None);
        let label = markdown::source(self.options[at].clone(), self.markdown.clone());
        let row = Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(prefix)
            .child(Expanded::new(1, label));
        SizedBox::new(
            None,
            Some(i32::try_from(rows).unwrap_or(1)),
            Some(AnyWidget::from(row)),
        )
        .into()
    }

    fn other_widget(&self, rows: usize) -> AnyWidget {
        let at = self.options.len();
        let prefix = Text::new(self.row_prefix(at))
            .style(self.row_style(at))
            .wrap(TextWrap::None);
        let row = Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(prefix)
            .child(Expanded::new(1, Text::new(self.other_label())));
        SizedBox::new(
            None,
            Some(i32::try_from(rows).unwrap_or(1)),
            Some(AnyWidget::from(row)),
        )
        .into()
    }
}

/// Delivers the measured `OptionViewport` to `AsyncState` in a post-frame callback whenever layout
/// changed the viewport or the scroll offset needs syncing, keeping `LayoutBuilder` pure.
#[derive(PartialEq)]
struct ViewportSync {
    viewport: OptionViewport,
    sync: bool,
    on_layout: Handler<OptionViewport>,
    child: AnyWidget,
}

struct ViewportSyncState {
    pending: bool,
}

impl StatefulWidget for ViewportSync {
    type State = ViewportSyncState;

    fn create_state(&self) -> ViewportSyncState {
        ViewportSyncState { pending: false }
    }
}

impl State for ViewportSyncState {
    type Widget = ViewportSync;
    type Msg = ();

    fn init_state(&mut self, w: &ViewportSync, cx: &mut Cx<'_, Self>) {
        self.schedule(w, cx);
    }

    fn did_update_widget(
        &mut self,
        _old: &ViewportSync,
        w: &ViewportSync,
        cx: &mut Cx<'_, Self>,
    ) {
        self.schedule(w, cx);
    }

    fn update(&mut self, (): (), w: &ViewportSync, cx: &mut Cx<'_, Self>) -> Rebuild {
        self.pending = false;
        cx.emit(&w.on_layout, w.viewport.clone());
        Rebuild::No
    }

    fn build(&self, w: &ViewportSync, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}

impl_widget!(stateful eq ViewportSync);

impl ViewportSyncState {
    fn schedule(&mut self, w: &ViewportSync, cx: &mut Cx<'_, Self>) {
        if w.sync
            && !self.pending
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            self.pending = true;
            binding.add_post_frame_callback(cx.map(|_: Duration| ()));
        }
    }
}

/// `child` laid out at its `natural` rows and cut to the `shown` rows of its box, the top first.
fn boxed(width: i32, shown: u16, natural: u16, child: impl Into<AnyWidget>) -> AnyWidget {
    let whole = OverflowBox::new(child)
        .min_height(0)
        .max_height(px(natural.max(shown)))
        .alignment(Alignment::TOP_LEFT);
    SizedOverflowBox::new(width, px(shown), whole)
        .alignment(Alignment::TOP_LEFT)
        .into()
}

/// `text` cut to `max` graphemes with an ellipsis (`truncate_text`).
fn cut_graphemes(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_owned();
    }
    let kept: String = chars[..max.saturating_sub(3)].iter().collect();
    format!("{kept}...")
}
