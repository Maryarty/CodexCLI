//! Undo of the composer by transactions (Session design v2 §6, the review's item 3), on the pin:
//! the oracle's rule (`chat_composer.rs:42-48`: "undo records the complete draft before each
//! edit ... Undo restores text and attachments together") built as the application's draft
//! history under `EditingKeys`, which asks the app before the field — so Ctrl+Z restores the
//! snapshot of a step, payload and all, and a label typed by hand restores nothing.
//! The step rules here are a reduced form of the oracle's (typing and deleting are steps of their
//! own, an attachment is one); the oracle's pause and cursor-move rules are the same mechanism.

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::app::{AppView, ViewCx};
use rtwk::editing::{EditingKeys, TextArea, TextEditingController};
use rtwk::input::{KeyCode, Mods};
use rtwk::{AnyWidget, column};
use rtwk_test::{Options, Tester};

/// An element of the draft: its label's byte range in the text and its payload.
#[derive(Clone, Debug, PartialEq)]
struct Element {
    start: usize,
    label: String,
    payload: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Typing,
    Deleting,
    Attach,
}

/// The whole draft, as one snapshot of the history holds it.
#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    text: String,
    elements: Vec<Element>,
}

#[derive(Default)]
struct Draft {
    elements: Vec<Element>,
    done: Vec<Snapshot>,
    undone: Vec<Snapshot>,
    open: Option<Step>,
    text: String,
}

impl Draft {
    fn snapshot(&self) -> Snapshot {
        Snapshot { text: self.text.clone(), elements: self.elements.clone() }
    }
    /// Before an edit of kind `step`: a new transaction unless the open one is of the same kind.
    fn begin(&mut self, step: Step) {
        if self.open != Some(step) || step == Step::Attach {
            self.done.push(self.snapshot());
            self.undone.clear();
        }
        self.open = Some(step);
    }
    /// The text changed (the field's edit or ours): elements before the change stay, those after
    /// it move, one the change cut into is dropped.
    fn changed(&mut self, new: &str) {
        let old = std::mem::replace(&mut self.text, new.to_owned());
        let pre = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let suf = old[pre..].bytes().rev().zip(new[pre..].bytes().rev()).take_while(|(a, b)| a == b).count();
        let (removed_end, delta) = (old.len() - suf, new.len() as isize - old.len() as isize);
        self.elements.retain_mut(|e| {
            let end = e.start + e.label.len();
            if end <= pre {
                true
            } else if e.start >= removed_end {
                e.start = (e.start as isize + delta) as usize;
                true
            } else {
                false
            }
        });
    }
}

struct Composer {
    controller: TextEditingController,
    draft: Rc<RefCell<Draft>>,
}

fn view(c: &Composer, cx: &mut ViewCx<'_, '_, Composer>) -> AnyWidget {
    let draft = c.draft.clone();
    let keys = EditingKeys::new(
        move |ctl, key, _| {
            let mut d = draft.borrow_mut();
            match (key.code, key.ch, key.mods) {
                (_, Some('z'), Mods::CTRL) => {
                    if let Some(s) = d.done.pop() {
                        let now = d.snapshot();
                        d.undone.push(now);
                        d.open = None;
                        d.text = s.text.clone();
                        d.elements = s.elements;
                        drop(d);
                        ctl.set_text(&s.text);
                    }
                    true
                }
                (KeyCode::Backspace, _, _) => {
                    d.begin(Step::Deleting);
                    false
                }
                (KeyCode::Char, Some(_), m) if m == Mods::NONE || m == Mods::SHIFT => {
                    d.begin(Step::Typing);
                    false
                }
                _ => false,
            }
        },
        TextArea::new()
            .controller(c.controller.clone())
            .autofocus(true)
            .on_changed(cx.on_with(|c: &mut Composer, text: Rc<str>, _| {
                c.draft.borrow_mut().changed(&text);
            })),
    );
    column![keys].into()
}

/// The app attaches an image at the caret: one transaction, the label in the text, the payload
/// in the draft.
fn attach(c: &mut Composer, payload: &'static str) {
    let label = "[Image 1]".to_owned();
    let start = c.controller.text().len();
    {
        let mut d = c.draft.borrow_mut();
        d.begin(Step::Attach);
        d.open = None;
    }
    c.controller.insert(&label);
    let text = c.controller.text().to_string();
    let mut d = c.draft.borrow_mut();
    d.text = text;
    d.elements.push(Element { start, label, payload });
}

fn draft(t: &Tester) -> Snapshot {
    t.read_app(|c: &Composer| {
        let d = c.draft.borrow();
        assert_eq!(&*c.controller.text(), d.text, "the field and the draft agree");
        d.snapshot()
    })
}

/// P-U1: delete an attachment, type its label by hand: no payload comes back (the label is
/// text). Ctrl+Z takes back the typing, then the deletion — and that transaction's snapshot
/// brings the attachment back with its payload.
#[test]
fn p_u1_undo_restores_the_payload_of_its_transaction_never_a_typed_label() {
    let c = Composer { controller: TextEditingController::default(), draft: Rc::default() };
    let mut t = Tester::with(Options::new().size(40, 4));
    t.pump_app(AppView::new(c, view));
    t.pump();
    t.type_text("a ");
    t.pump();
    t.update_app(|c: &mut Composer, _| attach(c, "PNG"));
    t.pump();
    let with_image = draft(&t);
    assert_eq!(with_image.elements.len(), 1);
    for _ in 0.."[Image 1]".len() {
        t.press("backspace");
    }
    t.pump();
    assert_eq!(draft(&t), Snapshot { text: "a ".into(), elements: vec![] });
    t.type_text("[Image 1]");
    t.pump();
    assert_eq!(draft(&t), Snapshot { text: "a [Image 1]".into(), elements: vec![] }, "typed: no payload");
    t.press("ctrl+z");
    t.pump();
    assert_eq!(draft(&t), Snapshot { text: "a ".into(), elements: vec![] }, "the typing taken back");
    t.press("ctrl+z");
    t.pump();
    assert_eq!(draft(&t), with_image, "the deletion taken back: the attachment with its payload");
    t.finish();
}
