// test root: pages
//! The keys the chat page reads before the composer's field (`session/field_keys.rs`): they are
//! the page's while the composer has the focus, and the field's when it holds text. What they read
//! (the keymap, the thread's controllers, what the page drew) reaches them through the props of
//! the widget that owns them, so a change of one is the keys' at once.

use crate::common::start;
use crate::kit::{Owner, Screen};

const MENU: &str = "n · new   s · from settings   e · edit   d · delete   esc · close";

/// `?` opens the shortcut overlay on an empty composer, and with text in the field it is text:
/// the page's keys are the page's only where the oracle gives them to it.
#[test]
fn the_question_mark_is_the_pages_on_an_empty_composer_and_the_fields_with_text() {
    let mut s = Screen::build(Owner::UiPane).size(80, 24).live().open();
    s.assert_absent("Keyboard shortcuts");
    s.keys("?");
    s.assert_contains("Keyboard shortcuts");
    s.assert_rebuild_changes_nothing(3);
    s.keys("esc");
    s.assert_absent("Keyboard shortcuts");

    s.type_text("why");
    s.keys("?");
    s.assert_absent("Keyboard shortcuts");
    s.assert_contains("why?");
}

/// A keymap the host sends while the page is open (`/keymap` wrote a binding) is in force at
/// once: the leader chord of `/presets` follows it, the old one is free.
#[test]
fn a_keymap_sent_again_is_the_one_the_page_keys_read() {
    let mut h = start();
    h.wait_idle();
    h.press("ctrl+x");
    h.press("p");
    h.wait_for("the presets menu", |s| s.contains(MENU));
    h.press("esc");
    h.set_keymap(&[("chat.open_presets", "ctrl+x y")]);
    h.press("ctrl+x");
    h.press("p");
    assert!(!h.t.screen().contains(MENU), "{}", h.t.screen());
    h.press("backspace");
    h.press("ctrl+x");
    h.press("y");
    h.wait_for("the presets menu again", |s| s.contains(MENU));
}
