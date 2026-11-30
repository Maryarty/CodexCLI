//! `build` writes nothing (R14 of the architecture, as Flutter has it: `build` is a pure function
//! of the widget, the state and what it depends on; a value changes in a handler, in
//! `init_state`, `did_update_widget` or `did_change_dependencies`, and a controller is started
//! there, never from the build that paints it). The plan: core-session-simplification §5.1.
//!
//! THIS SCAN IS A DIAGNOSTIC, NOT THE GUARANTEE (person 2026-11-30). It reads names, so it does
//! not see a write behind a helper (`Chat::tell` and `Sparkle::verdict` were two, called from
//! `build` and invisible here), a function the build calls (`fn body`, `fn slot`), or a method of
//! another name (`cancel_timer`, `schedule`). What guarantees the rule is behaviour:
//! `tests/pages/build_repeat.rs` builds every element of a screen again, with no input and no
//! time, and nothing the build could have written may differ (`Screen::assert_rebuild_changes_nothing`).
//! This scan stays because it names the offender at its line, and its ratchet only falls.
//!
//! The scan: the body of every `fn build` and `fn view` in `src/` (a closure inside it is
//! the body's too) calls none of `.set(`, `.borrow_mut(`, `.know(`, `.forward(`, `.stop(` or the
//! mutators of a controller (`.set_value(`, `.animate_to(`, `.jump_to(`, `.set_duration(`). It
//! is by the method's name, not its type, so it also sees a handler that is written as a
//! closure in `build` (it runs later, but the name is the same): those stay in
//! `build_purity_ratchets.txt` with their reason, and a new one is a new violation. The format
//! is `holes_ratchets.txt`'s: `ratchet <rule> <file> <count>`; a count that falls is written
//! down, so the numbers only go down.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::disallowed_methods)]

use crate::adr013::{at, code_tokens, matching, report_in, starts};
use crate::layers::srcscan::{crate_dir, sources_of};

const RATCHETS: &str = "tests/rules/build_purity_ratchets.txt";
const RULE: &str = "build_purity";

/// What a `build` must not call: a write, and what starts or moves a controller.
const WRITERS: &[&str] = &[
    "set",
    "borrow_mut",
    "know",
    "forward",
    "stop",
    "set_value",
    "animate_to",
    "jump_to",
    "set_duration",
];

/// The functions that make the interface from the state.
const BUILDERS: &[&str] = &["build", "view"];

/// The token range of the body of the function whose name is at `name` (`fn` is the token
/// before), or none for a declaration without one.
fn body_of(tokens: &[String], name: usize) -> Option<(usize, usize)> {
    let mut i = name + 1;
    // generics and the parameters, then the return type and the where clause up to the `{`
    while i < tokens.len() {
        match tokens[i].as_str() {
            "(" => i = matching(tokens, i),
            ";" => return None,
            "{" => return Some((i, matching(tokens, i))),
            _ => {}
        }
        i += 1;
    }
    None
}

/// The calls of a writer inside the builders of `text`, one per call.
fn writes_in_build(text: &str) -> usize {
    let tokens = code_tokens(text);
    let mut count = 0;
    let mut i = 0;
    while i < tokens.len() {
        // a test module is not an interface
        if starts(&tokens, i, &["#", "[", "cfg", "(", "test", ")", "]", "mod"]) {
            let open = (i..tokens.len()).find(|k| at(&tokens, *k) == "{");
            if let Some(open) = open {
                i = matching(&tokens, open) + 1;
                continue;
            }
        }
        if at(&tokens, i) == "fn"
            && BUILDERS.contains(&at(&tokens, i + 1))
            && let Some((open, close)) = body_of(&tokens, i + 1)
        {
            count += (open..close)
                .filter(|k| {
                    at(&tokens, *k) == "."
                        && WRITERS.contains(&at(&tokens, k + 1))
                        && at(&tokens, k + 2) == "("
                })
                .count();
            // the body is read whole; a `fn build` nested in it is counted once, with it
            i = close;
        }
        i += 1;
    }
    count
}

fn writes_by_file() -> Vec<String> {
    let mut found = Vec::new();
    for (name, text) in sources_of("src") {
        for _ in 0..writes_in_build(&text) {
            found.push(name.clone());
        }
    }
    found
}

#[test]
fn build_writes_nothing_beyond_the_ratchet() {
    let file = std::fs::read_to_string(crate_dir().join(RATCHETS)).expect("read the ratchets");
    let report = report_in(RULE, &writes_by_file(), &file, RATCHETS);
    assert!(
        report.is_empty(),
        "R14: `build` and `view` change nothing (a value is told in a handler, `init_state`, \
         `did_update_widget` or `did_change_dependencies`; a controller is started there). This \
         scan is a diagnostic by name (the guarantee is tests/pages/build_repeat.rs); the ratchet \
         is {RATCHETS}: {report:#?}"
    );
}

#[test]
fn the_build_scan_bites() {
    // each writer in a `build` is counted; a closure in the body is the body's
    for writer in WRITERS {
        let text = format!(
            "impl State for S {{\n    fn build(&self) {{\n        c.{writer}(1);\n    }}\n}}\n"
        );
        assert_eq!(writes_in_build(&text), 1, "{writer}");
    }
    assert_eq!(
        writes_in_build(
            "fn view(x: &X) -> W {\n    let f = move |v| { x.cell.set(v) };\n    f\n}\n"
        ),
        1
    );
    // the same calls in a handler, `init_state` or `did_update_widget` are what the rule asks for
    assert_eq!(
        writes_in_build(
            "fn init_state(&mut self) { self.clock.forward(None, cx); }\n\
             fn did_update_widget(&mut self) { self.cell.set(1); self.s.borrow_mut().x(); }\n\
             fn update(&mut self) { self.cell.set(1); }\n"
        ),
        0
    );
    // a read, a builder method of the same name as a writer's prefix, a string and a comment
    // are not a write; a declaration without a body is skipped
    assert_eq!(
        writes_in_build(
            "fn build(&self) -> W {\n    // c.set(1)\n    let s = \"c.set(1)\";\n    \
             c.set_style(s).forward_to(1).borrow()\n}\ntrait T { fn build(&self); }\n"
        ),
        0
    );
    // a test module is out; what follows it is read again
    assert_eq!(
        writes_in_build(
            "#[cfg(test)]\nmod tests {\n    fn build() { c.set(1); }\n}\nfn build() { c.stop(); }\n"
        ),
        1
    );
}
