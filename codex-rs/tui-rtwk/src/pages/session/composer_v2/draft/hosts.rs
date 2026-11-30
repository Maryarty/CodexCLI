//! What the draft's neighbours ask of it (`Recall`, `VimDraft`, `Arrivals`, `BurstHost`,
//! `MentionHost`): one `impl` each, over the same controller.

use std::any::Any;
use std::ops::Range;
use std::path::PathBuf;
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

use super::super::effects::Arrivals;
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
