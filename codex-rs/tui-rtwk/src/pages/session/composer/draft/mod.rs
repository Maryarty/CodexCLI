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
//! When rtwk's `TextArea` and `TextField` take app `CaretStops` (`.caret_stops(..)`, row G12 of
//! rtwk-gaps.md) the atoms stop being state: where a `[Pasted text #1]`, `[Image #2]` or mention
//! is comes from the text, the caret and the deletes step over it as one stop, and `memo`,
//! `busy` and the moving of the caret out of an element go. What stays this controller's, in
//! `EditingKeys`, is the kill ring, the yank and shell mode's `!`.
//!
//! **Shell mode**: a `!` that stands first in the text leaves it and becomes the prompt; the entry
//! and the message put it back in front.
//!
//! The draft implements what its neighbours ask of it and nothing more: [`VimDraft`] (the
//! register, the elements, the editor's actions), [`BurstHost`] (what a paste is), [`MentionHost`]
//! (a pick becomes an element) and [`Recall`] (the draft as a history entry and back). Answers
//! for the page — the file searches and the skills used — are its [`asks`](DraftController::asks),
//! which `ComposerEffects` sends.
//!
//! Files: this one holds the state and what keeps it true (the elements, the kill ring, the
//! editor's actions, shell mode, the startup confirmation); `sending.rs` what the draft becomes
//! when it leaves (the message, the history entry, an entry put back); `hosts.rs` the neighbours'
//! traits.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::rc::Weak;
use std::time::Duration;

use rtwk::editing::TextBuffer;
use rtwk::editing::TextEditingController;
use rtwk::editing::TextSelection;
use rtwk::foundation::ChangeNotifier;
use rtwk::foundation::Listenable;
use rtwk::foundation::VoidCallback;

use codex_tui_core::kit::mentions::session::ComposerBinding;
use codex_tui_core::kit::paste::blockquote_paste;
use codex_tui_core::kit::paste::large_paste;
use codex_tui_core::kit::paste::sanitize_paste;
use codex_tui_core::kit::vim::EditorAction;
use codex_tui_core::kit::vim::RegisterKind;

use crate::l10n::Lang;
use crate::pages::session::composer::strings::Strings;
use crate::pages::session::composer::strings::table;
use crate::services::images::pasted_image;

use super::effects::Asks;
use super::images::RemoteImages;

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
    lang: Lang,
    st: RefCell<St>,
    /// Our own writes to the text are in progress: the listener leaves them to their author.
    busy: Cell<bool>,
    /// Shell-prefix absorption is deferred to the caller (Vim Replace mode must tell the engine
    /// before the `!` leaves the text).
    defer_shell: Cell<bool>,
    /// What the page is asked for: the file search, a skill's usage (`ComposerEffects`).
    asks: Asks,
    /// The last rejected start this draft took back (`accept_rejected_restore`).
    rejected: Cell<u64>,
    /// When the last key the oracle counts as typing reached the field (the app clock): an
    /// approval waits for the pause that follows it.
    keyed: Cell<Option<Duration>>,
    changed: ChangeNotifier,
}

/// The parts of one draft. Clones share them; it tells its listeners when the elements, the
/// shell mode or the confirmation change.
#[derive(Clone)]
pub struct DraftController(Rc<Inner>);

impl PartialEq for DraftController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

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
            lang,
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
            defer_shell: Cell::new(false),
            asks: Asks::default(),
            rejected: Cell::new(0),
            keyed: Cell::new(None),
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

    fn strings(&self) -> &'static Strings {
        table(self.0.lang)
    }

    pub fn is_plain(&self) -> bool {
        self.0.plain
    }

    /// A key that types reached the field at `at` (the app clock).
    pub fn keyed(&self, at: Duration) {
        self.0.keyed.set(Some(at));
    }

    /// When the last such key came.
    pub fn last_keyed(&self) -> Option<Duration> {
        self.0.keyed.get()
    }

    // ------------------------------------------------------------- following the text --

    /// Brings the elements in step with the text and the caret in step with the elements.
    fn sync(&self) {
        let i = &self.0;
        if i.busy.get() {
            return;
        }
        let now = i.text.buffer();
        let (cut, moved, prefixed) = {
            let mut st = i.st.borrow_mut();
            let before = std::mem::replace(&mut st.seen, now.clone());
            if TextBuffer::ptr_eq(&before, &now) {
                (false, false, false)
            } else {
                let had = st.elements.len();
                Self::follow(&mut st, &before, &now);
                (
                    st.elements.len() != had,
                    true,
                    Self::inserted_at_start(&before, &now),
                )
            }
        };
        let mut shell = false;
        // a `!` put at the start is the shell prompt; one a deletion leaves there is a character
        if prefixed
            && !i.plain
            && !i.defer_shell.get()
            && !i.st.borrow().shell
            && now.text().starts_with('!')
        {
            shell = true;
            self.absorb_shell();
        }
        // any text edit or caret move off the space ends a pending `$skill` completion space
        let selection = i.text.selection();
        if moved
            || i.st
                .borrow()
                .skill_space
                .is_some_and(|at| !selection.is_collapsed() || selection.extent_offset != at + 1)
        {
            i.st.borrow_mut().skill_space = None;
        }
        // the remote rows above the draft count too: they change with no edit of the text
        let renumbered = self.renumber();
        self.snap();
        // an edit withdraws the startup confirmation (it tells its own listeners)
        let withdrawn = moved && self.sync_confirmed();
        if (cut || shell || renumbered) && !withdrawn {
            i.changed.notify_listeners();
        }
    }

    /// Whether the change from `before` to `now` put text at the start of the draft.
    fn inserted_at_start(before: &TextBuffer, now: &TextBuffer) -> bool {
        if !now.text().starts_with('!') {
            return false;
        }
        let (start, _, new_end) = now
            .change_since(before)
            .unwrap_or_else(|| changed(&before.text(), &now.text()));
        start == 0 && new_end > 0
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
        let mut prefixed = false;
        {
            let mut st = i.st.borrow_mut();
            let before = std::mem::replace(&mut st.seen, now.clone());
            if !TextBuffer::ptr_eq(&before, &now) {
                prefixed = Self::inserted_at_start(&before, &now);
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
        // a yank at the start puts the `!` there as typing does
        if prefixed && !i.plain && !i.st.borrow().shell {
            self.absorb_shell();
        }
        self.renumber();
        self.snap();
        // an edit of ours withdraws the startup confirmation as the listener's sync does
        self.sync_confirmed();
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
        Self::next_paste_label(&self.all(), &base)
    }

    /// The next unused paste label for `base` (`[Pasted Content N chars]`) among `elements`.
    fn next_paste_label(elements: &[Element], base: &str) -> String {
        let prefix = format!("{base} #");
        let top = elements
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
            base.to_owned()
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

    /// Whether `ch` is eligible skill-completion punctuation at the current caret, without
    /// consuming the pending space (so the paste-burst detector can hold non-ASCII punctuation
    /// like `。` until it is classified as typing vs a paste burst).
    pub fn has_skill_punctuation(&self, ch: char) -> bool {
        let Some(at) = self.0.st.borrow().skill_space else {
            return false;
        };
        let i = &self.0;
        let selection = i.text.selection();
        ",.;:!?)]}。，、！？》".contains(ch)
            && selection.is_collapsed()
            && selection.extent_offset == at + 1
            && i.text.text().get(at..at + 1) == Some(" ")
    }

    /// Punctuation typed right after a `$skill` completion replaces the trailing space the
    /// completion added (`skill_completion_space_for_char`). `false`: nothing changed.
    pub fn apply_skill_punctuation(&self, ch: char) -> bool {
        let Some(at) = self.take_skill_space() else {
            return false;
        };
        let i = &self.0;
        let selection = i.text.selection();
        if !",.;:!?)]}。，、！？》".contains(ch)
            || !selection.is_collapsed()
            || selection.extent_offset != at + 1
            || i.text.text().get(at..at + 1) != Some(" ")
        {
            return false;
        }
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        i.text.replace(at, at + 1, s);
        true
    }

    /// What the draft asks of the page: the file search the popup wants, a picked skill's usage.
    pub fn asks(&self) -> Asks {
        self.0.asks.clone()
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
        // what is read of the confirmation is let go before the text is: its sync borrows the state
        let Some((shell, text)) = self
            .0
            .st
            .borrow()
            .confirmed
            .as_ref()
            .map(|confirmed| (confirmed.shell, confirmed.text.clone()))
        else {
            return false;
        };
        let holds = self.shell() == shell && self.sent_text() == *text;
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
}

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
mod hosts;
mod sending;
