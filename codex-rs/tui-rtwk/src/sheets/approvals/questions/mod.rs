//! The editor of the questions that wait (oracle `bottom_pane/async_questions`): the questions the
//! model asked while it keeps working, answered in place of the composer. One question shows at a
//! time: a progress row (`2 of 3`), the question as Markdown, its choices (a cursor `ListView`
//! whose last row, Other, is a text input of its own) or, for a question without choices, the
//! input; the tips under it. What the user has typed and chosen is the state's (the controllers of
//! a plain-text composer for each question, so moving between questions keeps each draft, its Vim
//! state and its history walk); what the question asks is the widget's, and what the user decides
//! leaves as an [`Outcome`].

mod entries;
mod layout;
mod measure;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::{AppBinding, Timer};
use rtwk::editing::{KeyCx, TakeKey, TextEditingController, TextSelection};
use rtwk::focus::{Actions, CallbackAction, Focus, FocusNode, FocusScope, Intent, KeyPress};
use rtwk::foundation::{Listenable, Listening};
use rtwk::gestures::YieldMouse;
use rtwk::layout::{
    Alignment, BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisAlignment,
    MainAxisSize, OverflowBox, Padding, Positioned, Row, SizedBox, SizedOverflowBox, Stack,
    StackFit,
};
use rtwk::navigation::Route;
use rtwk::provider::read;
use rtwk::render::grapheme_boundaries;
use rtwk::scroll::{ListController, ListView, ScrollController, SingleChildScrollView};
use rtwk::style::{Span, Style};
use rtwk::text::{DefaultTextStyle, Text, TextWrap, segmenter_of};
use rtwk::{
    AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget,
    impl_widget,
};
use rtwk_rich::markdown::{Block, Definitions, MarkdownView};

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

use super::strings::{self, Strings};
use super::tips;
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

/// Controller holding drafts and cursor positions across open/close cycles of [`AsyncQuestions`].
/// Callers interact through its methods rather than raw interior mutability.
#[derive(Clone, Default)]
pub struct SavedAnswers(Rc<RefCell<Kept>>);

impl std::fmt::Debug for SavedAnswers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SavedAnswers").field(&*self.0.borrow()).finish()
    }
}

impl PartialEq for SavedAnswers {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl SavedAnswers {
    /// Read the draft underneath any history preview, including keys held by paste detection.
    pub fn take_answer(&self, id: &str) -> Option<String> {
        self.0.borrow_mut().take_answer(id)
    }

    /// Drops any saved draft for question `id`.
    pub fn discard_answer(&self, id: &str) {
        self.0.borrow_mut().discard_answer(id);
    }

    fn snapshot(&self) -> Kept {
        self.0.borrow().clone()
    }

    fn save_all(&self, current: Option<String>, kept: BTreeMap<String, Slot>) {
        *self.0.borrow_mut() = Kept { current, kept };
    }

    fn save_on_dispose(&self, current_id: Option<&str>, questions: &[QState]) {
        let mut saved = self.0.borrow_mut();
        saved.current = current_id
            .filter(|id| saved.kept.contains_key(*id))
            .map(str::to_owned);
        for q in questions {
            if let Some(slot) = saved.kept.get_mut(&q.id) {
                slot.selected = q.selected;
                slot.learned = q.learned;
            }
        }
    }
}

/// What the editor keeps for the next time it opens: the question on show and, of each question by
/// its id, the row of its cursor and what was typed.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    current: Option<String>,
    kept: BTreeMap<String, Slot>,
}

impl Kept {
    fn take_answer(&mut self, id: &str) -> Option<String> {
        let Slot { c, .. } = self.take_slot(id)?;
        if c.history.searching() {
            c.history.cancel();
        }
        flush_burst(&c);
        Some(c.draft.sent_text())
    }

    fn discard_answer(&mut self, id: &str) {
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
    learned: usize,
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
    pub saved: Option<SavedAnswers>,
    /// The chat's controllers (none: a debug entry, Vim off, no history).
    pub host: Option<Host>,
    pub on_outcome: Option<Handler<Outcome>>,
}

impl_widget!(stateless eq AsyncQuestions);

impl StatelessWidget for AsyncQuestions {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let props = self.clone();
        let body: AnyWidget = LayoutBuilder::new(move |_, constraints| {
            AsyncQuestionsInner {
                props: props.clone(),
                width: constraints.max_width.max(0),
                height: constraints.max_height.max(0),
            }
            .into()
        })
        .into();
        if self.options_only {
            return body;
        }
        let surface = Tokens::of(cx).prompt_surface(cx, false);
        let editor = BoxWidget::new()
            .style(surface)
            .child(Padding::new(EdgeInsets::symmetric(INSET_X, INSET_Y), body));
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

/// Prepared Markdown blocks and link definitions cached per question/choice so layout and view
/// never re-parse the same source.
#[derive(Clone, Default)]
struct ParsedMd {
    blocks: Rc<[Block]>,
    definitions: Rc<Definitions>,
}

fn parse_md(source: &str, math: bool) -> ParsedMd {
    let mut stream = markdown::stream(source, math);
    let blocks = stream.blocks().to_vec();
    let definitions = stream.definitions().clone();
    let prepared = markdown::prepared_interactive(&blocks, &definitions, None);
    ParsedMd {
        blocks: Rc::from(prepared),
        definitions: Rc::new(definitions),
    }
}

/// Transient refusal message shown in the footer or under the freeform input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flash {
    Expand,
    TooLong,
}

/// Intent raised by `EditingKeys` inside an answer input so the editor's `Actions` layer handles it.
#[derive(Clone, Debug, PartialEq)]
struct QuestionKeyIntent(KeyPress);

impl Intent for QuestionKeyIntent {}

#[derive(Clone, Debug, PartialEq)]
struct AsyncQuestionsInner {
    props: AsyncQuestions,
    width: i32,
    height: i32,
}

/// What one question holds while the editor is open.
struct QState {
    id: String,
    title: String,
    options: Vec<String>,
    title_md: ParsedMd,
    options_md: Rc<[ParsedMd]>,
    /// The row the cursor is on (the `›` mark); Other is the row after the choices.
    selected: Option<usize>,
    c: ComposerControllers,
    learned: usize,
}

impl QState {
    fn reparse(&mut self, math: bool) {
        self.title_md = parse_md(&self.title, math);
        self.options_md = self
            .options
            .iter()
            .map(|opt| parse_md(opt, math))
            .collect::<Vec<_>>()
            .into();
    }
}

struct AsyncState {
    questions: Vec<QState>,
    current: usize,
    /// `tui.rendering.math` last used to prepare `QState` Markdown caches.
    math: Option<bool>,
    /// Segmenter cached in `did_change_dependencies` for measuring in `update()`/`build()`.
    seg: Measure,
    /// Drives the choices `ListView` when Other is not selected.
    list: ListController,
    scroll: ScrollController,
    /// Drives the named choices `ListView` above Other (`stick_to_end`).
    named_list: ListController,
    named_scroll: ScrollController,
    /// Oversized-choice reading state for the current width: which choice has been laid out in
    /// view, how many consecutive top rows of it have been painted, and any un-laid-out scroll
    /// delta within it.
    seen_item: Option<usize>,
    seen_end: i32,
    pending_scroll: i32,
    flash: Option<Flash>,
    flash_age: u32,
    timer: Option<Timer>,
    node: FocusNode,
    saved: Option<SavedAnswers>,
    /// The answer on show: what it says when its text, its mode or its search change.
    heard: Option<Listening>,
    /// Listens to `list.visible_items_listenable()` to record painted rows of oversized choices.
    list_heard: Option<Listening>,
}

#[derive(Clone, Debug, PartialEq)]
enum Msg {
    Press(KeyPress),
    /// Enter in the input.
    Submitted,
    /// The answer changed (text, mode, search).
    Edited,
    /// `ListController::visible_items` updated after layout or scroll.
    VisibleChanged,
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

/// What a question's state takes over: its choice, its field and how much chat history it copied.
type Parts = (Option<Option<usize>>, ComposerControllers, usize);

fn qstate(question: &AQuestion, parts: Parts, host: Option<&Host>, math: Option<bool>) -> QState {
    let (selected, c, mut learned) = parts;
    follow(&c, &mut learned, host);
    let (title_md, options_md) = match math {
        Some(math) => (
            parse_md(&question.title, math),
            question
                .options
                .iter()
                .map(|opt| parse_md(opt, math))
                .collect::<Vec<_>>()
                .into(),
        ),
        None => (ParsedMd::default(), Rc::from([])),
    };
    QState {
        id: question.id.clone(),
        title: question.title.clone(),
        options: question.options.clone(),
        title_md,
        options_md,
        selected: selected.unwrap_or_else(|| (!question.options.is_empty()).then_some(0)),
        c,
        learned,
    }
}

/// An answer is edited the way the chat is (Vim on or off) and recalls what the chat's composer
/// remembers (`copy_history_for_key`: the messages it learned since the last time).
fn follow(c: &ComposerControllers, learned: &mut usize, host: Option<&Host>) {
    let Some(Host(chat)) = host else {
        return;
    };
    let on = chat.composer.vim.enabled();
    if c.vim.enabled() != on {
        c.vim.set_enabled(on);
    }
    let known = chat.composer.history.local();
    if known.len() > *learned {
        for entry in known.iter().skip(*learned) {
            c.history.record_replayed(entry.clone());
        }
        *learned = known.len();
    }
}

/// Idempotent sync from inside an editing key hook (where `&mut usize` is not held): `record_replayed`
/// deduplicates entries already present.
fn sync_host(c: &ComposerControllers, learned: usize, host: Option<&Host>) {
    let Some(Host(chat)) = host else {
        return;
    };
    let on = chat.composer.vim.enabled();
    if c.vim.enabled() != on {
        c.vim.set_enabled(on);
    }
    let known = chat.composer.history.local();
    if known.len() > learned {
        for entry in known.iter().skip(learned) {
            c.history.record_replayed(entry.clone());
        }
    }
}

impl StatefulWidget for AsyncQuestionsInner {
    type State = AsyncState;

    fn create_state(&self) -> AsyncState {
        let w = &self.props;
        let saved = w.saved.as_ref().map(SavedAnswers::snapshot);
        let questions: Vec<QState> = w
            .questions
            .iter()
            .enumerate()
            .map(
                |(at, question)| match saved.as_ref().and_then(|s| s.kept.get(&question.id)) {
                    Some(slot) => {
                        let parts = (Some(slot.selected), slot.c.clone(), slot.learned);
                        qstate(question, parts, w.host.as_ref(), None)
                    }
                    None => {
                        let text = w.seed.drafts.get(at).map_or("", String::as_str);
                        let parts = (w.seed.selected.get(at).copied(), field(text), 0);
                        qstate(question, parts, w.host.as_ref(), None)
                    }
                },
            )
            .collect();
        let current = saved
            .as_ref()
            .and_then(|s| s.current.as_ref())
            .and_then(|id| w.questions.iter().position(|q| q.id == *id))
            .unwrap_or(w.seed.current);
        AsyncState {
            questions,
            current: current.min(w.questions.len().saturating_sub(1)),
            math: None,
            seg: Measure::default(),
            list: ListController::new(),
            scroll: ScrollController::new(),
            named_list: ListController::new(),
            named_scroll: ScrollController::with(0, true),
            seen_item: None,
            seen_end: 0,
            pending_scroll: 0,
            flash: None,
            flash_age: 0,
            timer: None,
            node: FocusNode::new(),
            saved: w.saved.clone(),
            heard: None,
            list_heard: None,
        }
    }
}

impl_widget!(stateful eq AsyncQuestionsInner);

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

fn choice_prefix(mark: char, at: usize) -> String {
    format!("{mark} {}. ", at + 1)
}

fn px(n: u16) -> i32 {
    i32::from(n)
}

impl AsyncState {
    fn question<'a>(&self, w: &'a AsyncQuestionsInner) -> Option<&'a AQuestion> {
        w.props.questions.get(self.current)
    }

    fn options<'a>(&self, w: &'a AsyncQuestionsInner) -> &'a [String] {
        self.question(w).map_or(&[], |q| q.options.as_slice())
    }

    fn selected(&self) -> Option<usize> {
        self.questions.get(self.current).and_then(|q| q.selected)
    }

    fn other_selected(&self, w: &AsyncQuestionsInner) -> bool {
        let options = self.options(w);
        !options.is_empty() && self.selected() == Some(options.len())
    }

    fn focus_is_input(&self, w: &AsyncQuestionsInner) -> bool {
        self.options(w).is_empty() || self.other_selected(w)
    }

    fn reset_seen(&mut self) {
        self.seen_item = None;
        self.seen_end = 0;
        self.pending_scroll = 0;
    }

    /// Whether `index` is completely visible vertically in the current `ListView` window.
    fn is_completely_visible(&self, index: usize) -> bool {
        self.list.visible_items().is_some_and(|seen| {
            seen.contains(index)
                && (index > seen.first || seen.first_rows_above == 0)
                && (index < seen.last || seen.last_rows_below == 0)
        })
    }

    /// Records the currently visible rows of the selected choice from `ListController`.
    fn record_visible(&mut self, w: &AsyncQuestionsInner) {
        if self.focus_is_input(w) {
            return;
        }
        let Some(at) = self.selected() else {
            return;
        };
        let Some(seen) = self.list.visible_items() else {
            return;
        };
        if !seen.contains(at) {
            return;
        }
        let viewport = self
            .scroll
            .try_position()
            .ok()
            .map_or(0, |p| i32::try_from(p.viewport_dimension()).unwrap_or(0));
        if viewport <= 0 {
            return;
        }
        if self.seen_item != Some(at) {
            self.seen_item = Some(at);
            self.seen_end = 0;
        }
        if seen.first == at && seen.last == at {
            let start = seen.first_rows_above.max(0);
            let end = start.saturating_add(viewport);
            if start <= self.seen_end {
                self.seen_end = self.seen_end.max(end);
            }
        } else if seen.first == at && seen.last > at {
            // Tail of an oversized choice is at the top of the viewport, reaching its end.
            let start = seen.first_rows_above.max(0);
            if start <= self.seen_end {
                self.seen_end = i32::MAX;
            }
        } else if (at > seen.first || seen.first_rows_above == 0)
            && (at < seen.last || seen.last_rows_below == 0)
        {
            self.seen_end = i32::MAX;
        }
    }

    fn choice_fits_horizontally(
        &self,
        seg: Measure,
        w: &AsyncQuestionsInner,
        at: usize,
        width: usize,
    ) -> bool {
        let Some(q) = self.questions.get(self.current) else {
            return false;
        };
        let Some(option_md) = q.options_md.get(at) else {
            return false;
        };
        let prefix = self.row_prefix(at);
        let indent = seg.width(&prefix);
        if width > indent {
            indent + measure::blocks_max_width(seg, &option_md.blocks, width - indent) <= width
        } else {
            let label = w
                .props
                .questions
                .get(self.current)
                .and_then(|q| q.options.get(at))
                .map_or("", String::as_str);
            measure::max_line_width(seg, &format!("{prefix}{label}"), width) <= width
        }
    }

    /// Whether choice `at` has been painted whole without horizontal clipping (either all at once
    /// in the viewport, or every consecutive row of an oversized selected choice).
    fn option_fully_seen(&self, seg: Measure, w: &AsyncQuestionsInner, at: usize) -> bool {
        let width = usize::try_from(w.width.max(0)).unwrap_or(0);
        if width == 0 {
            return false;
        }
        let Some(seen) = self.list.visible_items() else {
            return false;
        };
        if !self.choice_fits_horizontally(seg, w, at, width) {
            return false;
        }
        if seen.contains(at)
            && (at > seen.first || seen.first_rows_above == 0)
            && (at < seen.last || seen.last_rows_below == 0)
        {
            return true;
        }
        if self.seen_item == Some(at) && seen.contains(at) {
            if self.seen_end == i32::MAX {
                return true;
            }
            if seen.first == at && seen.last == at {
                let viewport = self
                    .scroll
                    .try_position()
                    .ok()
                    .map_or(0, |p| i32::try_from(p.viewport_dimension()).unwrap_or(0));
                let total = seen
                    .first_rows_above
                    .max(0)
                    .saturating_add(viewport)
                    .saturating_add(seen.last_rows_below.max(0));
                return total > 0 && self.seen_end >= total;
            }
        }
        false
    }

    fn select(&mut self, w: &AsyncQuestionsInner, row: usize) {
        if self.selected() != Some(row) {
            if self.is_completely_visible(row) {
                self.seen_item = Some(row);
                self.seen_end = i32::MAX;
                self.pending_scroll = 0;
            } else {
                self.reset_seen();
            }
        }
        if let Some(q) = self.questions.get_mut(self.current) {
            q.selected = Some(row);
        }
        if !self.other_selected(w) {
            self.list.ensure_index_visible(row);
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

    fn after_select(&mut self, w: &AsyncQuestionsInner) {
        if self.focus_is_input(w) {
            self.node.set_can_request_focus(false);
            if let Some(q) = self.questions.get(self.current)
                && !q.c.history.searching()
            {
                q.c.node.request_focus();
            }
        } else {
            self.node.set_can_request_focus(true);
            self.node.request_focus();
        }
    }

    fn navigate(&mut self, w: &AsyncQuestionsInner, forward: bool, cx: &mut Cx<'_, Self>) {
        let next = if forward {
            self.current.checked_add(1)
        } else {
            self.current.checked_sub(1)
        };
        match next.filter(|at| *at < w.props.questions.len()) {
            Some(at) => {
                self.leave_field();
                self.current = at;
                self.rehear();
                self.reset_seen();
                if !self.focus_is_input(w)
                    && let Some(row) = self.selected()
                {
                    self.list.ensure_index_visible(row);
                }
                self.after_select(w);
            }
            None if !cx.key_repeat().is_repeat() => self.emit(w, Outcome::Edge { forward }, cx),
            None => {}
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

    fn emit(&self, w: &AsyncQuestionsInner, outcome: Outcome, cx: &mut Cx<'_, Self>) {
        if let Some(handler) = &w.props.on_outcome {
            cx.emit(handler, outcome);
        }
    }

    fn flash(&mut self, flash: Flash, cx: &mut Cx<'_, Self>) {
        self.flash = Some(flash);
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
    fn submit(&mut self, w: &AsyncQuestionsInner, queue: bool, cx: &mut Cx<'_, Self>) {
        let Some(question) = self.question(w) else {
            return;
        };
        let Some(state) = self.questions.get(self.current) else {
            return;
        };
        let input = self.focus_is_input(w);
        let at = state.selected.unwrap_or(0);
        if !input && !self.option_fully_seen(self.seg, w, at) {
            self.flash(Flash::Expand, cx);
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
            self.flash(Flash::TooLong, cx);
            return;
        }
        self.emit(w, Outcome::Submit { id, reply, queue }, cx);
    }

    /// Pages within an oversized selected choice, or waits for the newly selected choice to be
    /// measured before paging the list (oracle `page_content`).
    fn page_content(&mut self, w: &AsyncQuestionsInner, keymap: &Keymap, key: &KeyPress) -> bool {
        if self.focus_is_input(w) {
            return false;
        }
        let down = match list_action(keymap, key) {
            Some(a) if a == LIST_PAGE_UP => false,
            Some(a) if a == LIST_PAGE_DOWN => true,
            _ => return false,
        };
        let Some(at) = self.selected() else {
            return false;
        };
        if !self.options(w).is_empty() && self.seen_item != Some(at) {
            return true;
        }
        let Some(seen) = self.list.visible_items() else {
            return false;
        };
        if seen.first != at || seen.last != at {
            return false;
        }
        let Ok(pos) = self.scroll.try_position() else {
            return false;
        };
        let viewport = i32::try_from(pos.viewport_dimension()).unwrap_or(0);
        if viewport <= 0 {
            return false;
        }
        let above = (seen.first_rows_above + self.pending_scroll).max(0);
        let below = (seen.last_rows_below - self.pending_scroll).max(0);
        if above == 0 && below == 0 {
            return false;
        }
        if down && below > 0 {
            let step = viewport.min(below);
            self.pending_scroll += step;
            let target = (pos.pixels() + i64::from(step)).min(pos.max_scroll_extent());
            self.scroll.jump_to(target);
            true
        } else if !down && above > 0 {
            let back = viewport.min(above);
            self.pending_scroll -= back;
            let target = (pos.pixels() - i64::from(back)).max(0);
            self.scroll.jump_to(target);
            true
        } else {
            false
        }
    }

    /// A key the list reads: the cursor moves, the page moves, the jumps.
    fn list_key(
        &mut self,
        w: &AsyncQuestionsInner,
        keymap: &Keymap,
        key: &KeyPress,
        cx: &mut Cx<'_, Self>,
    ) -> bool {
        let count = self.options(w).len() + 1;
        let visible = self.list.visible_items().map_or(1, |seen| {
            let first = if seen.first_rows_above > 0 {
                seen.first.saturating_add(1)
            } else {
                seen.first
            };
            let last_excl = if seen.last_rows_below > 0 {
                seen.last
            } else {
                seen.last.saturating_add(1)
            };
            last_excl.saturating_sub(first).max(1)
        });
        let Some(action) = list_action(keymap, key) else {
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
                if !cx.key_repeat().is_repeat() {
                    self.emit(w, Outcome::Edge { forward: false }, cx);
                }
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

    fn press(&mut self, key: &KeyPress, w: &AsyncQuestionsInner, cx: &mut Cx<'_, Self>) -> Rebuild {
        let repeat = cx.key_repeat().is_repeat();
        // A focused search or Vim edit has already had its chance to take Esc.
        // On the chat page it closes the question editor before interrupt actions.
        if w.props.host.is_some() && is_escape(key) {
            if repeat {
                return Rebuild::No;
            }
            self.leave_field();
            self.emit(w, Outcome::Edge { forward: false }, cx);
            return Rebuild::Yes;
        }
        let keymap = read::<Keymap, _>(cx);
        let input = self.focus_is_input(w);
        let options = !self.options(w).is_empty();
        if pressed(&keymap, CHAT_INTERRUPT_TURN, key) && !(input && printable(key)) {
            if repeat {
                return Rebuild::No;
            }
            self.emit(w, Outcome::Interrupt, cx);
            return Rebuild::Yes;
        }
        if pressed(&keymap, CHAT_SKIP_QUESTION, key) {
            if repeat {
                return Rebuild::No;
            }
            if let Some(question) = self.question(w) {
                let id = question.id.clone();
                self.emit(w, Outcome::Skip { id }, cx);
            }
            return Rebuild::Yes;
        }
        if pressed(&keymap, CHAT_EDIT_QUEUED_MESSAGE, key) {
            self.navigate(w, true, cx);
            return Rebuild::Yes;
        }
        if pressed(&keymap, CHAT_PROMPT_STACK_BACK, key) {
            self.navigate(w, false, cx);
            return Rebuild::Yes;
        }
        if self.page_content(w, &keymap, key) {
            return Rebuild::Yes;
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
            {
                if action == Some(LIST_CANCEL) && repeat {
                    return Rebuild::No;
                }
                if self.list_key(w, &keymap, key, cx) {
                    return Rebuild::Yes;
                }
            }
        }
        if input {
            return Rebuild::No;
        }
        if pressed(&keymap, LIST_ACCEPT, key) {
            if repeat {
                return Rebuild::No;
            }
            self.submit(w, false, cx);
            return Rebuild::Yes;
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
                    if repeat {
                        return Rebuild::No;
                    }
                    self.select(w, row);
                    if !self.other_selected(w) {
                        self.submit(w, false, cx);
                    }
                    return Rebuild::Yes;
                }
                None => {
                    let other = self.options(w).len();
                    self.select(w, other);
                    if let Some(state) = self.questions.get(self.current) {
                        state.c.text.insert(&text);
                    }
                    return Rebuild::Yes;
                }
            }
        }
        Rebuild::No
    }

    fn keep_answers(&self) {
        if let Some(saved) = &self.saved {
            saved.save_all(
                self.questions.get(self.current).map(|q| q.id.clone()),
                self.questions
                    .iter()
                    .map(|q| {
                        (
                            q.id.clone(),
                            Slot {
                                selected: q.selected,
                                c: q.c.clone(),
                                learned: q.learned,
                            },
                        )
                    })
                    .collect(),
            );
        }
    }

    fn row_prefix(&self, at: usize) -> String {
        let mark = if self.selected() == Some(at) {
            '›'
        } else {
            ' '
        };
        format!("{mark} {}. ", at + 1)
    }

    fn prefix_width(&self, seg: Measure, count: usize) -> usize {
        seg.width(&format!("› {}. ", count + 1))
    }

    fn other_prefix_width(&self, seg: Measure, count: usize, width: u16) -> u16 {
        let full = rows_u16(self.prefix_width(seg, count));
        if full + 2 <= width {
            full
        } else {
            width.saturating_sub(2).min(2)
        }
    }

    fn other_placeholder(&self, options: &[String], s: &'static Strings) -> &'static str {
        if options.iter().any(|o| o.eq_ignore_ascii_case(s.aq_other)) {
            s.aq_other_named
        } else {
            s.aq_other
        }
    }

    fn other_label(&self, question: &AQuestion, state: &QState, s: &'static Strings) -> String {
        let typed = state.c.text.text();
        let typed = typed.trim();
        let other_selected =
            !question.options.is_empty() && state.selected == Some(question.options.len());
        if other_selected || typed.is_empty() {
            return self.other_placeholder(&question.options, s).to_owned();
        }
        let bounded = &typed[..typed.floor_char_boundary(MAX_OPTION_BYTES)];
        cut_graphemes(bounded, 128)
    }

    fn query_open(state: &QState) -> bool {
        state.c.history.searching() || state.c.vim.searching().is_some()
    }

    fn input_rows(&self, seg: Measure, has_options: bool, state: &QState, width: usize) -> u16 {
        let flash = u16::from(self.flash.is_some() && !has_options);
        let query = u16::from(Self::query_open(state));
        (rows_u16(measure::rows(seg, &state.c.text.text(), width.max(1))) + query + flash)
            .clamp(1, MAX_INPUT_ROWS)
    }

    fn named_choice_rows(&self, seg: Measure, question: &AQuestion, state: &QState, width: usize) -> usize {
        question
            .options
            .iter()
            .enumerate()
            .map(|(at, label)| {
                let prefix = self.row_prefix(at);
                let indent = seg.width(&prefix);
                if width > indent {
                    measure::blocks_rows(seg, &state.options_md[at].blocks, width - indent).max(1)
                } else {
                    measure::rows(seg, &format!("{prefix}{label}"), width)
                }
            })
            .sum()
    }

    fn other_row_height(&self, seg: Measure, question: &AQuestion, state: &QState, s: &'static Strings, width: usize) -> usize {
        let prefix = self.row_prefix(question.options.len());
        let indent = seg.width(&prefix);
        let label = self.other_label(question, state, s);
        if width > indent {
            measure::rows(seg, &label, width - indent)
        } else {
            measure::rows(seg, &format!("{prefix}{label}"), width)
        }
    }

    fn flash_text(&self, s: &'static Strings) -> Option<&'static str> {
        self.flash.map(|flash| match flash {
            Flash::Expand => s.aq_expand,
            Flash::TooLong => s.aq_too_long,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn footer_lines(
        &self,
        w: &AsyncQuestionsInner,
        seg: Measure,
        width: u16,
        option_tip: bool,
        tokens: &Tokens,
        s: &'static Strings,
        keymap: &Keymap,
    ) -> Vec<Vec<Span>> {
        let input = self.focus_is_input(w);
        if !input
            && let Some(flash) = self.flash_text(s)
        {
            return vec![vec![Span::styled(flash, tokens.dim())]];
        }
        let tip = |keys: &str, text: &str| -> Vec<Span> {
            vec![
                Span::styled(
                    keys.to_owned(),
                    tokens.bold().attrs(rtwk::style::Attrs::DIM),
                ),
                Span::styled(s.key_gap, tokens.dim()),
                Span::styled(text.to_owned(), tokens.dim()),
            ]
        };
        let mut list: Vec<Vec<Span>> = Vec::new();
        let submit = if input { COMPOSER_SUBMIT } else { LIST_ACCEPT };
        let taken = |id: ActionId| {
            let own = keymap.specs(submit);
            keymap.specs(id).iter().any(|spec| own.contains(spec))
        };
        if let Some(key) = label(keymap, submit)
            && (input || !(taken(CHAT_INTERRUPT_TURN) || taken(CHAT_EDIT_QUEUED_MESSAGE)))
        {
            list.push(tip(&key, s.aq_tip_submit));
        }
        if let Some(key) = label(keymap, CHAT_SKIP_QUESTION) {
            list.push(tip(&key, s.aq_tip_skip));
        }
        if option_tip {
            list.push(vec![Span::styled(
                s.aq_tip_option(self.selected().unwrap_or(0) + 1, self.options(w).len() + 1)
                    .to_string(),
                tokens.dim(),
            )]);
        }
        if let Some(key) = label(keymap, CHAT_PROMPT_STACK_BACK) {
            let text = if self.current > 0 {
                s.aq_tip_prev
            } else {
                s.aq_tip_main
            };
            list.push(tip(&key, text));
        }
        let next = if self.current + 1 < w.props.questions.len() {
            Some(s.aq_tip_next)
        } else if w.props.queued {
            Some(s.aq_tip_queued)
        } else {
            None
        };
        if let Some(text) = next
            && let Some(key) = label(keymap, CHAT_EDIT_QUEUED_MESSAGE)
        {
            list.push(tip(&key, text));
        }
        let mut packed = tips::pack(seg, list, s.aq_tip_gap, Style::new(), usize::from(width));
        if packed.is_empty() {
            packed.push(Vec::new());
        }
        packed
    }

    fn mode_label(&self, state: &QState, tokens: &Tokens, cx: &mut Cx<'_, Self>) -> Option<Span> {
        let mode = state.c.vim.label()?;
        let table = footer_strings::of(cx);
        let (text, style) = match mode {
            "Normal" => (table.vim_normal, tokens.accent()),
            "Replace" => (table.vim_replace, tokens.info()),
            _ => (table.vim_insert, tokens.success()),
        };
        Some(Span::styled(text, style))
    }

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

    #[allow(clippy::too_many_arguments)]
    fn input_widget(
        &self,
        has_options: bool,
        question: &AQuestion,
        state: &QState,
        rows: u16,
        placeholder: &'static str,
        s: &'static Strings,
        on_submit: Handler<()>,
        owner: TakeKey,
    ) -> AnyWidget {
        let flash = self.flash_text(s).filter(|_| !has_options);
        let query: Option<AnyWidget> = Self::query_open(state).then(|| {
            crate::pages::session::composer::footer::inline(
                state.c.history.clone(),
                state.c.vim.clone(),
                state.c.draft.clone(),
            )
        });
        let below = u16::from(query.is_some()) + u16::from(flash.is_some());
        if below == 0 || rows <= below {
            return self.input_widget_rows(question, state, rows, placeholder, on_submit, owner);
        }
        let row = |child: AnyWidget| -> AnyWidget {
            SizedBox::new(None, Some(px(1)), Some(child)).into()
        };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(self.input_widget_rows(
                question,
                state,
                rows - below,
                placeholder,
                on_submit,
                owner,
            ));
        if let Some(query) = query {
            column = column.child(row(query));
        }
        if let Some(flash) = flash {
            column = column.child(row(Text::new(flash).wrap(TextWrap::None).into()));
        }
        column.into()
    }

    fn input_widget_rows(
        &self,
        question: &AQuestion,
        state: &QState,
        rows: u16,
        placeholder: &'static str,
        on_submit: Handler<()>,
        owner: TakeKey,
    ) -> AnyWidget {
        let composer = PlainComposer {
            c: state.c.clone(),
            look: Look {
                placeholder: Some(placeholder),
                unprompted: true,
                max_lines: Some(usize::from(MAX_INPUT_ROWS)),
                ..Look::default()
            },
            on_submit: Some(on_submit),
            on_too_long: None,
            owner: Some(owner),
        };
        SizedBox::new(
            None,
            Some(px(rows)),
            Some(AnyWidget::from(composer).with_key(question.id.clone())),
        )
        .into()
    }

    #[allow(clippy::too_many_arguments)]
    fn options_widget(
        &self,
        w: &AsyncQuestionsInner,
        seg: Measure,
        question: &AQuestion,
        state: &QState,
        named_rows: usize,
        rows: u16,
        tokens: &Tokens,
        surface: &Style,
        md_theme: &rtwk_rich::markdown::MarkdownTheme,
        s: &'static Strings,
        on_submit: Handler<()>,
        owner: TakeKey,
    ) -> AnyWidget {
        let w16 = rows_u16(usize::try_from(w.width).unwrap_or(0));
        let available = usize::from(rows);
        if available == 0 {
            return SizedBox::shrink().into();
        }
        let count = question.options.len();
        if self.other_selected(w) {
            let prefix = self.other_prefix_width(seg, count, w16);
            let input_rows = self
                .input_rows(
                    seg,
                    true,
                    state,
                    usize::from(w16.saturating_sub(prefix).max(1)),
                )
                .min(rows);
            let named = available - usize::from(input_rows);
            let mark = if i32::from(prefix) < i32::try_from(self.prefix_width(seg, count)).unwrap_or(0)
            {
                "› ".to_owned()
            } else {
                format!("› {}. ", count + 1)
            };
            let placeholder = self.other_placeholder(&question.options, s);
            let input = Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(
                    Some(i32::from(prefix)),
                    Some(1),
                    Some(AnyWidget::from(
                        Text::new(mark)
                            .style(tokens.accent())
                            .wrap(TextWrap::None),
                    )),
                ))
                .child(Expanded::new(
                    1,
                    self.input_widget(
                        true,
                        question,
                        state,
                        input_rows,
                        placeholder,
                        s,
                        on_submit,
                        owner,
                    ),
                ));
            let mut whole = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            if named > 0 {
                let options_md = Rc::clone(&state.options_md);
                let md_theme = md_theme.clone();
                let list_view = ListView::builder(count, move |at| {
                    let prefix = Text::new(choice_prefix(' ', at)).wrap(TextWrap::None);
                    let md = &options_md[at];
                    let label = markdown::themed(
                        MarkdownView::blocks(md.blocks.to_vec(), (*md.definitions).clone()),
                        md_theme.clone(),
                    );
                    Row::new()
                        .cross_axis_alignment(CrossAxisAlignment::Start)
                        .child(prefix)
                        .child(Expanded::new(1, label))
                        .into()
                })
                .lazy_window()
                .controller(self.named_list.clone());
                let mut view = SingleChildScrollView::new(list_view)
                    .controller(self.named_scroll.clone())
                    .can_request_focus(false)
                    .key_hints(false);
                if !w.props.options_only {
                    view = view.style(surface.clone());
                }
                let bottom_padding = named.saturating_sub(named_rows);
                if bottom_padding > 0 {
                    whole = whole.child(SizedBox::new(
                        None,
                        Some(i32::try_from(bottom_padding).unwrap_or(i32::MAX)),
                        None::<AnyWidget>,
                    ));
                }
                let shown_named = named - bottom_padding;
                if shown_named > 0 {
                    whole = whole.child(
                        AnyWidget::from(SizedBox::new(
                            Some(w.width),
                            Some(i32::try_from(shown_named).unwrap_or(i32::MAX)),
                            Some(AnyWidget::from(view)),
                        ))
                        .with_key(format!("{}:2", question.id)),
                    );
                }
            }
            return AnyWidget::from(whole.child(SizedBox::new(
                None,
                Some(px(input_rows)),
                Some(AnyWidget::from(input)),
            )))
            .with_key(format!("{}:1", question.id));
        }
        let selected = state.selected;
        let options_md = Rc::clone(&state.options_md);
        let other_label = self.other_label(question, state, s);
        let accent = tokens.accent();
        let md_theme = md_theme.clone();
        let list_view = ListView::builder(count + 1, move |at| {
            let mark = if selected == Some(at) { '›' } else { ' ' };
            let style = if selected == Some(at) {
                accent.clone()
            } else {
                Style::new()
            };
            let prefix = Text::new(choice_prefix(mark, at))
                .style(style)
                .wrap(TextWrap::None);
            let content: AnyWidget = if at < count {
                let md = &options_md[at];
                markdown::themed(
                    MarkdownView::blocks(md.blocks.to_vec(), (*md.definitions).clone()),
                    md_theme.clone(),
                )
                .into()
            } else {
                Text::new(other_label.clone()).into()
            };
            Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(prefix)
                .child(Expanded::new(1, content))
                .into()
        })
        .lazy_window()
        .controller(self.list.clone());
        let mut view = SingleChildScrollView::new(list_view)
            .controller(self.scroll.clone())
            .can_request_focus(false)
            .key_hints(false);
        if !w.props.options_only {
            view = view.style(surface.clone());
        }
        AnyWidget::from(SizedBox::new(
            Some(w.width),
            Some(px(rows)),
            Some(AnyWidget::from(view)),
        ))
        .with_key(question.id.clone())
    }
}

impl State for AsyncState {
    type Widget = AsyncQuestionsInner;
    type Msg = Msg;

    fn init_state(&mut self, w: &AsyncQuestionsInner, cx: &mut Cx<'_, Self>) {
        self.keep_answers();
        self.heard = Some(Listening::new(cx, self.heard_by(), Msg::Edited));
        self.list_heard = Some(Listening::new(
            cx,
            self.list.visible_items_listenable(),
            Msg::VisibleChanged,
        ));
        // Mounted in front of waiting questions: stop their summary countdown immediately.
        self.emit(w, Outcome::Seen, cx);
        if !self.focus_is_input(w)
            && let Some(row) = self.selected()
            && row > 0
        {
            self.list.ensure_index_visible(row);
        }
    }

    fn did_change_dependencies(&mut self, _: &AsyncQuestionsInner, cx: &mut Cx<'_, Self>) {
        self.seg = segmenter_of(cx);
        let math = markdown::math_preference(cx);
        if self.math != Some(math) {
            self.math = Some(math);
            for q in &mut self.questions {
                q.reparse(math);
            }
        }
    }

    fn did_update_widget(
        &mut self,
        old: &AsyncQuestionsInner,
        w: &AsyncQuestionsInner,
        cx: &mut Cx<'_, Self>,
    ) {
        if old.width != w.width {
            self.reset_seen();
        }
        // The parent drops a question that was answered or skipped: the state follows by id.
        let before = self.questions.get(self.current).map(|q| q.id.clone());
        let kept_before = self
            .questions
            .iter()
            .take(self.current)
            .filter(|q| w.props.questions.iter().any(|next_q| next_q.id == q.id))
            .count();
        let mut next = Vec::new();
        let mut arrived = false;
        for question in w.props.questions.iter() {
            match self.questions.iter().position(|q| q.id == question.id) {
                Some(at) => {
                    let mut existing = self.questions.remove(at);
                    if existing.title != question.title || existing.options != question.options {
                        existing.title = question.title.clone();
                        existing.options = question.options.clone();
                        if let Some(math) = self.math {
                            existing.reparse(math);
                        }
                    }
                    next.push(existing);
                }
                None => {
                    arrived = true;
                    let parts = (None, field(""), 0);
                    next.push(qstate(question, parts, w.props.host.as_ref(), self.math));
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
        for q in &mut self.questions {
            follow(&q.c, &mut q.learned, w.props.host.as_ref());
        }
        self.keep_answers();
        if arrived {
            self.emit(w, Outcome::Seen, cx);
        }
        let now = self.questions.get(self.current).map(|q| q.id.clone());
        if before != now {
            self.reset_seen();
            self.rehear();
            if !self.focus_is_input(w)
                && let Some(row) = self.selected()
            {
                self.list.ensure_index_visible(row);
            }
            self.after_select(w);
        } else if (old.width != w.width || old.height != w.height)
            && !self.focus_is_input(w)
            && let Some(row) = self.selected()
        {
            // Keep the selected choice scrolled into view after a resize (a width change may
            // rewrap choices above it, clamping the scroll offset away from the selected row).
            let keep_oversized_pos = old.width == w.width
                && self.list.visible_items().is_some_and(|seen| {
                    seen.first == row
                        && seen.last == row
                        && (seen.first_rows_above > 0 || seen.last_rows_below > 0)
                });
            if !keep_oversized_pos {
                self.list.ensure_index_visible(row);
            }
        }
    }

    fn dispose(&mut self) {
        if let Some(heard) = &self.heard {
            heard.cancel();
        }
        if let Some(list_heard) = &self.list_heard {
            list_heard.cancel();
        }
        self.leave_field();
        if let Some(saved) = &self.saved {
            let current_id = self.questions.get(self.current).map(|q| q.id.as_str());
            saved.save_on_dispose(current_id, &self.questions);
        } else {
            for q in &self.questions {
                q.c.text.dispose();
            }
        }
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
        self.list.dispose();
        self.scroll.dispose();
        self.named_list.dispose();
        self.named_scroll.dispose();
    }

    fn update(&mut self, msg: Msg, w: &AsyncQuestionsInner, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Press(key) => return self.press(&key, w, cx),
            Msg::Submitted => {
                if cx.key_repeat().is_repeat() {
                    return Rebuild::No;
                }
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
                if let (Some(Host(chat)), Some(state)) =
                    (&w.props.host, self.questions.get(self.current))
                    && let Some(at) = state.c.draft.last_keyed()
                {
                    chat.composer.draft.keyed(at);
                }
            }
            Msg::VisibleChanged => {
                if let Some(list_heard) = &self.list_heard {
                    list_heard.handled();
                }
                self.pending_scroll = 0;
                self.record_visible(w);
                return Rebuild::No;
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
        Rebuild::Yes
    }

    fn build(&self, w: &AsyncQuestionsInner, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let Some(question) = self.question(w) else {
            return SizedBox::shrink().into();
        };
        let state = &self.questions[self.current];
        let tokens = Tokens::of(cx);
        let s = strings::of(cx);
        let surface = tokens.prompt_surface(cx, false);
        let md_theme = tokens.transcript_markdown(cx);
        let keymap = crate::keymap::keymap(cx);
        let seg = self.seg;
        let other = self.other_selected(w);
        let has_options = !question.options.is_empty();
        let focus_is_input = !has_options || other;

        let owner: TakeKey = {
            let keymap = Rc::clone(&keymap);
            let (c, learned, host) = (state.c.clone(), state.learned, w.props.host.clone());
            Rc::new(move |_: &TextEditingController, key: &KeyPress, kcx: KeyCx| {
                sync_host(&c, learned, host.as_ref());
                if (host.is_some() && is_escape(key)) || modal_keys(&c) {
                    return false;
                }
                if input_takes(&keymap, key, other) {
                    kcx.invoke(QuestionKeyIntent(key.clone()));
                    true
                } else {
                    false
                }
            })
        };
        let on_submit = cx.send(Msg::Submitted);

        if w.width == 0 || w.height == 0 {
            return SizedBox::shrink().into();
        }
        let (w16, h16) = (
            rows_u16(usize::try_from(w.width).unwrap_or(0)),
            rows_u16(usize::try_from(w.height).unwrap_or(0)),
        );
        let named_rows = if has_options {
            self.named_choice_rows(seg, question, state, usize::from(w16))
        } else {
            0
        };
        if w.props.options_only {
            return self.options_widget(
                w,
                seg,
                question,
                state,
                named_rows,
                h16,
                &tokens,
                &surface,
                &md_theme,
                s,
                on_submit,
                owner,
            );
        }

        let options_rows = if !has_options {
            0
        } else if other {
            let prefix = self.other_prefix_width(seg, question.options.len(), w16);
            let input =
                self.input_rows(seg, true, state, usize::from(w16.saturating_sub(prefix).max(1)));
            rows_u16(named_rows) + input
        } else {
            rows_u16(named_rows + self.other_row_height(seg, question, state, s, usize::from(w16)))
        };
        let question_rows = rows_u16(measure::blocks_rows(
            seg,
            &state.title_md.blocks,
            usize::from(w16.max(1)),
        ));
        let input_rows = self.input_rows(seg, has_options, state, usize::from(w16));
        let footer_plain = self.footer_lines(w, seg, w16, false, &tokens, s, &keymap);
        let footer_with_tip = if has_options {
            Some(self.footer_lines(w, seg, w16, true, &tokens, s, &keymap))
        } else {
            None
        };
        let facts = layout::Facts {
            has_options,
            other_selected: other,
            several: w.props.questions.len() > 1,
            question_rows,
            options_rows,
            input_rows,
            footer_rows: rows_u16(footer_plain.len()),
            footer_rows_with_tip: rows_u16(
                footer_with_tip
                    .as_ref()
                    .map_or(footer_plain.len(), Vec::len),
            ),
        };
        let h16 = if w.props.fit {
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
            let text = s
                .aq_progress(self.current + 1, w.props.questions.len())
                .to_string();
            column = column.child(boxed(
                w.width,
                sections.progress,
                1,
                Text::new(text).style(tokens.dim()).wrap(TextWrap::None),
            ));
        }
        if sections.spacer_before_question > 0 {
            column = column.child(blank(sections.spacer_before_question));
        }
        if sections.question > 0 {
            let md = DefaultTextStyle::new(
                tokens.accent(),
                markdown::themed(
                    MarkdownView::blocks(
                        state.title_md.blocks.to_vec(),
                        (*state.title_md.definitions).clone(),
                    ),
                    md_theme.clone(),
                ),
            );
            column = column.child(boxed(w.width, sections.question, facts.question_rows, md));
        }
        if sections.spacer_after_question > 0 {
            column = column.child(blank(sections.spacer_after_question));
        }
        if sections.options > 0 {
            column = column.child(self.options_widget(
                w,
                seg,
                question,
                state,
                named_rows,
                sections.options,
                &tokens,
                &surface,
                &md_theme,
                s,
                on_submit.clone(),
                owner.clone(),
            ));
        }
        let mode = focus_is_input
            .then(|| self.mode_label(state, &tokens, cx))
            .flatten();
        let mode_in_options = sections.spacer_after_input == 0;
        if sections.spacer_after_options > 0 {
            let mode = mode.clone().filter(|_| mode_in_options && other);
            column = column.child(self.spacer(sections.spacer_after_options, mode));
        }
        if sections.notes > 0 {
            let placeholder = if other {
                self.other_placeholder(&question.options, s)
            } else {
                s.aq_placeholder
            };
            column = column.child(
                self.input_widget(
                    has_options,
                    question,
                    state,
                    sections.notes,
                    placeholder,
                    s,
                    on_submit,
                    owner,
                )
                .with_key(format!("{}:3", question.id)),
            );
        }
        if sections.spacer_after_input > 0 {
            column = column.child(self.spacer(sections.spacer_after_input, mode));
        }
        if sections.footer > 0 {
            let lines = if sections.show_option_tip {
                footer_with_tip.unwrap_or(footer_plain)
            } else {
                footer_plain
            };
            let mut footer = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch);
            let count = lines.len();
            for line in lines {
                let cut = measure::truncate(seg, line, usize::from(w16));
                footer = footer.child(Text::rich(cut).wrap(TextWrap::None));
            }
            column = column.child(boxed(w.width, sections.footer, rows_u16(count), footer));
        }

        let focus_keymap = Rc::clone(&keymap);
        let hosted = w.props.host.is_some();
        let focus = Focus::new(column)
            .focus_node(self.node.clone())
            .can_request_focus(!focus_is_input)
            .reads_layout()
            .on_key(cx.keys(move |key| {
                ((hosted && is_escape(&key)) || root_takes(&focus_keymap, &key))
                    .then_some(Msg::Press(key))
            }));
        let focus: AnyWidget = if focus_is_input {
            focus.into()
        } else {
            focus.autofocus().into()
        };
        let scoped = FocusScope::new(focus).autofocus();
        Actions::new(scoped)
            .action(CallbackAction::new(
                cx.map(|QuestionKeyIntent(key)| Msg::Press(key)),
            ))
            .into()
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

/// `text` cut to `max` grapheme clusters with an ellipsis (`truncate_text`).
fn cut_graphemes(text: &str, max: usize) -> String {
    if grapheme_boundaries(text).nth(max).is_none() {
        return text.to_owned();
    }
    let keep = max.saturating_sub(3);
    match grapheme_boundaries(text).nth(keep) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}
