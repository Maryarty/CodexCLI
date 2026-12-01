//! What a draft is beyond its text: the atomic elements (large pastes, images, bound mentions),
//! the kill ring (which is Vim's register too), shell mode and the startup confirmation. One
//! [`DraftController`] per thread (mod.rs: `draft`); the text, its caret, selection and ordinary
//! undo are the `TextEditingController`'s, the controller only keeps its own parts in step.
//!
//! **Elements** are computed from the text against the draft's registered atom labels (large
//! pastes, attached images, bound mentions): [`AtomStops`] wraps the field's own `CaretStops` via
//! `TextArea::caret_stops` so the caret, selection, Backspace and Delete step over an atom whole,
//! and an undo that brings a placeholder back into the text finds its payload immediately with no
//! cached offsets or undo memo. The numbering of the images follows the remote rows above the
//! draft (`remote.listenable()`).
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
//! Files: this one holds the state, [`AtomStops`], the kill ring, shell mode and the startup
//! confirmation; `sending.rs` what the draft becomes when it leaves (the message, the history
//! entry, an entry put back); `hosts.rs` the neighbours' traits.

use std::cell::Cell;
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::rc::Weak;
use std::time::Duration;

use rtwk::editing::CaretStops;
use rtwk::editing::TextBuffer;
use rtwk::editing::TextEditingController;
use rtwk::editing::TextSelection;
use rtwk::editing::editing_key;
use rtwk::focus::KeyPress;
use rtwk::foundation::ChangeNotifier;
use rtwk::foundation::Listenable;
use rtwk::foundation::VoidCallback;

use codex_tui_core::keymap::fixed::FIELD_DELETE_BACKWARD;
use codex_tui_core::keymap::fixed::FIELD_DELETE_FORWARD;
use codex_tui_core::keymap::fixed::FIELD_LEFT;
use codex_tui_core::keymap::fixed::FIELD_RIGHT;
use codex_tui_core::keymap::fixed::FIELD_WORD_LEFT;
use codex_tui_core::keymap::fixed::FIELD_WORD_RIGHT;
use codex_tui_core::kit::mentions::session::ComposerBinding;
use codex_tui_core::kit::paste::blockquote_paste;
use codex_tui_core::kit::paste::large_paste;
use codex_tui_core::kit::paste::sanitize_paste;
use codex_tui_core::kit::vim::EditorAction;
use codex_tui_core::kit::vim::RegisterKind;

use crate::keymap::press_for;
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

/// A registered atom payload: its label in the draft text, what it stands for, and attach order.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Atom {
    label: Rc<str>,
    what: What,
    born: u64,
}

/// Scans `text` for non-overlapping occurrences of the registered `atoms`, picking the earliest
/// match and breaking ties by longest label.
fn scan(text: &str, atoms: &[Atom]) -> Vec<Element> {
    if text.is_empty() || atoms.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let mut best: Option<(usize, usize, &Atom)> = None;
        for atom in atoms {
            if atom.label.is_empty() {
                continue;
            }
            if let Some(rel) = text[pos..].find(&*atom.label) {
                let start = pos + rel;
                let len = atom.label.len();
                let better = match best {
                    None => true,
                    Some((bstart, blen, _)) => start < bstart || (start == bstart && len > blen),
                };
                if better {
                    best = Some((start, len, atom));
                }
            }
        }
        let Some((start, len, atom)) = best else {
            break;
        };
        out.push(Element {
            range: start..start + len,
            label: atom.label.clone(),
            what: atom.what.clone(),
            born: atom.born,
        });
        pos = start + len;
    }
    out
}

/// Registers `atom` in `atoms`, replacing any earlier entry for the same label.
fn register(atoms: &mut Vec<Atom>, atom: Atom) {
    if let Some(existing) = atoms.iter_mut().find(|a| a.label == atom.label) {
        *existing = atom;
    } else {
        atoms.push(atom);
    }
}

// ------------------------------------------------------------------------- caret stops --

/// A `CaretStops` layer over the field's own stops that treats the draft's atoms (`[Pasted Content
/// ...]`, `[Image #n]`, bound mentions) as single stops, computed directly from the text.
pub struct AtomStops {
    own: Rc<dyn CaretStops>,
    draft: DraftController,
}

impl AtomStops {
    pub fn new(own: Rc<dyn CaretStops>, draft: DraftController) -> AtomStops {
        AtomStops { own, draft }
    }

    /// Moves `to` (reached from `from`) out of any atom it fell strictly inside, in the direction
    /// of travel.
    fn out(&self, text: &TextBuffer, from: usize, to: usize) -> usize {
        let all = text.text();
        let Some(atom) = self.draft.inside_in(&all, to) else {
            return to;
        };
        if to < from {
            atom.start
        } else if to > from {
            atom.end
        } else {
            nearer(&atom, to)
        }
    }
}

impl CaretStops for AtomStops {
    fn inner(&self) -> Option<&dyn CaretStops> {
        Some(&*self.own)
    }

    fn left(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.left(text, offset))
    }

    fn right(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.right(text, offset))
    }

    fn word_left(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.word_left(text, offset))
    }

    fn word_right(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.word_right(text, offset))
    }

    fn selection_left(&self, text: &TextBuffer, selection: TextSelection) -> usize {
        let to = self.own.selection_left(text, selection);
        self.draft
            .inside_in(&text.text(), to)
            .map_or(to, |e| e.start)
    }

    fn selection_right(&self, text: &TextBuffer, selection: TextSelection) -> usize {
        let to = self.own.selection_right(text, selection);
        self.draft.inside_in(&text.text(), to).map_or(to, |e| e.end)
    }

    fn character_before(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.character_before(text, offset))
    }

    fn character_after(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.character_after(text, offset))
    }

    fn word_before(&self, text: &TextBuffer, offset: usize, blank_delimited: bool) -> usize {
        self.out(
            text,
            offset,
            self.own.word_before(text, offset, blank_delimited),
        )
    }

    fn word_after(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.word_after(text, offset))
    }

    fn line_start(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.line_start(text, offset))
    }

    fn line_end(&self, text: &TextBuffer, offset: usize) -> usize {
        self.out(text, offset, self.own.line_end(text, offset))
    }

    fn row_target(&self, text: &TextBuffer, from: usize, to: usize) -> usize {
        let to = self.own.row_target(text, from, to);
        self.draft
            .inside_in(&text.text(), to)
            .map_or(to, |e| nearer(&e, to))
    }
}

/// Logical-line stops used when running an editing key outside `TextArea` (chords, Vim Insert,
/// Emacs aliases not bound by rtwk's field).
struct DraftLineStops;

impl CaretStops for DraftLineStops {
    fn line_start(&self, text: &TextBuffer, offset: usize) -> usize {
        text.line_start(text.line_of(offset))
    }

    fn line_end(&self, text: &TextBuffer, offset: usize) -> usize {
        text.line_end(text.line_of(offset))
    }
}

// --------------------------------------------------------------------------- the state --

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
    atoms: Vec<Atom>,
    /// The last text buffer observed by `sync`, to tell an insertion at offset 0 from a deletion.
    seen: TextBuffer,
    /// How many active atoms stood in `seen`, so removing or breaking one notifies listeners.
    active_count: usize,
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
    /// Shell-prefix absorption is deferred to the caller (Vim Replace mode must tell the engine
    /// before the `!` leaves the text, and restored drafts keep a literal leading `!`).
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
                atoms: Vec::new(),
                seen: text.buffer(),
                active_count: 0,
                next_seq: 0,
                kill: Kill::default(),
                shell: false,
                confirmed: None,
                skill_space: None,
            }),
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

    /// `AtomStops` over logical-line stops, for editing actions run outside `TextArea`.
    pub fn stops(&self) -> AtomStops {
        AtomStops::new(Rc::new(DraftLineStops), self.clone())
    }

    // ------------------------------------------------------------- following the text --

    /// Keeps shell mode, image numbering, skill-space and startup confirmation in step with text.
    fn sync(&self) {
        let i = &self.0;
        let now = i.text.buffer();
        let (cut, moved, prefixed, emptiness_changed) = {
            let mut st = i.st.borrow_mut();
            let before = std::mem::replace(&mut st.seen, now.clone());
            if TextBuffer::ptr_eq(&before, &now) {
                (false, false, false, false)
            } else {
                let count = scan(&now.text(), &st.atoms).len();
                let prev = std::mem::replace(&mut st.active_count, count);
                (
                    count != prev,
                    true,
                    Self::inserted_at_start(&before, &now),
                    before.text().is_empty() != now.text().is_empty(),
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
        // an edit withdraws the startup confirmation (it tells its own listeners)
        let withdrawn = moved && self.sync_confirmed();
        if (cut || shell || renumbered || emptiness_changed) && !withdrawn {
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

    /// Runs `f` without absorbing a leading `!` into shell mode (for restored literal drafts).
    fn without_shell_absorb<R>(&self, f: impl FnOnce() -> R) -> R {
        let was = self.0.defer_shell.replace(true);
        let out = f();
        self.0.defer_shell.set(was);
        out
    }

    /// A `!` that stands first leaves the text and is the prompt.
    fn absorb_shell(&self) {
        let i = &self.0;
        let selection = i.text.selection();
        i.st.borrow_mut().shell = true;
        i.text.replace(0, 1, "");
        i.text.set_selection(TextSelection::new(
            selection.base_offset.saturating_sub(1),
            selection.extent_offset.saturating_sub(1),
        ));
    }

    // ------------------------------------------------------------------- the elements --

    /// The ranges of the atomic elements in the current text, in order.
    pub fn elements(&self) -> Vec<Range<usize>> {
        self.all().into_iter().map(|e| e.range).collect()
    }

    /// The elements present in the current text, in order.
    pub fn all(&self) -> Vec<Element> {
        let text = self.0.text.text();
        scan(&text, &self.0.st.borrow().atoms)
    }

    /// Scans `line` for registered atomic elements, returning `(byte_range, is_plugin_at_mention)`.
    pub fn styled_elements(&self, line: &str) -> Vec<(Range<usize>, bool)> {
        let st = self.0.st.borrow();
        if st.atoms.is_empty() || line.is_empty() {
            return Vec::new();
        }
        scan(line, &st.atoms)
            .into_iter()
            .map(|e| {
                let plugin_at = matches!(&e.what, What::Mention(Some(b)) if b.path.starts_with("plugin://"))
                    && e.label.starts_with('@');
                (e.range, plugin_at)
            })
            .collect()
    }

    /// The element in `text` that holds `offset` strictly inside it.
    fn inside_in(&self, text: &str, offset: usize) -> Option<Range<usize>> {
        scan(text, &self.0.st.borrow().atoms)
            .into_iter()
            .find(|e| e.range.start < offset && offset < e.range.end)
            .map(|e| e.range)
    }

    /// Aligns a pointer-placed caret or selection with atom boundaries (rtwk's `caret_stops`
    /// applies to keyboard navigation and deletes, not mouse clicks/double-clicks/drags).
    pub fn align_pointer_selection(&self) {
        let i = &self.0;
        if i.st.borrow().atoms.is_empty() {
            return;
        }
        let text = i.text.text();
        let selection = i.text.selection();
        let aligned = if selection.is_collapsed() {
            match self.inside_in(&text, selection.extent_offset) {
                Some(e) => TextSelection::collapsed(nearer(&e, selection.extent_offset)),
                None => selection,
            }
        } else {
            let (from, to) = (selection.start(), selection.end());
            let from = self.inside_in(&text, from).map_or(from, |e| e.start);
            let to = self.inside_in(&text, to).map_or(to, |e| e.end);
            if selection.base_offset <= selection.extent_offset {
                TextSelection::new(from, to)
            } else {
                TextSelection::new(to, from)
            }
        };
        if aligned != selection {
            i.text.set_selection(aligned);
        }
    }

    /// `range` grown to hold any atoms in the current text that it cuts.
    fn grown(&self, range: Range<usize>) -> Range<usize> {
        let text = self.0.text.text();
        let atoms = scan(&text, &self.0.st.borrow().atoms);
        let start = atoms
            .iter()
            .find(|e| e.range.start < range.start && range.start < e.range.end)
            .map_or(range.start, |e| e.range.start);
        let end = atoms
            .iter()
            .find(|e| e.range.start < range.end && range.end < e.range.end)
            .map_or(range.end, |e| e.range.end);
        start..end
    }

    /// `label` for `what` in place of the selection, the caret after it.
    fn put(&self, label: &str, what: What) {
        let at = self.0.text.selection().start();
        self.put_at(at..self.0.text.selection().end(), label, what);
    }

    fn put_at(&self, range: Range<usize>, label: &str, what: What) {
        let label: Rc<str> = Rc::from(label);
        {
            let mut st = self.0.st.borrow_mut();
            st.next_seq += 1;
            let born = st.next_seq;
            register(
                &mut st.atoms,
                Atom {
                    label: label.clone(),
                    what,
                    born,
                },
            );
        }
        self.0.text.replace(range.start, range.end, &label);
        self.0.changed.notify_listeners();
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
        let text = i.text.text();
        let elements = scan(&text, &i.st.borrow().atoms);
        let mut order: Vec<usize> = (0..elements.len())
            .filter(|&k| matches!(elements[k].what, What::Image(_)))
            .collect();
        order.sort_by_key(|&k| (elements[k].born, elements[k].range.start));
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
        let first = want.iter().position(Option::is_some).unwrap_or(0);
        let last = want.iter().rposition(Option::is_some).unwrap_or(first);
        let span_start = elements[first].range.start;
        let span_end = elements[last].range.end;
        let mut replacement = String::new();
        let mut cursor = span_start;
        let mut delta = 0isize;
        let mut shifts: Vec<(usize, isize)> = Vec::new();
        for (k, (e, label)) in elements.iter().zip(&want).enumerate() {
            if k < first || k > last {
                continue;
            }
            if let Some(label) = label {
                replacement.push_str(&text[cursor..e.range.start]);
                replacement.push_str(label);
                cursor = e.range.end;
                delta += label.len() as isize - e.range.len() as isize;
                shifts.push((e.range.end, delta));
            }
        }
        replacement.push_str(&text[cursor..span_end]);
        let selection = i.text.selection();
        let after = |offset: usize| {
            let by = shifts
                .iter()
                .rev()
                .find(|(end, _)| *end <= offset)
                .map_or(0, |(_, d)| *d);
            offset.saturating_add_signed(by)
        };
        // Update image labels in the registry before replacing in `text` so the re-entrant
        // listener finds every image already numbered and stops.
        {
            let mut st = i.st.borrow_mut();
            st.atoms.retain(|a| !matches!(a.what, What::Image(_)));
            for (rank, &k) in order.iter().enumerate() {
                let label = Rc::from(self.strings().image(remote + rank + 1));
                st.atoms.push(Atom {
                    label,
                    what: elements[k].what.clone(),
                    born: elements[k].born,
                });
            }
        }
        i.text.replace(span_start, span_end, &replacement);
        i.text.set_selection(TextSelection::new(
            after(selection.base_offset),
            after(selection.extent_offset),
        ));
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
        self.0.text.replace(range.start, range.end, "");
    }

    /// Kills the word before the caret into the kill ring.
    pub fn kill_backward_word(&self) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        self.kill(
            buffer.word_start_before(at, false)..at,
            RegisterKind::default(),
        );
        at > 0
    }

    /// Kills the word after the caret into the kill ring.
    pub fn kill_forward_word(&self) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        let len = buffer.len();
        self.kill(at..buffer.word_end_after(at, false), RegisterKind::default());
        at < len
    }

    /// Kills from the start of the line (or the preceding newline at BOL) to the caret.
    pub fn kill_line_start(&self) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        let bol = buffer.line_start(buffer.line_of(at));
        let kind = RegisterKind::default();
        if at == bol {
            self.kill(bol.saturating_sub(1)..bol, kind);
            bol > 0
        } else {
            self.kill(bol..at, kind);
            true
        }
    }

    /// Kills from the caret to the end of the line (or the trailing newline at EOL).
    pub fn kill_line_end(&self) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        let len = buffer.len();
        let eol = buffer.line_end(buffer.line_of(at));
        let kind = RegisterKind::default();
        if at == eol {
            self.kill(at..(eol + 1).min(len), kind);
            at < len
        } else {
            self.kill(at..eol, kind);
            true
        }
    }

    /// Kills the whole current line (including its trailing newline) linewise into the kill ring.
    pub fn kill_whole_line(&self) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        let len = buffer.len();
        let line = buffer.line_of(at);
        let (bol, eol) = (buffer.line_start(line), buffer.line_end(line));
        self.kill(bol..(eol + 1).min(len), RegisterKind::Linewise);
        len > 0
    }

    /// The last kill goes back at the caret, its elements whole; `false` with nothing killed.
    pub fn yank(&self) -> bool {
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
        let existing = self.all();
        let mut insert_text = kill.text.clone();
        let mut new_atoms = Vec::new();
        let mut shift = 0isize;
        let mut active_for_paste = existing;
        let mut next_seq = self.0.st.borrow().next_seq;
        for e in &kill.elements {
            let from = e.range.start.saturating_add_signed(shift);
            let to = e.range.end.saturating_add_signed(shift);
            let label: Rc<str> = match &e.what {
                What::Paste(_) => {
                    let already = active_for_paste.iter().any(|o| o.label == e.label);
                    if already {
                        let base = e
                            .label
                            .rsplit_once(" #")
                            .filter(|(_, n)| n.parse::<usize>().is_ok())
                            .map_or(&*e.label, |(base, _)| base);
                        Rc::from(Self::next_paste_label(&active_for_paste, base))
                    } else {
                        e.label.clone()
                    }
                }
                _ => e.label.clone(),
            };
            if *label != *e.label && insert_text.get(from..to) == Some(&*e.label) {
                insert_text.replace_range(from..to, &label);
                shift += label.len() as isize - e.label.len() as isize;
            }
            next_seq += 1;
            let born = next_seq;
            active_for_paste.push(Element {
                range: 0..label.len(),
                label: label.clone(),
                what: e.what.clone(),
                born,
            });
            new_atoms.push(Atom {
                label,
                what: e.what.clone(),
                born,
            });
        }
        {
            let mut st = self.0.st.borrow_mut();
            st.next_seq = next_seq;
            for atom in new_atoms {
                register(&mut st.atoms, atom);
            }
        }
        self.0.text.replace(range.start, range.end, &insert_text);
        self.renumber();
        self.0.changed.notify_listeners();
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

    // -------------------------------------------------------------- editing primitives --

    /// Runs a standard rtwk editing key against `AtomStops` (for Emacs aliases not bound by
    /// `TextArea`, completed chords, and Vim Insert actions).
    pub fn run_field_key(&self, key: KeyPress) -> bool {
        let stops = self.stops();
        editing_key(&self.0.text, key, &|_| {}, &stops, false, None)
    }

    /// Runs one of the 16 editor actions on the draft (`AtomStops` for moves/deletes, kill ring
    /// for kills/yank, shell exit on Backspace at offset 0). Shared by `EditKeys`, `EditorChords`,
    /// and `VimDraft::editor`.
    pub fn apply_editor_action(&self, action: EditorAction) -> bool {
        let selection = self.0.text.selection();
        let at = selection.extent_offset;
        let field = |id| press_for(id).is_some_and(|key| self.run_field_key(key));
        match action {
            EditorAction::DeleteBackward if selection.is_collapsed() && at == 0 => {
                self.set_shell(false)
            }
            EditorAction::DeleteBackward => {
                let before = self.0.text.text().len();
                field(FIELD_DELETE_BACKWARD) && self.0.text.text().len() != before
            }
            EditorAction::DeleteForward => {
                let before = self.0.text.text().len();
                field(FIELD_DELETE_FORWARD) && self.0.text.text().len() != before
            }
            EditorAction::DeleteBackwardWord => self.kill_backward_word(),
            EditorAction::DeleteForwardWord => self.kill_forward_word(),
            EditorAction::KillLineStart => self.kill_line_start(),
            EditorAction::KillLine => self.kill_whole_line(),
            EditorAction::KillLineEnd => self.kill_line_end(),
            EditorAction::Yank => self.yank(),
            EditorAction::MoveLeft => field(FIELD_LEFT),
            EditorAction::MoveRight => field(FIELD_RIGHT),
            EditorAction::MoveUp => self.move_line_vertical(true),
            EditorAction::MoveDown => self.move_line_vertical(false),
            EditorAction::MoveWordLeft => field(FIELD_WORD_LEFT),
            EditorAction::MoveWordRight => field(FIELD_WORD_RIGHT),
            EditorAction::MoveLineStart { move_up_at_bol } => {
                self.move_line_edge(false, move_up_at_bol)
            }
            EditorAction::MoveLineEnd { move_down_at_eol } => {
                self.move_line_edge(true, move_down_at_eol)
            }
        }
    }

    /// Moves the caret one logical line up or down, landing outside any atom via `AtomStops`.
    pub fn move_line_vertical(&self, up: bool) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        let line = buffer.line_of(at);
        if (up && line == 0) || (!up && line + 1 >= buffer.line_count()) {
            return false;
        }
        let target = if up { line - 1 } else { line + 1 };
        let bol = buffer.line_start(line);
        let column = std::iter::successors(Some(bol), |&p| Some(buffer.character_end_after(p)))
            .take_while(|&p| p < at)
            .count();
        let (start, end) = (buffer.line_start(target), buffer.line_end(target));
        let raw = (0..column).fold(start, |p, _| buffer.character_end_after(p).min(end));
        let to = self.stops().row_target(&buffer, at, raw);
        self.0.text.set_selection(TextSelection::collapsed(to));
        true
    }

    /// Moves the caret to the start or end of its line, optionally crossing to the neighbouring
    /// line when already at that edge (Ctrl+A / Ctrl+E in Emacs/Vim).
    pub fn move_line_edge(&self, end: bool, across_lines: bool) -> bool {
        let buffer = self.0.text.buffer();
        let at = self.0.text.selection().extent_offset;
        let line = buffer.line_of(at);
        let to = if end {
            let eol = buffer.line_end(line);
            if at == eol && across_lines && line + 1 < buffer.line_count() {
                buffer.line_end(line + 1)
            } else {
                eol
            }
        } else {
            let bol = buffer.line_start(line);
            if at == bol && across_lines && line > 0 {
                buffer.line_start(line - 1)
            } else {
                bol
            }
        };
        self.0.text.set_selection(TextSelection::collapsed(to));
        true
    }

    /// Whether the caret is collapsed at byte offset 0.
    pub fn text_selection_at_start(&self) -> bool {
        let sel = self.0.text.selection();
        sel.is_collapsed() && sel.extent_offset == 0
    }

    /// A line break at the caret (`editor.insert_newline`).
    pub fn newline(&self) {
        self.0.text.insert("\n");
    }

    /// Steps undo on the draft's controller; atoms are recomputed from the restored text.
    pub fn undo(&self) {
        self.0.text.undo();
    }

    pub fn redo(&self) {
        self.0.text.redo();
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

mod hosts;
mod sending;
