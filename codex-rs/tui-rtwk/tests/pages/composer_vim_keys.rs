// test root: pages
//! `composer::vim` mounted alone over a `TextArea`: `VimKeys` over the field and the search
//! footer under it, with a draft that holds a register and no elements. Spec: the oracle's
//! `composer_vim` and `composer_4` Vim tests (what the user sees of the keys, the undo steps,
//! the search row).
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;

use rtwk::editing::{TextArea, TextEditingController};
use rtwk::foundation::ListenableBuilder;
use rtwk::layout::{Column, MainAxisSize};
use rtwk::provider::Provider;
use rtwk_test::{Options, Tester};

use codex_tui_core::keymap::Keymap;
use codex_tui_core::kit::vim::{EditorAction, Register, RegisterKind, VimMode};
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::composer::draft::DraftController;
use codex_tui_rtwk::pages::session::composer::images::RemoteImages;
use codex_tui_rtwk::pages::session::composer::vim::{
    VimController, VimDraft, VimKeys, VimSearchFooter,
};

/// A draft with a register and nothing else.
#[derive(Default)]
struct Draft {
    register: RefCell<Register>,
    text: RefCell<Option<TextEditingController>>,
}

impl VimDraft for Draft {
    fn elements(&self) -> Vec<std::ops::Range<usize>> {
        Vec::new()
    }
    fn register(&self) -> Register {
        self.register.borrow().clone()
    }
    fn store_register(&self, range: std::ops::Range<usize>, kind: RegisterKind) {
        let text = self.text.borrow();
        let text = text.as_ref().expect("text").text();
        *self.register.borrow_mut() = Register {
            text: text[range].to_owned(),
            kind,
        };
    }
    fn set_register_kind(&self, kind: RegisterKind) {
        self.register.borrow_mut().kind = kind;
    }
    fn paste_register_elements(&self, _start: usize) {}
    fn editor(&self, action: EditorAction) -> bool {
        let text = self.text.borrow();
        let text = text.as_ref().expect("text");
        let at = text.selection().extent_offset;
        match action {
            EditorAction::DeleteBackward if at > 0 => {
                let from = text.buffer().character_start_before(at);
                text.replace(from, at, "");
                true
            }
            _ => false,
        }
    }
}

struct Rig {
    t: Tester,
    text: TextEditingController,
    vim: VimController,
}

fn rig() -> Rig {
    let text = TextEditingController::default();
    let draft = Rc::new(Draft::default());
    *draft.text.borrow_mut() = Some(text.clone());
    let vim = VimController::new(text.clone(), draft);
    let mut t = Tester::with(Options::new().size(30, 4));
    // Normal mode is a read-only field: the composer builds it so
    let shown = vim.clone();
    let area = ListenableBuilder::new(vim.listenable(), {
        let text = text.clone();
        move |_, _| {
            TextArea::new()
                .controller(text.clone())
                .max_lines(2)
                .autofocus(true)
                .read_only(shown.enabled() && shown.mode() == VimMode::Normal)
                .into()
        }
    });
    let tree = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .child(VimKeys {
            vim: vim.clone(),
            submits: false,
            child: area.into(),
        })
        .child(VimSearchFooter {
            vim: vim.clone(),
            draft: DraftController::new(text.clone(), RemoteImages::default(), Lang::En),
        });
    t.pump_widget(
        Provider::value_shared(Rc::new(Keymap::defaults())).child(rtwk::AnyWidget::from(tree)),
    );
    Rig { t, text, vim }
}

impl Rig {
    /// `text` typed with Vim off, then Vim on (Normal mode).
    fn draft(text: &str) -> Rig {
        let mut r = rig();
        r.t.type_text(text);
        r.vim.set_enabled(true);
        r.t.pump_for(crate::common::ms(20));
        r
    }
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.t.press(key);
        }
        self.t.pump_for(crate::common::ms(20));
    }
    fn says(&self) -> String {
        self.text.text().to_string()
    }
}

#[test]
fn normal_keys_are_commands_and_type_nothing() {
    let mut r = Rig::draft("hello");
    r.keys("0 x");
    assert_eq!(r.says(), "ello");
    r.keys("z");
    assert_eq!(r.says(), "ello");
}

#[test]
fn escape_leaves_insert_one_cell_left() {
    let mut r = Rig::draft("ab");
    r.keys("i");
    r.t.type_text("cd");
    assert_eq!(r.says(), "abcd");
    r.keys("esc x");
    assert_eq!(r.says(), "abc");
}

#[test]
fn dot_repeats_the_last_change() {
    let mut r = Rig::draft("a b c");
    r.keys("0 d w .");
    assert_eq!(r.says(), "c");
}

#[test]
fn undo_and_redo_step_whole_commands() {
    let mut r = Rig::draft("one two");
    r.keys("0 d w");
    assert_eq!(r.says(), "two");
    r.keys("u");
    assert_eq!(r.says(), "one two");
    r.keys("ctrl+r");
    assert_eq!(r.says(), "two");
}

#[test]
fn an_insert_session_is_one_undo_step() {
    let mut r = Rig::draft("x");
    r.keys("a");
    r.t.type_text("yz");
    r.keys("esc u");
    assert_eq!(r.says(), "x");
}

#[test]
fn a_text_object_after_an_operator() {
    let mut r = Rig::draft("say (a b) now");
    r.keys("0 f ( l d i (");
    assert_eq!(r.says(), "say () now");
}

#[test]
fn a_search_moves_the_caret_to_the_match() {
    let mut r = Rig::draft("one two three");
    r.keys("0 /");
    assert!(r.vim.searching().is_some(), "{:?}", r.vim.pending());
    assert!(r.t.screen().contains("  /"), "{}", r.t.screen());
    r.t.type_text("thr");
    r.keys("enter");
    assert!(r.vim.searching().is_none());
    r.keys("x");
    assert_eq!(r.says(), "one two hree");
}

#[test]
fn backspace_on_an_empty_query_cancels_the_search_and_the_operator() {
    let mut r = Rig::draft("draft");
    r.keys("d /");
    assert!(r.vim.searching().is_some());
    r.keys("backspace");
    assert!(r.vim.searching().is_none());
    assert!(!r.vim.is_operator_pending());
    assert_eq!(r.says(), "draft");
}

#[test]
fn replace_overwrites_and_backspace_puts_back() {
    let mut r = Rig::draft("abcd");
    r.keys("0 shift+r");
    r.t.type_text("xy");
    assert_eq!(r.says(), "xycd");
    r.keys("backspace");
    assert_eq!(r.says(), "xbcd");
}

#[test]
fn a_chord_binding_holds_its_first_key() {
    let mut r = Rig::draft("one\ntwo");
    r.keys("g g x");
    assert_eq!(r.says(), "ne\ntwo");
}

#[test]
fn a_slash_on_an_empty_draft_is_typed_in_insert_mode() {
    let mut r = rig();
    r.vim.set_enabled(true);
    r.keys("/");
    assert_eq!(r.says(), "/");
    assert_eq!(r.vim.label(), Some("Insert"));
}

#[test]
fn turning_vim_off_types_text_again() {
    let mut r = Rig::draft("a");
    r.vim.set_enabled(false);
    r.t.pump_for(crate::common::ms(20));
    r.t.type_text("z");
    assert_eq!(r.says(), "az");
}

#[test]
fn a_key_the_table_does_not_list_ends_a_waiting_operator() {
    let mut r = Rig::draft("abc");
    r.keys("0 d z");
    assert!(!r.vim.is_operator_pending());
    r.keys("x");
    assert_eq!(r.says(), "bc");
}

#[test]
fn r_and_f_wait_for_a_character() {
    let mut r = Rig::draft("abc");
    r.keys("0 r z");
    assert_eq!(r.says(), "zbc");
    r.keys("0 f c x");
    assert_eq!(r.says(), "zb");
    r.keys("0 r esc x");
    assert_eq!(r.says(), "b");
}

#[test]
fn redo_with_nothing_to_redo_is_not_normal_modes() {
    let mut r = Rig::draft("abc");
    r.keys("ctrl+r");
    assert_eq!(r.says(), "abc");
}
