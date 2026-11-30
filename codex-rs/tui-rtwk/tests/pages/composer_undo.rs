// test root: pages
//! The ordinary composer's undo and redo (`composer.undo`, `composer.redo`; Alt+Z, F7, Shift for
//! redo): the controller's own history steps back and on, and the draft brings back the elements
//! (a paste's placeholder, an image) an undo restores. Oracle 0.172
//! `bottom_pane/chat_composer/edit_history_tests.rs`; Vim has its own (`composer_vim.rs`).

use crate::common;

use common::{Harness, start};

/// The composer's prompt row (`›`), the last one.
fn prompt(h: &Harness) -> String {
    h.t.screen()
        .lines()
        .rfind(|row| row.starts_with('›') || row.starts_with('!'))
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

/// A chat whose session is up and idle.
fn chat() -> Harness {
    let mut h = start();
    h.wait_idle();
    h
}

fn typed(h: &mut Harness, text: &str) {
    h.t.type_text(text);
    h.advance(100);
}

#[test]
fn typing_a_word_is_one_step_and_redo_makes_it_again() {
    let mut h = chat();
    typed(&mut h, "draft");
    h.press("backspace");
    assert_eq!(prompt(&h), "› draf");
    h.press("f7");
    assert_eq!(prompt(&h), "› draft");
    h.press("f7");
    assert!(prompt(&h).starts_with("› Ask Codex") || prompt(&h) == "›");
    h.press("shift+f7");
    assert_eq!(prompt(&h), "› draft");
    h.press("shift+f7");
    assert_eq!(prompt(&h), "› draf");
}

#[test]
fn alt_z_is_undo_too_and_an_empty_history_takes_the_key() {
    let mut h = chat();
    h.press("alt+z");
    typed(&mut h, "ab");
    h.press("alt+z");
    h.press("alt+z");
    h.press("alt+shift+z");
    assert_eq!(prompt(&h), "› ab");
}

#[test]
fn an_edit_after_an_undo_drops_the_redo() {
    let mut h = chat();
    typed(&mut h, "a");
    h.press("f7");
    typed(&mut h, "b");
    h.press("shift+f7");
    assert_eq!(prompt(&h), "› b");
}

#[test]
fn undo_and_redo_bring_a_pasted_placeholder_and_its_payload_back() {
    let mut h = chat();
    typed(&mut h, "alpha ");
    h.t.paste(&"x".repeat(1001));
    h.advance(100);
    assert_eq!(prompt(&h), "› alpha [Pasted Content 1001 chars]");
    h.press("f7");
    assert_eq!(prompt(&h), "› alpha");
    h.press("shift+f7");
    assert_eq!(prompt(&h), "› alpha [Pasted Content 1001 chars]");
    // deleted whole, then undone: it is a paste again, the text sent in full
    h.press("backspace");
    assert_eq!(prompt(&h), "› alpha");
    h.press("f7");
    assert_eq!(prompt(&h), "› alpha [Pasted Content 1001 chars]");
    h.press("enter");
    h.advance(300);
    assert!(
        h.t.screen().contains(&"x".repeat(60)),
        "the payload went out: {}",
        h.t.screen()
    );
}

#[test]
fn a_message_that_went_out_is_no_step_to_undo() {
    let mut h = chat();
    typed(&mut h, "hello");
    h.press("enter");
    h.advance(300);
    h.press("f7");
    assert!(!prompt(&h).contains("hello"), "{}", prompt(&h));
}
