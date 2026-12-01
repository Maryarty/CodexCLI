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

use super::Atom;
use super::DraftController;
use super::What;
use super::register;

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
    /// there, the elements come back with them, with duplicate paste and image labels made unique.
    fn paste_register_elements(&self, start: usize) {
        let kill = self.0.st.borrow().kill.clone();
        let i = &self.0;
        let mut shift = 0isize;
        let mut added = false;
        for e in kill.elements {
            let from = start.saturating_add_signed(shift) + e.range.start;
            let to = from + (e.range.end - e.range.start);
            if i.text.text().get(from..to) != Some(&*e.label) {
                continue;
            }
            let current = self.all();
            let duplicate_elsewhere = current
                .iter()
                .any(|o| o.label == e.label && o.range != (from..to));
            let label: Rc<str> = match &e.what {
                What::Paste(_) if duplicate_elsewhere => {
                    let base = e
                        .label
                        .rsplit_once(" #")
                        .filter(|(_, n)| n.parse::<usize>().is_ok())
                        .map_or(&*e.label, |(base, _)| base);
                    Rc::from(Self::next_paste_label(&current, base))
                }
                What::Image(_) if duplicate_elsewhere => {
                    let count = current
                        .iter()
                        .filter(|o| matches!(o.what, What::Image(_)))
                        .count();
                    let next = i.remote.len() + count + 1;
                    Rc::from(self.strings().image(next))
                }
                _ => e.label.clone(),
            };
            let delta = label.len() as isize - (to - from) as isize;
            {
                let mut st = i.st.borrow_mut();
                st.next_seq += 1;
                let born = st.next_seq;
                register(
                    &mut st.atoms,
                    Atom {
                        label: label.clone(),
                        what: e.what,
                        born,
                    },
                );
            }
            if delta != 0 || *label != *e.label {
                let selection = i.text.selection();
                i.text.replace(from, to, &label);
                let len = i.text.text().len();
                let adjust = |offset: usize| {
                    if offset >= to {
                        offset.saturating_add_signed(delta).min(len)
                    } else {
                        offset.min(len)
                    }
                };
                i.text.set_selection(TextSelection::new(
                    adjust(selection.base_offset),
                    adjust(selection.extent_offset),
                ));
            }
            shift += delta;
            added = true;
        }
        let renumbered = self.renumber();
        if added || renumbered {
            i.changed.notify_listeners();
        }
    }

    fn editor(&self, action: EditorAction) -> bool {
        self.apply_editor_action(action)
    }

    fn capture(&self) -> Rc<dyn Any> {
        let st = self.0.st.borrow();
        Rc::new((st.atoms.clone(), st.shell, self.0.remote.urls()))
    }

    fn restore(&self, captured: &dyn Any) {
        let Some((atoms, shell, remote)) = captured.downcast_ref::<(Vec<Atom>, bool, Vec<String>)>()
        else {
            return;
        };
        let i = &self.0;
        {
            let mut st = i.st.borrow_mut();
            st.atoms.clear();
            st.shell = *shell;
        }
        i.remote.set(remote.clone());
        {
            let mut st = i.st.borrow_mut();
            st.atoms = atoms.clone();
            st.seen = i.text.buffer();
            st.active_count = super::scan(&i.text.text(), &st.atoms).len();
        }
        i.changed.notify_listeners();
    }
}

impl DraftController {
    /// The external editor left `text`: it is the draft now, the caret at its end, one step to
    /// undo.
    pub fn edited(&self, text: &str) {
        self.0.text.replace(0, self.0.text.text().len(), text);
        self.0
            .text
            .set_selection(TextSelection::collapsed(text.len()));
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
        self.0.text.replace(range.start, range.end, "");
        self.0.text.set_selection(TextSelection::collapsed(start));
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
