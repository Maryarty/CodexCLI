// test root: pages
//! `composer::history` mounted alone over a `TextArea`: `HistoryKeys` over the field and the
//! footer under it, with a draft that is its text and a file the search can read whole. Spec: the
//! oracle's history walk and Ctrl+R search (what the user sees of Up/Down, the footer row, the
//! preview, accept and cancel).
#![allow(clippy::expect_used)]

use std::ops::Range;
use std::rc::Rc;

use rtwk::editing::{TextArea, TextEditingController, TextSelection};
use rtwk::layout::{Column, MainAxisSize};
use rtwk::provider::Provider;
use rtwk::widgets::Text;
use rtwk_test::{Options, Tester};

use codex_tui_core::data::history::Store;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::fixed::{HISTORY_NEXT, HISTORY_PREVIOUS};
use codex_tui_core::kit::history::HistoryEntry;
use codex_tui_core::kit::vim::{EditorAction, Register, RegisterKind};
use codex_tui_core::screens::Shared;
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::composer::draft::DraftController;
use codex_tui_rtwk::pages::session::composer::footer::ComposerFooter;
use codex_tui_rtwk::pages::session::composer::history::{HistoryController, HistoryKeys, Recall};
use codex_tui_rtwk::pages::session::composer::images::RemoteImages;
use codex_tui_rtwk::pages::session::composer::vim::{VimController, VimDraft};

/// The draft is the field's text; the walk puts entries there with the caret at the end.
struct Draft(TextEditingController);

impl Recall for Draft {
    fn entry(&self) -> HistoryEntry {
        HistoryEntry::new(self.0.text().to_string())
    }
    fn caret(&self) -> usize {
        self.0.selection().extent_offset
    }
    fn recall(&self, entry: &HistoryEntry, caret: Option<usize>) {
        self.0.set_text(&entry.text);
        let at = caret.unwrap_or(entry.text.len());
        self.0.set_selection(TextSelection::collapsed(at));
    }
}

/// Vim is off here: a draft that holds nothing.
struct NoVim;

impl VimDraft for NoVim {
    fn elements(&self) -> Vec<Range<usize>> {
        Vec::new()
    }
    fn register(&self) -> Register {
        Register::default()
    }
    fn store_register(&self, _range: Range<usize>, _kind: RegisterKind) {}
    fn set_register_kind(&self, _kind: RegisterKind) {}
    fn paste_register_elements(&self, _start: usize) {}
    fn editor(&self, _action: EditorAction) -> bool {
        false
    }
}

struct Rig {
    t: Tester,
    text: TextEditingController,
    history: HistoryController,
}

/// A field over `file` (oldest first, all read) and a footer that says `slot` while no search is
/// open.
fn rig(file: &[&str]) -> Rig {
    let text = TextEditingController::default();
    let node = rtwk::focus::FocusNode::new();
    let history = HistoryController::new(text.clone(), node.clone(), Draft(text.clone()));
    let mut store: Shared<Store> = Shared::default();
    *store = Store::seeded(file.iter().map(|s| (*s).to_owned()).collect());
    history.bind(store);
    let vim = VimController::new(text.clone(), Rc::new(NoVim));
    let mut t = Tester::with(Options::new().size(60, 4));
    let area = TextArea::new()
        .controller(text.clone())
        .focus_node(node)
        .autofocus(true);
    let tree = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .child(HistoryKeys {
            history: history.clone(),
            move_up: HISTORY_PREVIOUS,
            move_down: HISTORY_NEXT,
            normal: false,
            child: area.into(),
        })
        .child(ComposerFooter {
            history: history.clone(),
            vim,
            draft: DraftController::new(text.clone(), RemoteImages::default(), Lang::En),
            global: None,
            slot: Text::line("slot").into(),
        });
    t.pump_widget(
        Provider::value_shared(Rc::new(Keymap::defaults())).child(rtwk::AnyWidget::from(tree)),
    );
    Rig { t, text, history }
}

impl Rig {
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.t.press(key);
        }
        self.t.pump_for(crate::common::ms(20));
    }
    fn typed(&mut self, text: &str) {
        self.t.type_text(text);
        self.t.pump_for(crate::common::ms(20));
    }
    fn says(&self) -> String {
        self.text.text().to_string()
    }
    fn footer(&self) -> String {
        let lines = self.t.lines();
        lines
            .iter()
            .find(|row| row.trim_start().starts_with("reverse-i-search"))
            .map(|row| row.trim_end().to_owned())
            .unwrap_or_default()
    }
}

#[test]
fn up_and_down_walk_the_file_and_the_draft_comes_back() {
    let mut r = rig(&["first", "second"]);
    r.typed("");
    r.keys("up");
    assert_eq!(r.says(), "second");
    r.keys("up");
    assert_eq!(r.says(), "first");
    r.keys("down");
    assert_eq!(r.says(), "second");
}

#[test]
fn up_in_a_draft_that_was_typed_moves_the_caret_not_the_walk() {
    let mut r = rig(&["first"]);
    r.typed("typed");
    r.keys("up");
    assert_eq!(r.says(), "typed");
}

#[test]
fn ctrl_r_opens_the_row_and_the_slot_gives_way() {
    let mut r = rig(&["cargo test", "git status"]);
    assert!(r.t.screen().contains("slot"), "{}", r.t.screen());
    r.keys("ctrl+r");
    assert!(r.history.searching());
    assert_eq!(r.footer(), "  reverse-i-search:");
    assert!(!r.t.screen().contains("slot"), "{}", r.t.screen());
}

#[test]
fn a_query_previews_its_match_and_the_row_offers_accept_and_cancel() {
    let mut r = rig(&["cargo test", "git status"]);
    r.keys("ctrl+r");
    r.typed("c");
    assert_eq!(r.says(), "cargo test");
    assert_eq!(
        r.footer(),
        "  reverse-i-search: c  enter accept · esc cancel"
    );
}

#[test]
fn no_match_keeps_the_draft_and_the_search_open_on_enter() {
    let mut r = rig(&["cargo test"]);
    r.typed("keep me");
    r.keys("ctrl+r");
    r.typed("zzz");
    r.keys("enter");
    assert_eq!(r.footer(), "  reverse-i-search: zzz  no match");
    assert_eq!(r.says(), "keep me");
}

#[test]
fn escape_puts_the_draft_back_with_its_caret() {
    let mut r = rig(&["cargo test"]);
    r.typed("keep me");
    r.keys("left left");
    r.keys("ctrl+r");
    r.typed("cargo");
    assert_eq!(r.says(), "cargo test");
    r.keys("esc");
    assert_eq!(r.says(), "keep me");
    assert_eq!(r.text.selection().extent_offset, 5);
    assert!(!r.history.searching());
    assert!(r.t.screen().contains("slot"), "{}", r.t.screen());
}

#[test]
fn enter_accepts_the_match_as_the_draft() {
    let mut r = rig(&["cargo test", "git status"]);
    r.keys("ctrl+r");
    r.typed("git");
    r.keys("enter");
    assert!(!r.history.searching());
    assert_eq!(r.says(), "git status");
    r.typed("!");
    assert_eq!(r.says(), "git status!");
}

#[test]
fn ctrl_r_again_steps_to_the_next_older_match() {
    let mut r = rig(&["cargo build", "cargo test"]);
    r.keys("ctrl+r");
    r.typed("cargo");
    assert_eq!(r.says(), "cargo test");
    r.keys("ctrl+r");
    assert_eq!(r.says(), "cargo build");
}
