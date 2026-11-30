// test root: pages
//! `composer_v2::chords` mounted alone: `EditorChords` over a `TextArea` with a host that
//! records the actions it was asked to do. Spec: the oracle's editor chords (`f12 e` as
//! `editor.move_line_end`): the first key is held, the second completes it, Esc cancels it, any
//! other key is an ordinary one, and a chord nothing followed for a second is gone.
#![allow(clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rtwk::editing::{TextArea, TextEditingController};
use rtwk::focus::{Action, ActionCx, Actions, AnyIntent, Intent, Shortcuts, UnmatchedKeys};
use rtwk::provider::Provider;
use rtwk_test::{Options, Tester};

use codex_tui_core::keymap::actions::{
    EDITOR_DELETE_BACKWARD_WORD, EDITOR_KILL_LINE_END, EDITOR_MOVE_LINE_END, EDITOR_MOVE_LINE_START,
};
use codex_tui_core::keymap::{ActionId, Keymap, KeymapSpec};
use codex_tui_rtwk::pages::session::composer_v2::chords::{ChordHost, EditorChords};

use crate::common::ms;

#[derive(Default)]
struct Host {
    ran: RefCell<Vec<ActionId>>,
    off: Cell<bool>,
}

impl ChordHost for Host {
    fn enabled(&self, _action: ActionId) -> bool {
        !self.off.get()
    }
    fn run(&self, action: ActionId) {
        self.ran.borrow_mut().push(action);
    }
}

struct Rig {
    t: Tester,
    text: TextEditingController,
    host: Rc<Host>,
}

fn keymap() -> Keymap {
    let spec = KeymapSpec::from_json(&serde_json::json!({
        "editor": {
            "move_line_end": "f12 e",
            "move_line_start": "f12 a",
            "kill_line_end": "f12 k",
            "delete_backward_word": "f11 d",
        }
    }));
    Keymap::resolve(&spec).expect("a keymap")
}

fn rig() -> Rig {
    let text = TextEditingController::default();
    let host = Rc::new(Host::default());
    let mut t = Tester::with(Options::new().size(30, 4));
    let area = TextArea::new()
        .controller(text.clone())
        .max_lines(3)
        .autofocus(true);
    let chords = EditorChords {
        host: host.clone(),
        child: area.into(),
    };
    t.pump_widget(Provider::value_shared(Rc::new(keymap())).child(rtwk::AnyWidget::from(chords)));
    Rig { t, text, host }
}

impl Rig {
    fn keys(&mut self, keys: &str) {
        self.t.press(keys);
        self.t.pump_for(ms(20));
    }
    fn says(&self) -> String {
        self.text.text().to_string()
    }
    fn ran(&self) -> Vec<ActionId> {
        self.host.ran.borrow().clone()
    }
}

#[test]
fn the_second_key_completes_the_chord_and_runs_its_action() {
    let mut r = rig();
    r.keys("f12");
    // held: nothing typed, nothing run
    assert!(r.ran().is_empty());
    r.keys("e");
    assert_eq!(r.ran(), vec![EDITOR_MOVE_LINE_END]);
    assert_eq!(r.says(), "");
    r.keys("f12 a");
    r.keys("f12 k");
    r.keys("f11 d");
    assert_eq!(
        r.ran(),
        vec![
            EDITOR_MOVE_LINE_END,
            EDITOR_MOVE_LINE_START,
            EDITOR_KILL_LINE_END,
            EDITOR_DELETE_BACKWARD_WORD
        ]
    );
    assert_eq!(r.says(), "");
}

#[test]
fn a_key_that_completes_nothing_is_an_ordinary_key() {
    let mut r = rig();
    r.keys("f12");
    r.t.type_text("x");
    assert_eq!(r.says(), "x");
    assert!(r.ran().is_empty());
    // and a new prefix begins a chord of its own
    r.keys("f12 f11 d");
    assert_eq!(r.ran(), vec![EDITOR_DELETE_BACKWARD_WORD]);
}

#[test]
fn a_plain_letter_with_nothing_held_is_typed() {
    let mut r = rig();
    r.t.type_text("draft");
    r.t.type_text("e");
    assert_eq!(r.says(), "drafte");
    assert!(r.ran().is_empty());
}

#[test]
fn esc_cancels_the_chord_and_is_spent_on_it() {
    let mut r = rig();
    r.t.type_text("draft");
    r.keys("f12");
    r.keys("esc");
    assert_eq!(r.says(), "draft");
    // nothing is held: the next letter is typed
    r.keys("e");
    assert_eq!(r.says(), "drafte");
    assert!(r.ran().is_empty());
}

#[test]
fn a_chord_that_waited_a_second_is_gone() {
    let mut r = rig();
    r.keys("f12");
    r.t.pump_for(ms(1100));
    r.keys("e");
    assert_eq!(r.says(), "e");
    assert!(r.ran().is_empty());
}

#[test]
fn a_disabled_action_does_not_run_and_the_completing_key_passes_on() {
    let mut r = rig();
    r.host.off.set(true);
    r.keys("f12");
    r.keys("e");
    assert!(r.ran().is_empty());
    // no enabled action took the chord: its last key is the field's
    assert_eq!(r.says(), "e");
}

#[test]
fn without_chords_in_the_keymap_every_key_is_the_fields() {
    let text = TextEditingController::default();
    let host = Rc::new(Host::default());
    let mut t = Tester::with(Options::new().size(30, 4));
    let area = TextArea::new().controller(text.clone()).autofocus(true);
    let chords = EditorChords {
        host: host.clone(),
        child: area.into(),
    };
    t.pump_widget(
        Provider::value_shared(Rc::new(Keymap::defaults())).child(rtwk::AnyWidget::from(chords)),
    );
    t.type_text("abc");
    t.press("f12");
    t.press("e");
    assert_eq!(&*text.text(), "abce");
    assert!(host.ran.borrow().is_empty());
}

/// The page's leader chord on the editor chords' prefix: `f12 p`.
#[derive(Clone, Debug, PartialEq)]
struct Presets;
impl Intent for Presets {}

struct Opens(Rc<Cell<u32>>);
impl Action<Presets> for Opens {
    fn invoke(&self, _intent: &Presets, _cx: &mut ActionCx<'_>) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn a_leader_chord_on_the_same_prefix_completes_beside_the_editors() {
    let text = TextEditingController::default();
    let host = Rc::new(Host::default());
    let opened = Rc::new(Cell::new(0));
    let mut t = Tester::with(Options::new().size(30, 4));
    let area = TextArea::new().controller(text.clone()).autofocus(true);
    let chords = EditorChords {
        host: host.clone(),
        child: area.into(),
    };
    let page = Shortcuts::new(
        [("f12 p", AnyIntent::new(Presets))],
        Actions::new(chords).action(Opens(opened.clone())),
    )
    .unmatched(UnmatchedKeys::Replay);
    t.pump_widget(Provider::value_shared(Rc::new(keymap())).child(rtwk::AnyWidget::from(page)));
    t.press("f12");
    t.press("e");
    assert_eq!(host.ran.borrow().clone(), vec![EDITOR_MOVE_LINE_END]);
    assert_eq!(opened.get(), 0);
    t.press("f12");
    t.press("p");
    assert_eq!(opened.get(), 1);
    assert_eq!(host.ran.borrow().len(), 1);
    assert_eq!(&*text.text(), "");
}
