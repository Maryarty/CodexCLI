//! What the draft's neighbours ask of it (`Recall`, `VimDraft`, `BurstHost`, `MentionHost`): one
//! `impl` each, over the same controller.

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::TextEditingController;
use rtwk::editing::TextSelection;

use codex_tui_core::data::files::FileSearchAsk;
use codex_tui_core::kit::history::HistoryEntry;
use codex_tui_core::kit::mentions::session::ComposerBinding;
use codex_tui_core::kit::mentions::session::MentionPick;
use codex_tui_core::kit::mentions::session::PickAction;
use codex_tui_core::kit::vim::EditorAction;
use codex_tui_core::kit::vim::Register;
use codex_tui_core::kit::vim::RegisterKind;
use codex_tui_core::screens::popovers;

use super::super::history::Recall;
use super::super::paste::BurstHost;
use super::super::popups::MentionHost;
use super::super::vim::VimDraft;
use crate::services::images::pasted_image;

use super::DraftController;
use super::Element;
use super::What;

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

    fn shell(&self) -> bool {
        DraftController::shell(self)
    }

    fn put_back(&self, entry: &HistoryEntry, shell: bool, caret: usize) {
        self.put_as(entry, shell && !self.0.plain, Some(caret));
    }
}

impl VimDraft for DraftController {
    fn set_shell(&self, on: bool) -> bool {
        DraftController::set_shell(self, on)
    }

    fn shell(&self) -> bool {
        DraftController::shell(self)
    }

    fn defer_shell(&self, f: &mut dyn FnMut()) {
        let was = self.0.defer_shell.replace(true);
        f();
        self.0.defer_shell.set(was);
    }

    fn absorb_shell_prefix(&self) -> Option<usize> {
        if self.0.plain || self.shell() || !self.0.text.text().starts_with('!') {
            return None;
        }
        self.absorb_shell();
        Some(1)
    }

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
    /// there, the elements come back with them, with duplicate paste labels made unique (` #2`).
    fn paste_register_elements(&self, start: usize) {
        self.sync();
        let kill = self.0.st.borrow().kill.clone();
        let i = &self.0;
        let free = |range: &Range<usize>, all: &[Element]| {
            all.iter()
                .all(|o| o.range.end <= range.start || o.range.start >= range.end)
        };
        let mut shift = 0isize;
        let mut added = false;
        for e in kill.elements {
            let from = start.saturating_add_signed(shift) + e.range.start;
            let to = from + (e.range.end - e.range.start);
            let matches_and_free = {
                let text = i.text.text();
                let st = i.st.borrow();
                text.get(from..to) == Some(&*e.label) && free(&(from..to), &st.elements)
            };
            if !matches_and_free {
                continue;
            }
            let label: Rc<str> = match &e.what {
                What::Paste(_) => {
                    let base = e
                        .label
                        .rsplit_once(" #")
                        .filter(|(_, n)| n.parse::<usize>().is_ok())
                        .map_or(&*e.label, |(base, _)| base);
                    let st = i.st.borrow();
                    Rc::from(Self::next_paste_label(&st.elements, base))
                }
                _ => e.label.clone(),
            };
            let delta = label.len() as isize - (to - from) as isize;
            if delta != 0 || *label != *e.label {
                let selection = i.text.selection();
                i.busy.set(true);
                i.text.replace(from, to, &label);
                let adjust = |offset: usize| {
                    if offset >= to {
                        offset.saturating_add_signed(delta).min(i.text.text().len())
                    } else {
                        offset.min(i.text.text().len())
                    }
                };
                i.text.set_selection(TextSelection::new(
                    adjust(selection.base_offset),
                    adjust(selection.extent_offset),
                ));
                i.busy.set(false);
                let mut st = i.st.borrow_mut();
                for other in &mut st.elements {
                    if other.range.start >= to {
                        other.range = other.range.start.saturating_add_signed(delta)
                            ..other.range.end.saturating_add_signed(delta);
                    }
                }
                st.seen = i.text.buffer();
            }
            shift += delta;
            let mut st = i.st.borrow_mut();
            st.next_seq += 1;
            let stamp = st.next_seq;
            st.elements.push(Element {
                range: from..from + label.len(),
                label,
                what: e.what,
                born: stamp,
            });
            added = true;
        }
        if added {
            let mut st = i.st.borrow_mut();
            st.elements.sort_by_key(|e| e.range.start);
            st.seen = i.text.buffer();
            let text = i.text.text();
            Self::remember(&mut st, text);
        }
        self.renumber();
    }

    fn editor(&self, action: EditorAction) -> bool {
        self.do_editor(action)
    }

    fn capture(&self) -> Rc<dyn Any> {
        let st = self.0.st.borrow();
        Rc::new((st.elements.clone(), st.shell, self.0.remote.urls()))
    }

    fn restore(&self, captured: &dyn Any) {
        let Some((elements, shell, remote)) =
            captured.downcast_ref::<(Vec<Element>, bool, Vec<String>)>()
        else {
            return;
        };
        let i = &self.0;
        {
            let mut st = i.st.borrow_mut();
            st.elements = elements.clone();
            st.shell = *shell;
            st.seen = i.text.buffer();
        }
        i.remote.set(remote.clone());
        i.changed.notify_listeners();
    }
}

impl DraftController {
    /// The external editor left `text`: it is the draft now, the caret at its end, one step to
    /// undo.
    pub fn edited(&self, text: &str) {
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
            self.0
                .asks
                .ask([popovers::Intent::RecordMention(path.clone())]);
        }
        let skill =
            matches!(&pick.action, PickAction::Element { text, .. } if text.starts_with('$'));
        self.keep_skill_space(space.filter(|_| skill));
    }

    fn ask(&self, ask: FileSearchAsk) {
        self.0.asks.ask([popovers::Intent::SearchFiles(ask)]);
    }
}
