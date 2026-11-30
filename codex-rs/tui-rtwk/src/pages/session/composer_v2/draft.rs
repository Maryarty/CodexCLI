//! What a draft is beyond its text: the atomic elements (large pastes, images, bound mentions),
//! the kill ring (which is Vim's register too), shell mode and the startup confirmation. One
//! [`DraftController`] per thread (mod.rs: `draft`); the text, its caret, selection and ordinary
//! undo are the `TextEditingController`'s, the controller only keeps its own parts in step.
//!
//! **Elements** are ranges of the text, each with what it stands for. They follow the text by
//! listening to it: an edit before an element moves it, an edit that cuts into one drops it (no
//! half placeholder is left standing for a payload), and a caret or selection that lands inside
//! one is moved to its edge. Undo and redo give the elements back without a graveyard: the
//! controller remembers the elements of the recent texts that held any, and a text that comes
//! back by undo finds its elements there. The numbering of the images follows the remote rows
//! above the draft (`remote.listenable()`).
//!
//! **Shell mode**: a `!` that stands first in the text leaves it and becomes the prompt; the entry
//! and the message put it back in front.
//!
//! The draft implements what its neighbours ask of it and nothing more: [`VimDraft`] (the
//! register, the elements, the editor's actions), [`BurstHost`] (what a paste is), [`MentionHost`]
//! (a pick becomes an element) and [`Recall`] (the draft as a history entry and back). Answers
//! for the page — the file searches and the skills used — wait in queues that `ComposerEffects`
//! takes.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use rtwk::editing::{TextBuffer, TextEditingController, TextSelection};
use rtwk::foundation::{ChangeNotifier, Listenable, VoidCallback};

use codex_tui_core::data::files::FileSearchAsk;
use codex_tui_core::data::mention::Mention;
use codex_tui_core::data::task::valid_thread_path;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::kit::history::{HistoryEntry, MentionBinding, TextElement};
use codex_tui_core::kit::mentions::rebind::find_next_mention_token_range;
use codex_tui_core::kit::mentions::session::{ComposerBinding, MentionPick, PickAction};
use codex_tui_core::kit::mentions::tool_mentions;
use codex_tui_core::kit::paste::{blockquote_paste, large_paste, sanitize_paste};
use codex_tui_core::kit::vim::{EditorAction, Register, RegisterKind};
use codex_tui_core::threads::{LocalImage, TaskRef, UserMessage};

use crate::l10n::Lang;
use crate::pages::session::composer::strings::{Strings, table};
use crate::services::images::pasted_image;

use super::effects::Arrivals;
use super::history::Recall;
use super::images::RemoteImages;
use super::paste::BurstHost;
use super::popups::MentionHost;
use super::vim::VimDraft;

// ------------------------------------------------------------------------ the elements --

/// What an element stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A large paste: the text a submit sends in its place.
    Paste(Rc<str>),
    /// An attached image file; the placeholder is its `[Image #n]`.
    Image(Rc<PathBuf>),
    /// A picked `$skill`, `@plugin` or task, bound to what it names when it has a binding.
    Mention(Option<ComposerBinding>),
}

/// One atomic element: the bytes `range` of the text show `label`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub range: Range<usize>,
    pub label: Rc<str>,
    pub what: What,
    /// When it was attached: the images are numbered in this order.
    pub born: u64,
}

impl Element {
    /// What a submit sends in its place.
    fn payload(&self) -> &str {
        match &self.what {
            What::Paste(payload) => payload,
            _ => &self.label,
        }
    }

    fn moved(&self, by: isize) -> Element {
        let range =
            self.range.start.saturating_add_signed(by)..self.range.end.saturating_add_signed(by);
        Element {
            range,
            ..self.clone()
        }
    }
}

/// What the last kill or yank holds: its text, the elements in it (their ranges relative to the
/// text) and how it pastes. It is the Vim register and the next session's start.
#[derive(Clone, Default)]
pub struct Kill {
    text: String,
    elements: Vec<Element>,
    kind: RegisterKind,
}

/// The startup draft Enter confirmed: what it would send, and whether it was in shell mode.
struct Confirmed {
    text: Rc<str>,
    shell: bool,
    /// It was confirmed while the startup gate was provisional.
    provisional: bool,
}

struct St {
    elements: Vec<Element>,
    /// The text the elements are measured on.
    seen: TextBuffer,
    /// The elements of the recent texts that held some, for the texts that undo brings back.
    memo: VecDeque<(Rc<str>, Vec<Element>)>,
    next_seq: u64,
    kill: Kill,
    shell: bool,
    confirmed: Option<Confirmed>,
    /// The space a `$skill` completion added, while the next key may still give way to
    /// punctuation.
    skill_space: Option<usize>,
}

struct Inner {
    text: TextEditingController,
    remote: RemoteImages,
    /// A plain draft (the answers inside question sheets) has no shell mode and no image paths.
    plain: bool,
    lang: Cell<Lang>,
    st: RefCell<St>,
    /// Our own writes to the text are in progress: the listener leaves them to their author.
    busy: Cell<bool>,
    file_asks: RefCell<Vec<FileSearchAsk>>,
    used: RefCell<Vec<String>>,
    changed: ChangeNotifier,
}

/// The parts of one draft. Clones share them; it tells its listeners when the elements, the
/// shell mode or the confirmation change.
#[derive(Clone)]
pub struct DraftController(Rc<Inner>);

impl Listenable for DraftController {
    fn add_listener(&self, listener: VoidCallback) {
        self.0.changed.add_listener(listener);
    }
    fn remove_listener(&self, listener: &VoidCallback) {
        self.0.changed.remove_listener(listener);
    }
}

impl DraftController {
    /// The parts of the draft that `text` holds; `remote` is the rows above it.
    pub fn new(text: TextEditingController, remote: RemoteImages, lang: Lang) -> DraftController {
        Self::make(text, remote, lang, false)
    }

    /// A draft of plain text: no shell mode, no image paths.
    pub fn plain(text: TextEditingController, remote: RemoteImages, lang: Lang) -> DraftController {
        Self::make(text, remote, lang, true)
    }

    fn make(
        text: TextEditingController,
        remote: RemoteImages,
        lang: Lang,
        plain: bool,
    ) -> DraftController {
        let inner = Rc::new(Inner {
            remote: remote.clone(),
            plain,
            lang: Cell::new(lang),
            st: RefCell::new(St {
                elements: Vec::new(),
                seen: text.buffer(),
                memo: VecDeque::new(),
                next_seq: 0,
                kill: Kill::default(),
                shell: false,
                confirmed: None,
                skill_space: None,
            }),
            busy: Cell::new(false),
            file_asks: RefCell::default(),
            used: RefCell::default(),
            changed: ChangeNotifier::new(),
            text: text.clone(),
        });
        let me: Weak<Inner> = Rc::downgrade(&inner);
        let sync: VoidCallback = Rc::new(move || {
            if let Some(inner) = me.upgrade() {
                DraftController(inner).sync();
            }
        });
        text.listenable().add_listener(sync.clone());
        remote.listenable().add_listener(sync);
        DraftController(inner)
    }

    /// The language the placeholders are written in (a new paste or image).
    pub fn set_lang(&self, lang: Lang) {
        self.0.lang.set(lang);
    }

    fn strings(&self) -> &'static Strings {
        table(self.0.lang.get())
    }

    pub fn is_plain(&self) -> bool {
        self.0.plain
    }

    // ------------------------------------------------------------- following the text --

    /// Brings the elements in step with the text and the caret in step with the elements.
    fn sync(&self) {
        let i = &self.0;
        if i.busy.get() {
            return;
        }
        let now = i.text.buffer();
        let (cut, moved) = {
            let mut st = i.st.borrow_mut();
            let before = std::mem::replace(&mut st.seen, now.clone());
            if TextBuffer::ptr_eq(&before, &now) {
                (false, false)
            } else {
                let had = st.elements.len();
                Self::follow(&mut st, &before, &now);
                (st.elements.len() != had, true)
            }
        };
        let mut shell = false;
        if moved
            && !i.plain
            && !i.st.borrow().shell
            && !now.is_empty()
            && &*now.substring(0, 1) == "!"
        {
            shell = true;
            self.absorb_shell();
        }
        let renumbered = moved && self.renumber();
        self.snap();
        if cut || shell || renumbered {
            i.changed.notify_listeners();
        }
    }

    /// The elements across the change from `before` to `now`: an element after it moves with
    /// it, one it cut into is gone; a text that undo or redo brings back has its remembered
    /// elements.
    fn follow(st: &mut St, before: &TextBuffer, now: &TextBuffer) {
        if st.elements.is_empty() && st.memo.is_empty() {
            return;
        }
        let text = now.text();
        let remembered = st
            .memo
            .iter()
            .rev()
            .find(|(t, _)| **t == *text)
            .map(|(_, e)| e.clone());
        if let Some(elements) = remembered {
            st.elements = elements;
            return;
        }
        let (start, old_end, new_end) = now
            .change_since(before)
            .unwrap_or_else(|| changed(&before.text(), &text));
        let by = new_end as isize - old_end as isize;
        st.elements = st
            .elements
            .iter()
            .filter(|e| e.range.end <= start || e.range.start >= old_end)
            .map(|e| {
                if e.range.start >= old_end {
                    e.moved(by)
                } else {
                    e.clone()
                }
            })
            .filter(|e| text.get(e.range.clone()) == Some(&*e.label))
            .collect();
        Self::remember(st, text);
    }

    /// The elements as they stand in `text`, for the undo that comes back to it.
    fn remember(st: &mut St, text: Rc<str>) {
        if st.elements.is_empty() {
            return;
        }
        st.memo.retain(|(t, _)| **t != *text);
        if st.memo.len() == TextEditingController::UNDO_LIMIT {
            st.memo.pop_front();
        }
        let elements = st.elements.clone();
        st.memo.push_back((text, elements));
    }

    /// Our own change of the text: the listener leaves it, the elements are set by the caller
    /// (`after`) against the new text.
    fn write(
        &self,
        edit: impl FnOnce(&TextEditingController),
        after: impl FnOnce(&mut Vec<Element>),
    ) {
        let i = &self.0;
        // the elements as the edit leaves them, then ours
        self.sync();
        i.busy.set(true);
        edit(&i.text);
        i.busy.set(false);
        let now = i.text.buffer();
        {
            let mut st = i.st.borrow_mut();
            let before = std::mem::replace(&mut st.seen, now.clone());
            if !TextBuffer::ptr_eq(&before, &now) {
                let (start, old_end, new_end) = now
                    .change_since(&before)
                    .unwrap_or_else(|| changed(&before.text(), &now.text()));
                let by = new_end as isize - old_end as isize;
                let text = now.text();
                st.elements = st
                    .elements
                    .iter()
                    .filter(|e| e.range.end <= start || e.range.start >= old_end)
                    .map(|e| {
                        if e.range.start >= old_end {
                            e.moved(by)
                        } else {
                            e.clone()
                        }
                    })
                    .filter(|e| text.get(e.range.clone()) == Some(&*e.label))
                    .collect();
            }
            after(&mut st.elements);
            st.elements.sort_by_key(|e| e.range.start);
            let text = now.text();
            Self::remember(&mut st, text);
        }
        self.renumber();
        self.snap();
        i.changed.notify_listeners();
    }

    /// A `!` that stands first leaves the text and is the prompt.
    fn absorb_shell(&self) {
        let i = &self.0;
        let selection = i.text.selection();
        i.st.borrow_mut().shell = true;
        self.write(
            |text| {
                text.replace(0, 1, "");
                text.set_selection(TextSelection::new(
                    selection.base_offset.saturating_sub(1),
                    selection.extent_offset.saturating_sub(1),
                ));
            },
            |_| {},
        );
    }

    /// A caret inside an element goes to its nearer edge (the start on a tie); a selection that
    /// cuts one grows to hold it whole.
    fn snap(&self) {
        let i = &self.0;
        if i.st.borrow().elements.is_empty() {
            return;
        }
        let selection = i.text.selection();
        let snapped = if selection.is_collapsed() {
            match self.inside(selection.extent_offset) {
                Some(e) => {
                    let at = nearer(&e, selection.extent_offset);
                    TextSelection::collapsed(at)
                }
                None => selection,
            }
        } else {
            let (from, to) = (selection.start(), selection.end());
            let from = self.inside(from).map_or(from, |e| e.start);
            let to = self.inside(to).map_or(to, |e| e.end);
            if selection.base_offset <= selection.extent_offset {
                TextSelection::new(from, to)
            } else {
                TextSelection::new(to, from)
            }
        };
        if snapped != selection {
            i.text.set_selection(snapped);
        }
    }

    // ------------------------------------------------------------------- the elements --

    /// The ranges of the atomic elements, in order.
    pub fn elements(&self) -> Vec<Range<usize>> {
        self.all().into_iter().map(|e| e.range).collect()
    }

    /// The elements with what they stand for, in order.
    pub fn all(&self) -> Vec<Element> {
        self.sync();
        self.0.st.borrow().elements.clone()
    }

    /// The element that holds `offset` strictly inside it.
    pub fn inside(&self, offset: usize) -> Option<Range<usize>> {
        let st = self.0.st.borrow();
        st.elements
            .iter()
            .find(|e| e.range.start < offset && offset < e.range.end)
            .map(|e| e.range.clone())
    }

    /// The element that ends at `offset`.
    pub fn ending_at(&self, offset: usize) -> Option<Range<usize>> {
        let st = self.0.st.borrow();
        st.elements
            .iter()
            .find(|e| e.range.end == offset)
            .map(|e| e.range.clone())
    }

    /// The element that starts at `offset`.
    pub fn starting_at(&self, offset: usize) -> Option<Range<usize>> {
        let st = self.0.st.borrow();
        st.elements
            .iter()
            .find(|e| e.range.start == offset)
            .map(|e| e.range.clone())
    }

    /// `range` grown to hold the elements it cuts.
    fn grown(&self, range: Range<usize>) -> Range<usize> {
        let start = self.inside(range.start).map_or(range.start, |e| e.start);
        let end = self.inside(range.end).map_or(range.end, |e| e.end);
        start..end
    }

    /// `label` for `what` in place of the selection, the caret after it.
    fn put(&self, label: &str, what: What) {
        let at = self.0.text.selection().start();
        self.put_at(at..self.0.text.selection().end(), label, what);
    }

    fn put_at(&self, range: Range<usize>, label: &str, what: What) {
        let label: Rc<str> = Rc::from(label);
        let stamp = {
            let mut st = self.0.st.borrow_mut();
            st.next_seq += 1;
            st.next_seq
        };
        let start = range.start;
        let element = Element {
            range: start..start + label.len(),
            label: label.clone(),
            what,
            born: stamp,
        };
        self.write(
            |text| text.replace(range.start, range.end, &label),
            |elements| elements.push(element),
        );
    }

    /// The label of a paste of `chars`: `[Pasted Content N chars]`, then ` #2`, ` #3`, ... past
    /// the highest of that size still in the draft.
    fn paste_label(&self, chars: usize) -> String {
        let base = self.strings().pasted(chars);
        let prefix = format!("{base} #");
        let top = self
            .all()
            .iter()
            .filter_map(|e| {
                if *e.label == *base {
                    Some(1)
                } else {
                    e.label.strip_prefix(&prefix)?.parse::<usize>().ok()
                }
            })
            .max()
            .unwrap_or(0);
        if top == 0 {
            base
        } else {
            format!("{base} #{}", top + 1)
        }
    }

    /// The image file `path` as the next `[Image #n]` at the selection.
    pub fn attach_image(&self, path: PathBuf) {
        let n = self.0.remote.len()
            + self
                .all()
                .iter()
                .filter(|e| matches!(e.what, What::Image(_)))
                .count()
            + 1;
        let label = self.strings().image(n);
        self.put(&label, What::Image(Rc::new(path)));
    }

    /// The images numbered again, `[Image #1]`.. in the order they were attached with no gap,
    /// the remote rows first. Whether any label changed.
    fn renumber(&self) -> bool {
        let i = &self.0;
        let elements = i.st.borrow().elements.clone();
        let mut order: Vec<usize> = (0..elements.len())
            .filter(|&k| matches!(elements[k].what, What::Image(_)))
            .collect();
        order.sort_by_key(|&k| elements[k].born);
        let remote = i.remote.len();
        let mut want: Vec<Option<String>> = vec![None; elements.len()];
        for (rank, &k) in order.iter().enumerate() {
            let label = self.strings().image(remote + rank + 1);
            if *elements[k].label != *label {
                want[k] = Some(label);
            }
        }
        if want.iter().all(Option::is_none) {
            return false;
        }
        let selection = i.text.selection();
        i.busy.set(true);
        for (k, label) in want.iter().enumerate().rev() {
            if let Some(label) = label {
                i.text
                    .replace(elements[k].range.start, elements[k].range.end, label);
            }
        }
        // where each element and the caret stand after the labels changed
        let mut delta = 0isize;
        let mut shifts = Vec::new();
        let mut placed = Vec::new();
        for (e, label) in elements.iter().zip(&want) {
            let start = e.range.start.saturating_add_signed(delta);
            let label: Rc<str> = label.as_deref().map_or_else(|| e.label.clone(), Rc::from);
            delta += label.len() as isize - (e.range.end - e.range.start) as isize;
            shifts.push((e.range.end, delta));
            placed.push(Element {
                range: start..start + label.len(),
                label,
                ..e.clone()
            });
        }
        let after = |offset: usize| {
            let by = shifts
                .iter()
                .rev()
                .find(|(end, _)| *end <= offset)
                .map_or(0, |(_, d)| *d);
            offset.saturating_add_signed(by)
        };
        i.text.set_selection(TextSelection::new(
            after(selection.base_offset),
            after(selection.extent_offset),
        ));
        i.busy.set(false);
        let now = i.text.buffer();
        let mut st = i.st.borrow_mut();
        st.elements = placed;
        st.seen = now.clone();
        Self::remember(&mut st, now.text());
        true
    }

    // ------------------------------------------------------------------------- paste --

    /// A paste as the draft takes it (`apply_paste`): sanitised; a multiline paste after `> `
    /// quoted; a large one a placeholder; the path of an image file attached. `false`: the
    /// field inserts it as it is.
    pub fn paste(&self, pasted: &str) -> bool {
        let i = &self.0;
        let clean = sanitize_paste(pasted);
        let quoted = (!self.shell())
            .then(|| {
                let at = i.text.selection().start();
                let before = i.text.text();
                let line = before[..at]
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                blockquote_paste(&line, &clean)
            })
            .flatten();
        let body = quoted.as_deref().unwrap_or(&clean);
        if let Some(chars) = large_paste(body) {
            let label = self.paste_label(chars);
            self.put(&label, What::Paste(Rc::from(body)));
        } else if !i.plain
            && body.chars().nth(1).is_some()
            && let Some(path) = pasted_image(body)
        {
            self.attach_image(path);
            i.text.insert(" ");
        } else if quoted.is_some() || body != pasted {
            i.text.insert(body);
        } else {
            return false;
        }
        if quoted.is_some() {
            i.text.insert("\n\n");
        }
        true
    }

    // ------------------------------------------------------------------- shell mode --

    pub fn shell(&self) -> bool {
        self.0.st.borrow().shell
    }

    /// Enters or leaves shell mode (a plain draft has none); whether it changed.
    pub fn set_shell(&self, on: bool) -> bool {
        let i = &self.0;
        if i.plain || i.st.borrow().shell == on {
            return false;
        }
        i.st.borrow_mut().shell = on;
        i.changed.notify_listeners();
        true
    }

    // ------------------------------------------------------------------ kill and yank --

    /// Keeps `range` of the text (and the elements in it) as the kill, characterwise.
    fn keep(&self, range: Range<usize>, kind: RegisterKind) {
        let text = self.0.text.text()[range.clone()].to_owned();
        let elements = self
            .all()
            .into_iter()
            .filter(|e| range.start <= e.range.start && e.range.end <= range.end)
            .map(|e| e.moved(-(range.start as isize)))
            .collect();
        self.0.st.borrow_mut().kill = Kill {
            text,
            elements,
            kind,
        };
    }

    /// Takes `range` (grown to hold the elements) out of the text into the kill.
    fn kill(&self, range: Range<usize>, kind: RegisterKind) {
        let range = self.grown(range);
        if range.start >= range.end {
            return;
        }
        self.keep(range.clone(), kind);
        self.write(|text| text.replace(range.start, range.end, ""), |_| {});
    }

    /// The last kill goes back at the caret, its elements whole; `false` with nothing killed.
    fn yank(&self) -> bool {
        let kill = self.0.st.borrow().kill.clone();
        if kill.text.is_empty() {
            return false;
        }
        let selection = self.0.text.selection();
        self.insert_kill(&kill, selection.start()..selection.end());
        true
    }

    /// `kill` in place of `range`, the caret after it.
    fn insert_kill(&self, kill: &Kill, range: Range<usize>) {
        let start = range.start;
        let (text, held) = (kill.text.clone(), kill.elements.clone());
        let stamp = {
            let mut st = self.0.st.borrow_mut();
            let first = st.next_seq + 1;
            st.next_seq += held.len() as u64;
            first
        };
        self.write(
            |t| t.replace(range.start, range.end, &text),
            |elements| {
                elements.extend(held.iter().enumerate().map(|(n, e)| Element {
                    born: stamp + n as u64,
                    ..e.moved(start as isize)
                }));
            },
        );
    }

    /// The register of the composer before this one, or nothing for an empty one
    /// (`restore_kill_buffer_snapshot`).
    pub fn take_kill(&self) -> Kill {
        std::mem::take(&mut self.0.st.borrow_mut().kill)
    }

    pub fn restore_kill(&self, kill: Kill) {
        if !kill.text.is_empty() {
            self.0.st.borrow_mut().kill = kill;
        }
    }

    // ------------------------------------------------------------------ the editor's actions --

    /// What the editor's key does to the draft (oracle `textarea`): the deletes and kills take an
    /// element whole, Backspace at the start of a shell draft leaves shell mode. `false`: it
    /// changed nothing.
    pub fn do_editor(&self, action: EditorAction) -> bool {
        let text = &self.0.text;
        let buffer = text.buffer();
        let selection = text.selection();
        let at = selection.extent_offset;
        let (line, len) = (buffer.line_of(at), buffer.len());
        let (bol, eol) = (buffer.line_start(line), buffer.line_end(line));
        let characters =
            |from: usize, forward: bool| match (forward, self.inside_or_edge(from, forward)) {
                (_, Some(to)) => to,
                (true, None) => buffer.character_end_after(from),
                (false, None) => buffer.character_start_before(from),
            };
        let delete = |range: Range<usize>| {
            let range = self.grown(range);
            if range.start < range.end {
                self.write(|t| t.replace(range.start, range.end, ""), |_| {});
                true
            } else {
                false
            }
        };
        let kind = RegisterKind::default();
        match action {
            EditorAction::DeleteBackward | EditorAction::DeleteForward
                if !selection.is_collapsed() =>
            {
                delete(selection.start()..selection.end())
            }
            EditorAction::DeleteBackward if at == 0 => self.set_shell(false),
            EditorAction::DeleteBackward => delete(characters(at, false)..at),
            EditorAction::DeleteForward => delete(at..characters(at, true)),
            EditorAction::DeleteBackwardWord => {
                self.kill(buffer.word_start_before(at, false)..at, kind);
                at > 0
            }
            EditorAction::DeleteForwardWord => {
                self.kill(at..buffer.word_end_after(at, false), kind);
                at < len
            }
            EditorAction::KillLineStart if at == bol => {
                self.kill(bol.saturating_sub(1)..bol, kind);
                bol > 0
            }
            EditorAction::KillLineStart => {
                self.kill(bol..at, kind);
                true
            }
            EditorAction::KillLineEnd if at == eol => {
                self.kill(at..(eol + 1).min(len), kind);
                at < len
            }
            EditorAction::KillLineEnd => {
                self.kill(at..eol, kind);
                true
            }
            EditorAction::KillLine => {
                self.kill(bol..(eol + 1).min(len), RegisterKind::Linewise);
                len > 0
            }
            EditorAction::Yank => self.yank(),
            EditorAction::MoveLeft => {
                self.go(if selection.is_collapsed() {
                    characters(at, false)
                } else {
                    selection.start()
                });
                true
            }
            EditorAction::MoveRight => {
                self.go(if selection.is_collapsed() {
                    characters(at, true)
                } else {
                    selection.end()
                });
                true
            }
            EditorAction::MoveWordLeft => {
                self.go(buffer.word_start_before(at, false));
                true
            }
            EditorAction::MoveWordRight => {
                self.go(buffer.word_end_after(at, false));
                true
            }
            EditorAction::MoveUp | EditorAction::MoveDown => {
                let up = matches!(action, EditorAction::MoveUp);
                if (up && line == 0) || (!up && line + 1 >= buffer.line_count()) {
                    return false;
                }
                let target = if up { line - 1 } else { line + 1 };
                // the same number of characters from the start of the other line, or its end
                let column =
                    std::iter::successors(Some(bol), |&p| Some(buffer.character_end_after(p)))
                        .take_while(|&p| p < at)
                        .count();
                let (start, end) = (buffer.line_start(target), buffer.line_end(target));
                let to = (0..column).fold(start, |p, _| buffer.character_end_after(p).min(end));
                self.go(to);
                true
            }
            EditorAction::MoveLineStart { move_up_at_bol } => {
                let to = if at == bol && move_up_at_bol && line > 0 {
                    buffer.line_start(line - 1)
                } else {
                    bol
                };
                self.go(to);
                true
            }
            EditorAction::MoveLineEnd { move_down_at_eol } => {
                let to = if at == eol && move_down_at_eol && line + 1 < buffer.line_count() {
                    buffer.line_end(line + 1)
                } else {
                    eol
                };
                self.go(to);
                true
            }
        }
    }

    /// A line break at the caret (`editor.insert_newline`).
    pub fn newline(&self) {
        self.0.text.insert("\n");
    }

    /// The edge of the element a step from `from` crosses.
    fn inside_or_edge(&self, from: usize, forward: bool) -> Option<usize> {
        if forward {
            self.starting_at(from).map(|e| e.end)
        } else {
            self.ending_at(from).map(|e| e.start)
        }
    }

    fn go(&self, to: usize) {
        self.0.text.set_selection(TextSelection::collapsed(to));
    }

    /// The selection grown to hold the elements it cuts (before a key that edits it).
    pub fn undo(&self) {
        self.0.text.undo();
        self.sync();
    }

    pub fn redo(&self) {
        self.0.text.redo();
        self.sync();
    }

    // ----------------------------------------------------------------------- mentions --

    /// The space the last `$skill` completion added, once, for the key that asks.
    pub fn take_skill_space(&self) -> Option<usize> {
        self.0.st.borrow_mut().skill_space.take()
    }

    /// Keeps the completion's space for the next key.
    pub fn keep_skill_space(&self, at: Option<usize>) {
        self.0.st.borrow_mut().skill_space = at;
    }

    /// The file searches the popup asked for since the last call, oldest first.
    pub fn take_file_asks(&self) -> Vec<FileSearchAsk> {
        std::mem::take(&mut *self.0.file_asks.borrow_mut())
    }

    /// The paths of the skills picked since the last call, for the usage file.
    pub fn take_used(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.used.borrow_mut())
    }

    // ------------------------------------------------------------------------- startup --

    /// Enter while the session starts: confirmed when it is text for the model (a command runs
    /// at once and takes the other path).
    pub fn confirm_startup(&self, starting: bool, provisional: bool) -> bool {
        let text = self.sent_text();
        if !starting || !codex_tui_core::threads::startup::confirms(&text) {
            return false;
        }
        let shell = self.shell();
        self.0.st.borrow_mut().confirmed = Some(Confirmed {
            text: Rc::from(text),
            shell,
            provisional,
        });
        self.0.changed.notify_listeners();
        true
    }

    pub fn is_confirmed(&self) -> bool {
        self.0.st.borrow().confirmed.is_some()
    }

    pub fn confirmed_provisional(&self) -> bool {
        self.0
            .st
            .borrow()
            .confirmed
            .as_ref()
            .is_some_and(|c| c.provisional)
    }

    /// The confirmation is withdrawn (`cancel_startup_submission`); whether there was one.
    pub fn clear_confirmed(&self) -> bool {
        let had = self.0.st.borrow_mut().confirmed.take().is_some();
        if had {
            self.0.changed.notify_listeners();
        }
        had
    }

    /// An edit of the draft withdraws the confirmation; a move of the caret keeps it. Whether it
    /// was withdrawn.
    pub fn sync_confirmed(&self) -> bool {
        let holds = {
            let st = self.0.st.borrow();
            let Some(confirmed) = &st.confirmed else {
                return false;
            };
            let sent = self.sent_text();
            self.shell() == confirmed.shell && sent == *confirmed.text
        };
        !holds && self.clear_confirmed()
    }

    /// The session is ready: the confirmed text, if the draft still holds it and it is no shell
    /// line; the confirmation is spent either way.
    pub fn take_confirmed(&self) -> Option<Rc<str>> {
        self.sync_confirmed();
        let confirmed = self.0.st.borrow_mut().confirmed.take()?;
        self.0.changed.notify_listeners();
        (!confirmed.shell).then_some(confirmed.text)
    }

    // ------------------------------------------------------------------------ sending --

    /// The text with every element's label replaced by its payload and where each stands in it
    /// (`expand_pending_pastes`); a shell draft has its `!` in front.
    fn expand(&self) -> (String, Vec<(Range<usize>, Element)>) {
        let text = self.0.text.text();
        let mut out = String::with_capacity(text.len() + 1);
        if self.shell() {
            out.push('!');
        }
        let (mut placed, mut at) = (Vec::new(), 0);
        for e in self.all() {
            out.push_str(&text[at..e.range.start]);
            let start = out.len();
            out.push_str(e.payload());
            placed.push((start..out.len(), e.clone()));
            at = e.range.end;
        }
        out.push_str(&text[at..]);
        (out, placed)
    }

    /// What a submit sends as text.
    pub fn sent_text(&self) -> String {
        self.expand().0
    }

    /// What a submit sends: the expanded text, the remote images above, the images the
    /// placeholders stand for in the order attached (each with its placeholder's range), and the
    /// tools the bound mentions name that the `catalog` lists (`prepare_submission_text`).
    pub fn message(&self, catalog: &[Mention]) -> UserMessage {
        let (text, placed) = self.expand();
        let bindings: Vec<ComposerBinding> = placed
            .iter()
            .filter_map(|(_, e)| match &e.what {
                What::Mention(binding) => binding.clone(),
                _ => None,
            })
            .collect();
        // an `@title` bound to a `thread://` path names a task
        let tasks: Vec<TaskRef> = placed
            .iter()
            .filter_map(|(range, e)| {
                let What::Mention(Some(binding)) = &e.what else {
                    return None;
                };
                let thread = binding.path.strip_prefix("thread://")?;
                Some(TaskRef {
                    range: range.clone(),
                    title: binding.mention.clone(),
                    thread: ThreadId::new(thread),
                })
            })
            .collect();
        let mut images: Vec<(u64, LocalImage)> = placed
            .iter()
            .filter_map(|(range, e)| match &e.what {
                What::Image(path) => Some((
                    e.born,
                    LocalImage {
                        path: (**path).clone(),
                        range: range.clone(),
                    },
                )),
                _ => None,
            })
            .collect();
        images.sort_by_key(|(seq, _)| *seq);
        UserMessage {
            text,
            images: images.into_iter().map(|(_, image)| image).collect(),
            remote_images: self.0.remote.urls(),
            mentions: tool_mentions(&bindings, catalog),
            tasks: tasks.into(),
        }
    }

    /// The draft as it was sent, as the history keeps it: the pastes expanded, the image
    /// placeholders kept. A paste that reads as `!cmd` only once expanded stays a paste, or Up
    /// would turn it into a shell command (`preserve_literal_paste`).
    pub fn sent_entry(&self) -> HistoryEntry {
        let (text, placed) = self.expand();
        let literal = !self.0.plain
            && text.trim().starts_with('!')
            && !(self.shell() || self.0.text.text().trim_start().starts_with('!'));
        if literal {
            return self.entry();
        }
        let mut entry = HistoryEntry::new(text);
        for (range, e) in placed {
            match &e.what {
                What::Image(path) => {
                    entry.text_elements.push(TextElement {
                        start: range.start,
                        end: range.end,
                        placeholder: Some(e.label.to_string()),
                    });
                    entry.local_image_paths.push((**path).clone());
                }
                What::Mention(Some(b)) => entry.mention_bindings.push(binding_of(b)),
                _ => {}
            }
        }
        entry.remote_image_urls = self.0.remote.urls();
        entry
    }

    /// The draft cleared after a submit (or a command that took it): no text, no element, no
    /// shell mode, no confirmation, and nothing left to undo.
    pub fn clear(&self) {
        let i = &self.0;
        i.busy.set(true);
        i.text.reset("");
        i.busy.set(false);
        {
            let mut st = i.st.borrow_mut();
            st.elements.clear();
            st.memo.clear();
            st.shell = false;
            st.confirmed = None;
            st.skill_space = None;
            st.seen = i.text.buffer();
        }
        i.changed.notify_listeners();
    }

    /// The draft of a stopped conversation, with the rows above it, forgotten.
    pub fn discard(&self) {
        self.0.remote.set(Vec::new());
        self.clear();
    }

    // ------------------------------------------------------------------------ recall --

    fn put_entry(&self, entry: &HistoryEntry, caret: Option<usize>) {
        let i = &self.0;
        let shell = !i.plain && entry.text.starts_with('!');
        let skip = usize::from(shell);
        let text = entry.text[skip..].to_owned();
        let mut elements = entry_elements(entry, &text, skip);
        i.busy.set(true);
        i.remote.set(entry.remote_image_urls.clone());
        // a recalled entry is put in, not typed: no step to undo
        i.text.reset(&text);
        i.busy.set(false);
        {
            let mut st = i.st.borrow_mut();
            for e in &mut elements {
                st.next_seq += 1;
                e.born = st.next_seq;
            }
            elements.sort_by_key(|e| e.range.start);
            st.elements = elements;
            st.memo.clear();
            st.shell = shell;
            st.seen = i.text.buffer();
            let text = i.text.text();
            Self::remember(&mut st, text);
        }
        let end = text.len();
        let at = caret.map_or(end, |c| c.saturating_sub(skip).min(end));
        i.text.set_selection(TextSelection::collapsed(at));
        i.changed.notify_listeners();
    }

    /// The draft as an entry (`clear_for_ctrl_c`): the text as it shows, `!` in front in shell
    /// mode, with its placeholders, the images and pastes they stand for, and the rows above.
    pub fn entry(&self) -> HistoryEntry {
        let skip = usize::from(self.shell());
        let text = self.0.text.text();
        let mut entry = HistoryEntry::new(if skip == 1 {
            format!("!{text}")
        } else {
            text.to_string()
        });
        for e in self.all() {
            entry.text_elements.push(TextElement {
                start: e.range.start + skip,
                end: e.range.end + skip,
                placeholder: Some(e.label.to_string()),
            });
            match &e.what {
                What::Image(path) => entry.local_image_paths.push((**path).clone()),
                What::Mention(Some(b)) => entry.mention_bindings.push(binding_of(b)),
                What::Mention(None) => {}
                What::Paste(payload) => entry
                    .pending_pastes
                    .push((e.label.to_string(), payload.to_string())),
            }
        }
        entry.remote_image_urls = self.0.remote.urls();
        entry
    }
}

// ------------------------------------------------------------------------ the neighbours --

impl Recall for DraftController {
    fn entry(&self) -> HistoryEntry {
        DraftController::entry(self)
    }

    fn caret(&self) -> usize {
        self.0.text.selection().extent_offset + usize::from(self.shell())
    }

    fn recall(&self, entry: &HistoryEntry, caret: Option<usize>) {
        self.put_entry(entry, caret);
    }
}

impl VimDraft for DraftController {
    fn elements(&self) -> Vec<Range<usize>> {
        DraftController::elements(self)
    }

    fn register(&self) -> Register {
        let st = self.0.st.borrow();
        Register {
            text: st.kill.text.clone(),
            kind: st.kill.kind,
        }
    }

    fn store_register(&self, range: Range<usize>, kind: RegisterKind) {
        self.keep(range, kind);
    }

    fn set_register_kind(&self, kind: RegisterKind) {
        self.0.st.borrow_mut().kill.kind = kind;
    }

    /// The register's elements stand where the engine put its text from `start`: the labels are
    /// there, the elements come back with them.
    fn paste_register_elements(&self, start: usize) {
        let kill = self.0.st.borrow().kill.clone();
        let text = self.0.text.text();
        let free = |range: &Range<usize>, all: &[Element]| {
            all.iter()
                .all(|o| o.range.end <= range.start || o.range.start >= range.end)
        };
        let mut st = self.0.st.borrow_mut();
        for e in kill.elements.iter().map(|e| e.moved(start as isize)) {
            if text.get(e.range.clone()) == Some(&*e.label) && free(&e.range, &st.elements) {
                st.next_seq += 1;
                let stamp = st.next_seq;
                st.elements.push(Element { born: stamp, ..e });
            }
        }
        st.elements.sort_by_key(|e| e.range.start);
        let remembered = st.elements.clone();
        drop(st);
        if !remembered.is_empty() {
            let mut st = self.0.st.borrow_mut();
            Self::remember(&mut st, text);
        }
        self.renumber();
    }

    fn editor(&self, action: EditorAction) -> bool {
        self.do_editor(action)
    }

    fn capture(&self) -> Rc<dyn Any> {
        let st = self.0.st.borrow();
        Rc::new((st.elements.clone(), st.shell))
    }

    fn restore(&self, captured: &dyn Any) {
        let Some((elements, shell)) = captured.downcast_ref::<(Vec<Element>, bool)>() else {
            return;
        };
        let i = &self.0;
        {
            let mut st = i.st.borrow_mut();
            st.elements = elements.clone();
            st.shell = *shell;
            st.seen = i.text.buffer();
        }
        i.changed.notify_listeners();
    }
}

impl Arrivals for DraftController {
    fn attach_image(&self, path: PathBuf) {
        DraftController::attach_image(self, path);
    }

    /// The external editor's text is the draft, the caret at its end: one step to undo.
    fn edited(&self, text: &str) {
        self.write(
            |t| {
                t.replace(0, t.text().len(), text);
                t.set_selection(TextSelection::collapsed(text.len()));
            },
            |_| {},
        );
    }
}

impl BurstHost for DraftController {
    fn paste(&self, text: &TextEditingController, pasted: &str) {
        if !DraftController::paste(self, pasted) {
            text.insert(pasted);
        }
    }

    fn slash_context(&self, text: &TextEditingController) -> bool {
        !self.0.plain && !self.shell() && text.text().starts_with('/')
    }
}

impl MentionHost for DraftController {
    fn elements(&self) -> Vec<Range<usize>> {
        DraftController::elements(self)
    }

    fn insert_element(
        &self,
        range: Range<usize>,
        text: &str,
        binding: Option<ComposerBinding>,
    ) -> Range<usize> {
        let start = range.start;
        self.put_at(range, text, What::Mention(binding));
        start..start + text.len()
    }

    fn attach_image(&self, range: Range<usize>, path: &str) -> bool {
        // the file as a terminal names a dropped one: quoted
        let file = shlex::try_quote(path).ok().and_then(|q| pasted_image(&q));
        let Some(file) = file.filter(|_| !self.0.plain) else {
            return false;
        };
        let start = range.start;
        self.write(
            |text| {
                text.replace(range.start, range.end, "");
                text.set_selection(TextSelection::collapsed(start));
            },
            |_| {},
        );
        DraftController::attach_image(self, file);
        true
    }

    fn picked(&self, pick: &MentionPick, space: Option<usize>) {
        if let Some(path) = &pick.usage {
            self.0.used.borrow_mut().push(path.clone());
        }
        let skill =
            matches!(&pick.action, PickAction::Element { text, .. } if text.starts_with('$'));
        self.keep_skill_space(space.filter(|_| skill));
    }

    fn ask(&self, ask: FileSearchAsk) {
        self.0.file_asks.borrow_mut().push(ask);
    }
}

// --------------------------------------------------------------------------- helpers --

fn binding_of(b: &ComposerBinding) -> MentionBinding {
    MentionBinding {
        sigil: b.sigil,
        mention: b.mention.clone(),
        path: b.path.clone(),
    }
}

/// The edge of `e` nearer to `offset` (the start on a tie).
fn nearer(e: &Range<usize>, offset: usize) -> usize {
    if offset - e.start <= e.end - offset {
        e.start
    } else {
        e.end
    }
}

/// The part of `a` that is not `b`'s: `(start, end in a, end in b)`.
fn changed(a: &str, b: &str) -> (usize, usize, usize) {
    let head = a
        .char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((i, _), _)| i);
    let tail = a[head..]
        .chars()
        .rev()
        .zip(b[head..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum::<usize>();
    (head, a.len() - tail, b.len() - tail)
}

/// The elements of a history entry in its `text` (without the `skip` bytes of a `!`): its
/// placeholders for the pastes and images they stand for, and its bound mentions.
fn entry_elements(entry: &HistoryEntry, text: &str, skip: usize) -> Vec<Element> {
    let mut images = entry.local_image_paths.iter();
    let mut elements = Vec::new();
    for e in &entry.text_elements {
        let (Some(start), Some(end)) = (e.start.checked_sub(skip), e.end.checked_sub(skip)) else {
            continue;
        };
        let Some(label) = text.get(start..end) else {
            continue;
        };
        // a task's `@title` is bound below, with the other mentions
        let task = label.starts_with('@')
            && entry.mention_bindings.iter().any(|b| {
                b.sigil == '@'
                    && valid_thread_path(&b.path).is_some()
                    && label.strip_prefix('@') == Some(b.mention.as_str())
            });
        if task {
            continue;
        }
        let paste = entry.pending_pastes.iter().find(|(p, _)| p == label);
        let what = if let Some((_, payload)) = paste {
            What::Paste(Rc::from(payload.as_str()))
        } else if let Some(path) = images.next() {
            What::Image(Rc::new(path.clone()))
        } else {
            continue;
        };
        elements.push(Element {
            range: start..end,
            label: Rc::from(label),
            what,
            born: 0,
        });
    }
    bind_mentions(text, entry, skip, &mut elements);
    elements
}

/// The mentions of an entry as elements (`bind_mentions_from_snapshot`): a task's where the
/// entry's elements hold its token, any other at the next place its token stands as a word of
/// its own; each after the one before.
fn bind_mentions(text: &str, entry: &HistoryEntry, skip: usize, elements: &mut Vec<Element>) {
    let mut from = 0;
    for b in &entry.mention_bindings {
        let token = format!("{}{}", b.sigil, b.mention);
        let range = if valid_thread_path(&b.path).is_some() {
            entry
                .text_elements
                .iter()
                .filter_map(|e| Some(e.start.checked_sub(skip)?..e.end.checked_sub(skip)?))
                .find(|r| r.start >= from && text.get(r.clone()) == Some(token.as_str()))
        } else {
            find_next_mention_token_range(text, &token, from)
        };
        let Some(range) = range else { continue };
        let taken = elements
            .iter()
            .any(|e| e.range.start < range.end && range.start < e.range.end);
        if !taken {
            elements.push(Element {
                range: range.clone(),
                label: Rc::from(token.as_str()),
                what: What::Mention(Some(ComposerBinding {
                    sigil: b.sigil,
                    mention: b.mention.clone(),
                    path: b.path.clone(),
                })),
                born: 0,
            });
        }
        from = range.end;
    }
}
