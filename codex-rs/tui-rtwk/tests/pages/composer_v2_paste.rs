// test root: pages
//! `composer_v2::paste` mounted alone: `BurstKeys` over a `TextArea` with a host that records
//! what it was given as a paste, and `ClipboardImage` as a controller. Spec: the oracle's paste
//! burst tests (a terminal without bracketed paste sends a paste as keys under 8 ms apart:
//! one paste, a newline inside it, typing left alone, what is held settled by a timer).
#![allow(clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rtwk::editing::{TextArea, TextEditingController};
use rtwk::foundation::Listenable;
use rtwk_test::{Options, Tester};

use codex_tui_core::ids::ThreadId;
use codex_tui_rtwk::pages::session::composer_v2::paste::{
    BurstHost, BurstKeys, ClipboardImage, PasteBurst, REPEAT_WINDOW,
};

use crate::common::ms;

/// A draft that takes a paste as plain text and remembers each.
#[derive(Default)]
struct Host {
    pasted: RefCell<Vec<String>>,
    typing: Cell<bool>,
}

impl BurstHost for Host {
    fn paste(&self, text: &TextEditingController, pasted: &str) {
        self.pasted.borrow_mut().push(pasted.to_owned());
        text.insert(pasted);
    }
    fn slash_context(&self, text: &TextEditingController) -> bool {
        text.text().starts_with('/')
    }
    fn typing(&self) -> bool {
        self.typing.get()
    }
}

struct Rig {
    t: Tester,
    text: TextEditingController,
    burst: PasteBurst,
    host: Rc<Host>,
}

fn rig() -> Rig {
    let text = TextEditingController::default();
    let burst = PasteBurst::default();
    let host = Rc::new(Host::default());
    host.typing.set(true);
    let mut t = Tester::with(Options::new().size(30, 4));
    let area = TextArea::new()
        .controller(text.clone())
        .max_lines(3)
        .autofocus(true);
    t.pump_widget(BurstKeys {
        text: text.clone(),
        burst: burst.clone(),
        host: host.clone(),
        child: area.into(),
    });
    Rig {
        t,
        text,
        burst,
        host,
    }
}

impl Rig {
    fn says(&self) -> String {
        self.text.text().to_string()
    }
    fn pasted(&self) -> Vec<String> {
        self.host.pasted.borrow().clone()
    }
    /// Time passes: the timer of the burst is due.
    fn wait(&mut self, millis: u64) {
        self.t.pump_for(ms(millis));
    }
}

#[test]
fn keys_in_one_instant_are_one_paste_that_lands_when_nothing_follows() {
    let mut r = rig();
    r.t.type_text("hello world");
    // buffered: the field has seen none of it
    assert_eq!(r.says(), "");
    assert!(r.burst.in_burst());
    r.wait(20);
    assert_eq!(r.pasted(), vec!["hello world"]);
    assert_eq!(r.says(), "hello world");
    assert!(!r.burst.in_burst());
}

#[test]
fn slow_typing_is_typing() {
    let mut r = rig();
    for ch in ["a", "b", "c"] {
        r.t.type_text(ch);
        r.wait(50);
    }
    assert_eq!(r.says(), "abc");
    assert!(r.pasted().is_empty());
}

#[test]
fn one_fast_char_is_held_and_then_typed() {
    let mut r = rig();
    r.t.type_text("x");
    assert_eq!(r.says(), "");
    assert!(
        r.burst.in_burst(),
        "the first char is held for a second one"
    );
    r.wait(20);
    assert_eq!(r.says(), "x");
    assert!(r.pasted().is_empty());
}

#[test]
fn enter_inside_a_burst_is_a_newline_of_the_paste() {
    let mut r = rig();
    r.t.type_text("one\rtwo");
    r.wait(20);
    assert_eq!(r.pasted(), vec!["one\ntwo"]);
    assert_eq!(r.says(), "one\ntwo");
}

#[test]
fn a_shortcut_takes_the_burst_in_first() {
    let mut r = rig();
    r.t.type_text("abcd");
    r.t.press("ctrl+a");
    assert_eq!(r.pasted(), vec!["abcd"]);
    assert_eq!(r.says(), "abcd");
    assert_eq!(
        r.text.selection().extent_offset,
        0,
        "the shortcut ran after"
    );
}

#[test]
fn input_of_an_ime_is_not_held() {
    let mut r = rig();
    r.t.type_text("é");
    assert_eq!(r.says(), "é");
    assert!(!r.burst.in_burst());
}

#[test]
fn flush_puts_what_is_held_in_the_draft_now() {
    let mut r = rig();
    r.t.type_text("abc");
    assert_eq!(r.says(), "");
    assert!(r.burst.flush(&*r.host, &r.text));
    assert_eq!(r.pasted(), vec!["abc"]);
    assert_eq!(r.says(), "abc");
    assert!(!r.burst.in_burst());
    // nothing held, nothing to put
    assert!(!r.burst.flush(&*r.host, &r.text));
}

#[test]
fn keys_that_are_commands_are_left_alone() {
    let mut r = rig();
    r.host.typing.set(false);
    r.t.type_text("abcdef");
    assert_eq!(r.says(), "abcdef");
    assert!(r.pasted().is_empty());
    assert!(!r.burst.in_burst());
}

#[test]
fn a_burst_that_the_clock_forgot_is_settled_by_the_timer() {
    let mut r = rig();
    r.t.type_text("abc");
    r.wait(5);
    // not yet due
    assert_eq!(r.says(), "");
    r.wait(100);
    assert_eq!(r.says(), "abc");
}

// ---------------------------------------------------------------------- the clipboard --

#[test]
fn ctrl_v_asks_for_a_read_and_its_key_repeat_does_not() {
    let clipboard = ClipboardImage::default();
    let thread = ThreadId::new("t");
    let first = clipboard.ask(&thread, ms(1000)).expect("a read");
    assert_eq!(first.number, 1);
    assert_eq!(clipboard.pending(), Some(first));
    // the key repeat inside the window is the first one's
    assert!(
        clipboard
            .ask(&thread, ms(1000) + REPEAT_WINDOW / 2)
            .is_none()
    );
    // a later press is a new read, and the old one is no one's
    let second = clipboard
        .ask(&thread, ms(1000) + REPEAT_WINDOW)
        .expect("another");
    assert_eq!(second.number, 2);
    assert_eq!(clipboard.pending(), Some(second));
}

#[test]
fn a_finished_read_is_given_back_once_and_the_listeners_hear_of_both_ends() {
    let clipboard = ClipboardImage::default();
    let heard = Rc::new(Cell::new(0));
    let counter = heard.clone();
    clipboard
        .listenable()
        .add_listener(Rc::new(move || counter.set(counter.get() + 1)));
    let thread = ThreadId::new("t");
    let read = clipboard.ask(&thread, ms(0)).expect("a read");
    assert_eq!(heard.get(), 1);
    assert_eq!(clipboard.finish(), Some(read));
    assert_eq!(heard.get(), 2);
    assert!(clipboard.pending().is_none());
    assert!(clipboard.finish().is_none());
}
