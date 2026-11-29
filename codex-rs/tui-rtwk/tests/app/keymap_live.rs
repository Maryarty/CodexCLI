//! A keymap the host sends again while the app runs (`AppEv::Keymap`, after `/keymap` wrote a
//! binding: the oracle swaps `App::keymap` then) is the one in force at once: the keys of the open
//! page follow, with no restart.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::start_driven;

#[test]
fn a_keymap_sent_again_replaces_the_one_in_force() {
    let mut h = start_driven(true, 100, 24);
    h.set_keymap(&[("agents.search", "f6")]);
    h.open_debug_row("agents", Some("keys_two"));
    h.advance(800);
    h.press("f6");
    assert!(h.t.screen().contains("Search \u{203a}"), "{}", h.t.screen());
    h.press("esc");
    assert!(
        !h.t.screen().contains("Search \u{203a}"),
        "{}",
        h.t.screen()
    );

    // The same session, a keymap that moves the search to F8.
    h.set_keymap(&[("agents.search", "f8")]);
    h.press("f6");
    assert!(
        !h.t.screen().contains("Search \u{203a}"),
        "the old key is free\n{}",
        h.t.screen()
    );
    h.press("f8");
    assert!(
        h.t.screen().contains("Search \u{203a}"),
        "the new key searches\n{}",
        h.t.screen()
    );
}
