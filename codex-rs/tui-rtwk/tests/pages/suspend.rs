// test root: pages
//! Ctrl+Z stops the app for the shell wherever the key is read (oracle `tui/job_control.rs`, read
//! in `tui/event_stream.rs` before any view): in the composer, which would take it for its undo,
//! in Vim's Normal mode and in the history search. The headless terminal is no process terminal,
//! so the request is read before the next frame, where the host would hand the terminal over.
//! The stop itself (the alternate screen restored, the inline viewport realigned on `fg`) is
//! `rtwk`'s (`Terminal::stop_for_shell`); the scenario grammar has no signal step to run it in a
//! pty.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)]

use rtwk::focus::KeyPress;
use rtwk_core::input::{KeyEvent, Mods};

use codex_tui_rtwk::keymap::press;

use crate::common::{Harness, start};

/// The composer's prompt row (`›` or the shell's `!`), the last one.
fn prompt(h: &Harness) -> String {
    h.t.screen()
        .lines()
        .rfind(|row| row.starts_with('›') || row.starts_with('!'))
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

/// A chat whose session is up and idle, with `hello` typed (one undo step at least).
fn typed() -> Harness {
    let mut h = start();
    h.wait_idle();
    h.set_keymap(&[("global.toggle_vim_mode", "f9")]);
    h.t.type_text("hello");
    h.advance(100);
    assert_eq!(prompt(&h), "› hello");
    h
}

/// Ctrl+Z (the byte `0x1a`), twice at one instant, read before the frame that would hand the
/// terminal over: whether the app asked to stop. The first request may be handed to the host in
/// the frame it asks for (the headless terminal refuses it, so it is gone); the frame limiter
/// holds the next, and the second press leaves the first's request or makes its own.
fn stops_for_the_shell(h: &mut Harness) -> bool {
    h.t.input(b"\x1a");
    h.t.input(b"\x1a");
    let asked = h.t.binding().has_suspend_requests();
    h.advance(100);
    asked
}

#[test]
fn ctrl_z_stops_the_app_where_the_composer_would_undo() {
    let mut h = typed();
    assert!(stops_for_the_shell(&mut h));
    assert_eq!(prompt(&h), "› hello", "not an undo");
}

#[test]
fn ctrl_z_stops_the_app_from_an_empty_composer() {
    let mut h = start();
    h.wait_idle();
    h.advance(100);
    assert!(stops_for_the_shell(&mut h));
}

#[test]
fn ctrl_z_stops_the_app_in_vims_normal_mode() {
    let mut h = typed();
    h.press("f9");
    assert!(stops_for_the_shell(&mut h));
    // the mode is as it was: `x` still deletes a character
    h.press("0");
    h.press("x");
    assert_eq!(prompt(&h), "› ello");
}

#[test]
fn ctrl_z_stops_the_app_while_the_history_search_is_open() {
    let mut h = typed();
    h.press("ctrl+r");
    assert!(stops_for_the_shell(&mut h));
    h.press("escape");
    assert_eq!(prompt(&h), "› hello");
}

/// A press as the terminal reports it under a Cyrillic layout: the character typed, the key it
/// is on a US layout.
fn layout_press(typed: &str, base: char, mods: Mods) -> KeyPress {
    let event = KeyEvent::char(typed).with_mods(mods).with_base_char(base);
    KeyPress::from_event(&event).expect("a character key is a press")
}

#[test]
fn ctrl_z_is_the_key_on_a_us_layout_too_and_only_with_ctrl() {
    assert!(press::is_suspend(&layout_press("z", 'z', Mods::CTRL)));
    // a Cyrillic layout's Ctrl+я is Ctrl+Z
    assert!(press::is_suspend(&layout_press("я", 'z', Mods::CTRL)));
    assert!(!press::is_suspend(&layout_press("z", 'z', Mods::NONE)));
    // Ctrl+Shift+Z is the field's redo
    assert!(!press::is_suspend(&layout_press(
        "z",
        'z',
        Mods::CTRL | Mods::SHIFT
    )));
    assert!(!press::is_suspend(&layout_press("y", 'y', Mods::CTRL)));
}
