//! What a draft becomes when it leaves the field: the message a submit sends, the entry the
//! history keeps, and the draft rebuilt from an entry (`DraftController`'s `impl`, in its own
//! file by responsibility; the state is the parent's).

use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::TextSelection;

use codex_tui_core::commands::parse_slash_name;
use codex_tui_core::data::mention::Mention;
use codex_tui_core::data::task::valid_thread_path;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::kit::history::HistoryEntry;
use codex_tui_core::kit::history::MentionBinding;
use codex_tui_core::kit::history::TextElement;
use codex_tui_core::kit::mentions::rebind::find_next_mention_token_range;
use codex_tui_core::kit::mentions::session::ComposerBinding;
use codex_tui_core::kit::mentions::tool_mentions;
use codex_tui_core::threads::LocalImage;
use codex_tui_core::threads::TaskRef;
use codex_tui_core::threads::UserMessage;

use super::Atom;
use super::DraftController;
use super::Element;
use super::What;
use super::register;
use super::scan;

impl DraftController {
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

    /// Where the offset `caret` of the field's text stands in `sent_text()`: a placeholder before
    /// it stands for its payload, and a shell draft has its `!` in front.
    pub fn sent_offset(&self, caret: usize) -> usize {
        let shift: isize = self
            .all()
            .iter()
            .filter(|e| e.range.end <= caret)
            .map(|e| e.payload().len() as isize - e.range.len() as isize)
            .sum();
        (caret as isize + shift).max(0) as usize + usize::from(self.shell())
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
    /// remote image, no shell mode, no confirmation, and nothing left to undo.
    pub fn clear(&self) {
        let i = &self.0;
        {
            let mut st = i.st.borrow_mut();
            st.atoms.clear();
            st.active_count = 0;
            st.shell = false;
            st.confirmed = None;
            st.skill_space = None;
        }
        i.remote.set(Vec::new());
        i.text.reset("");
        i.st.borrow_mut().seen = i.text.buffer();
        i.changed.notify_listeners();
    }

    // ------------------------------------------------------------------------ recall --

    pub(super) fn put_entry(&self, entry: &HistoryEntry, caret: Option<usize>) {
        let shell = !self.0.plain && entry.text.starts_with('!');
        self.put_as(entry, shell, caret);
    }

    /// `entry` is the draft; `shell`: its leading `!` is shell mode (else it is text).
    pub(super) fn put_as(&self, entry: &HistoryEntry, shell: bool, caret: Option<usize>) {
        let i = &self.0;
        let skip = usize::from(shell);
        let text = entry.text[skip..].to_owned();
        let elements = entry_elements(entry, &text, skip);
        {
            let mut st = i.st.borrow_mut();
            st.atoms.clear();
            st.shell = shell;
        }
        i.remote.set(entry.remote_image_urls.clone());
        {
            let mut st = i.st.borrow_mut();
            for e in elements {
                st.next_seq += 1;
                let born = st.next_seq;
                register(
                    &mut st.atoms,
                    Atom {
                        label: e.label,
                        what: e.what,
                        born,
                    },
                );
            }
        }
        // a recalled entry is put in, not typed: no step to undo, and a literal `!` stays literal
        self.without_shell_absorb(|| i.text.reset(&text));
        {
            let mut st = i.st.borrow_mut();
            st.seen = i.text.buffer();
            st.active_count = scan(&text, &st.atoms).len();
        }
        let end = text.len();
        let at = caret.map_or(end, |c| c.saturating_sub(skip).min(end));
        i.text.set_selection(TextSelection::collapsed(at));
        i.changed.notify_listeners();
    }

    /// A message the thread gave back is the draft; its leading `!` is literal in this route
    /// (the sender's text, not a shell line). The images are numbered again after the rows above.
    pub fn restore(&self, entry: &HistoryEntry) {
        self.put_as(entry, false, None);
        self.renumber();
        self.0.changed.notify_listeners();
    }

    /// Claims a rejected start for this retained draft before it changes: a start already taken
    /// is not taken twice.
    pub fn accept_rejected_restore(&self, seq: u64) -> bool {
        if self.0.rejected.get() >= seq {
            return false;
        }
        self.0.rejected.set(seq);
        true
    }

    /// A rejected submission goes before the current edit, its text, elements and remote images
    /// kept, the selection (a selected remote row too) where it was in the draft.
    pub fn prepend_rejected(&self, entry: &HistoryEntry) {
        let i = &self.0;
        let selection = i.text.selection();
        let selected = i
            .remote
            .selected()
            .filter(|_| selection.is_collapsed() && selection.extent_offset == 0);
        let current = i.text.text();
        let shell = self.shell();
        if current.is_empty() && !shell && i.remote.is_empty() {
            self.restore(entry);
            return;
        }
        let mut urls = entry.remote_image_urls.clone();
        urls.extend(i.remote.urls());
        let remote_count = urls.len();

        // Renumber the entry's images and the draft's retained images into disjoint final labels
        // before joining both strings, so two `[Image #1]` labels never collide.
        let mut entry_elems = entry_elements(entry, &entry.text, 0);
        let mut retained = self.all();
        retained.sort_by_key(|e| e.range.start);

        let mut next_image = remote_count;
        let entry_text = rewrite_images(&entry.text, &mut entry_elems, &mut next_image, |n| {
            self.strings().image(n)
        })
        .0;

        // Order retained images by their original attach order for numbering.
        let mut ret_img_order: Vec<usize> = (0..retained.len())
            .filter(|&k| matches!(retained[k].what, What::Image(_)))
            .collect();
        ret_img_order.sort_by_key(|&k| retained[k].born);
        let mut ret_labels: Vec<Option<String>> = vec![None; retained.len()];
        for k in ret_img_order {
            next_image += 1;
            let label = self.strings().image(next_image);
            if *retained[k].label != *label {
                ret_labels[k] = Some(label);
            }
        }
        let (current_text, ret_shifts) =
            apply_rewrites(&current, &mut retained, &ret_labels);
        let adjust_ret = |offset: usize| {
            let by = ret_shifts
                .iter()
                .rev()
                .find(|(end, _)| *end <= offset)
                .map_or(0, |(_, d)| *d);
            offset.saturating_add_signed(by)
        };

        let mut full = entry_text;
        if !full.is_empty() && (!current_text.is_empty() || shell) {
            full.push('\n');
        }
        if shell {
            full.push('!');
        }
        let offset = full.len();
        full.push_str(&current_text);

        // Register all final atoms (recovered first, then retained in attach order).
        retained.sort_by_key(|e| e.born);
        {
            let mut st = i.st.borrow_mut();
            st.atoms.clear();
            st.shell = false;
            st.skill_space = st.skill_space.map(|at| adjust_ret(at) + offset);
        }
        i.remote.set(urls);
        {
            let mut st = i.st.borrow_mut();
            for e in entry_elems.into_iter().chain(retained) {
                st.next_seq += 1;
                let born = st.next_seq;
                register(
                    &mut st.atoms,
                    Atom {
                        label: e.label,
                        what: e.what,
                        born,
                    },
                );
            }
        }
        self.without_shell_absorb(|| i.text.set_text(&full));
        {
            let mut st = i.st.borrow_mut();
            st.seen = i.text.buffer();
            st.active_count = scan(&full, &st.atoms).len();
        }
        i.text.set_selection(TextSelection::new(
            offset + adjust_ret(selection.base_offset),
            offset + adjust_ret(selection.extent_offset),
        ));
        if let Some(row) = selected {
            i.remote.select(Some(entry.remote_image_urls.len() + row));
        }
        i.changed.notify_listeners();
    }

    /// Answers recovered after a turn ended, joined to the draft (`append_recovered_drafts`): a
    /// `!` or `/command` the draft begins with is escaped by a `\` so the draft is a prompt; the
    /// answer follows a blank line at the end, as a placeholder when it is large. The caller makes
    /// it one edit (the paste burst flushed, Vim's step).
    pub fn append_recovered(&self, drafts: &str) {
        let i = &self.0;
        let text = i.text.text();
        let slash = !i.plain
            && !text.starts_with(' ')
            && text.trim().starts_with('/')
            && parse_slash_name(text.trim_start()).is_none_or(|(name, _, _)| !name.contains('/'));
        if self.shell() {
            self.set_shell(false);
            i.text.replace(0, 0, "\\!");
        } else if slash {
            let at = text.len() - text.trim_start().len();
            i.text.replace(at, at, "\\");
        }
        i.text
            .set_selection(TextSelection::collapsed(i.text.text().len()));
        if !i.text.text().is_empty() {
            i.text.insert("\n\n");
        }
        match super::large_paste(drafts) {
            Some(chars) => {
                let label = self.paste_label(chars);
                self.put(&label, What::Paste(Rc::from(drafts)));
            }
            None => i.text.insert(drafts),
        }
    }

    /// Each paste's placeholder is the text it stands for, where it stands: an offline draft
    /// shows what Enter would run. The images and mentions stay, and so does the caret. Whether
    /// there was a paste.
    pub fn expand_pastes(&self) -> bool {
        let pastes: Vec<Element> = self
            .all()
            .into_iter()
            .filter(|e| matches!(&e.what, What::Paste(payload) if **payload != *e.label))
            .collect();
        if pastes.is_empty() {
            return false;
        }
        let i = &self.0;
        let mut caret = i.text.selection().extent_offset;
        // last first, so the ranges before it stay valid
        for e in pastes.iter().rev() {
            let payload = e.payload();
            i.text.replace(e.range.start, e.range.end, payload);
            if caret >= e.range.end {
                caret = caret + payload.len() - e.range.len();
            } else if caret > e.range.start {
                caret = e.range.start + payload.len();
            }
        }
        i.text.set_selection(TextSelection::collapsed(caret));
        true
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

fn rewrite_images(
    text: &str,
    elements: &mut [Element],
    next_image: &mut usize,
    label_of: impl Fn(usize) -> String,
) -> (String, Vec<(usize, isize)>) {
    elements.sort_by_key(|e| e.range.start);
    let mut want: Vec<Option<String>> = vec![None; elements.len()];
    for (k, e) in elements.iter().enumerate() {
        if matches!(e.what, What::Image(_)) {
            *next_image += 1;
            let label = label_of(*next_image);
            if *e.label != *label {
                want[k] = Some(label);
            }
        }
    }
    apply_rewrites(text, elements, &want)
}

fn apply_rewrites(
    text: &str,
    elements: &mut [Element],
    want: &[Option<String>],
) -> (String, Vec<(usize, isize)>) {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut delta = 0isize;
    let mut shifts = Vec::new();
    for (e, label) in elements.iter_mut().zip(want) {
        if let Some(label) = label {
            out.push_str(&text[cursor..e.range.start]);
            out.push_str(label);
            cursor = e.range.end;
            delta += label.len() as isize - e.range.len() as isize;
            shifts.push((e.range.end, delta));
            e.label = Rc::from(label.as_str());
        }
    }
    out.push_str(&text[cursor..]);
    (out, shifts)
}

fn binding_of(b: &ComposerBinding) -> MentionBinding {
    MentionBinding {
        sigil: b.sigil,
        mention: b.mention.clone(),
        path: b.path.clone(),
    }
}

/// The elements of a history entry in its `text` (without the `skip` bytes of a `!`).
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
