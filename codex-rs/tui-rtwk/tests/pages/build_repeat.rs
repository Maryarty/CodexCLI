// test root: pages
//! `build` writes nothing (R14 of the architecture; Flutter's `reassemble`): the proof is here,
//! not in `tests/rules/build_purity.rs`, whose scan by method name is a diagnostic that cannot see
//! a write behind a helper. Each screen is brought to a state a user would see, then every
//! element is built again, with no key and no time, and nothing may differ: the frame, what the
//! host was asked, the model, the controllers of the thread (`Screen::assert_rebuild_changes_nothing`).
//!
//! What they cannot see is a write that a build repeats with the same value: a cell mirrored from
//! the same inputs on every build. Those are kept out by the scan, by the review, and by the
//! behaviour of the value where it is told now: the sparkle's frame follows its own ticks
//! (`the_sparkle_frame_moves_with_its_tick_not_with_a_rebuild`), the keymap and the backend
//! control's chord reach the key handler (`a_rebound_leader_chord_reaches_the_page_key_handler`,
//! `services::shell_cycle`).

use std::time::Duration;

use crate::kit::{Owner, Screen};

/// Rebuilds a test does: enough that a build which counts, queues or draws anew shows.
const ROUNDS: usize = 5;

const IDLE: &str = include_str!("../../src/pages/session/footer/fixtures/footer_idle.jsonl");
const RUNNING: &str = include_str!("../oracle/fixtures/composer_2/running.jsonl");
const ASTRA: &str = include_str!("../oracle/fixtures/pane_footer_1/astra.jsonl");

/// The sparkle's palette (`palette()`), the one the dots need to show.
const FOREGROUND: u32 = 0xe6_d8_ff;
const BACKGROUND: u32 = 0x24_1b_35;

fn facts(json: &str) -> String {
    format!(r#"{{"step":"screen","dir":"chat","ev":{{"status":{json}}}}}"#)
}

/// A turn in flight that has streamed some of its answer, a draft in the composer.
const STREAMING: &str = concat!(
    r#"{"step":"seed","seed":"session","thread":"thread-1"}"#,
    "\n",
    r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
    "\n",
    r#"{"step":"notify","message":{"method":"item/agentMessage/delta","params":{"threadId":"thread-1","turnId":"turn-1","itemId":"msg-1","delta":"Looking at the tree.\n\nThree files changed."}}}"#,
    "\n",
);

#[test]
fn a_chat_with_a_streaming_thread_builds_the_same_again() {
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(STREAMING)
        .open();
    s.type_text("and the tests?");
    s.assert_contains("Three files changed.");
    s.assert_contains("and the tests?");
    s.assert_rebuild_changes_nothing(ROUNDS);
}

#[test]
fn an_idle_chat_with_a_finished_turn_builds_the_same_again() {
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(IDLE)
        .open();
    s.feed(&facts(
        r#"{"model":"gpt-5.4","effort":"high","items":["model-with-reasoning"]}"#,
    ));
    s.assert_rebuild_changes_nothing(ROUNDS);
}

#[test]
fn a_composer_with_a_queue_builds_the_same_again() {
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(RUNNING)
        .open();
    for text in ["queue me", "and me"] {
        s.type_text(text).keys("tab");
        s.assert_contains(&format!("↳ {text}"));
    }
    s.type_text("a draft after them");
    s.assert_rebuild_changes_nothing(ROUNDS);
}

/// The status line's effort ignition is one owner's clock (`Effort::over`): a rebuild in the
/// middle of the transition, and after it, does not restart it or move its frame.
#[test]
fn the_footer_with_an_effort_builds_the_same_again_through_its_ignition() {
    let mut s = Screen::build(Owner::UiPane)
        .size(40, 8)
        .live()
        .dark()
        .open();
    let effort = |level: &str| {
        facts(&format!(
            r#"{{"model":"gpt-5.4","effort":"{level}","items":["model-with-reasoning"]}}"#
        ))
    };
    s.feed(&effort("high"));
    s.feed(&effort("ultra"));
    s.wait(1_300);
    s.assert_contains("U L T R A");
    s.assert_rebuild_changes_nothing(ROUNDS);
    s.wait(4_000);
    s.assert_contains("gpt-5.4 ultra");
    s.assert_rebuild_changes_nothing(ROUNDS);
}

fn astra_chat() -> Screen {
    Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(ASTRA)
        .terminal_colors(FOREGROUND, BACKGROUND)
        .open()
}

#[test]
fn the_sparkle_on_show_builds_the_same_again() {
    let mut s = astra_chat();
    s.wait(2_000);
    s.assert_dots_lit(true, "two seconds into the show");
    s.assert_rebuild_changes_nothing(ROUNDS);
}

/// The dots are painted at the time of their tick (`FRAME_TICK`), judged where the controller
/// is told; a rebuild between two ticks paints what the last tick found, whatever the clock says.
#[test]
fn the_sparkle_frame_moves_with_its_tick_not_with_a_rebuild() {
    let mut s = astra_chat();
    s.wait(2_000);
    s.assert_dots_lit(true, "two seconds into the show");
    s.assert_rebuild_changes_nothing_in(3, Duration::from_millis(4));
}

#[test]
fn a_sparkle_that_is_over_stays_over_through_rebuilds() {
    let mut s = astra_chat();
    s.wait(16_000);
    s.assert_dots_lit(false, "past the deadline");
    s.assert_rebuild_changes_nothing(ROUNDS);
    s.wait(2_000);
    s.assert_dots_lit(false, "it never comes back");
}

#[test]
fn a_chat_before_its_thread_starts_builds_the_same_again() {
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .live()
        .held_start()
        .open();
    s.type_text("draft in progress");
    s.assert_contains("› draft in progress");
    s.assert_rebuild_changes_nothing(ROUNDS);
}

#[test]
fn the_first_launch_builds_the_same_again() {
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .live()
        .first_login()
        .open();
    s.assert_rebuild_changes_nothing(ROUNDS);
}

/// The keymap reaches the page's key handler, which reads it between builds (told by
/// `did_change_dependencies`, not by a build): the leader chord of `/presets` is the user's.
#[test]
fn a_rebound_leader_chord_reaches_the_page_key_handler() {
    const MENU: &str = "n · new   s · from settings   e · edit   d · delete   esc · close";
    let mut s = Screen::build(Owner::UiPane).size(80, 24).live().open();
    s.keys("ctrl+x p");
    s.assert_contains(MENU);
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .live()
        .keymap(&[("chat.open_presets", "ctrl+x y")])
        .open();
    s.keys("ctrl+x p");
    s.assert_absent(MENU);
    s.keys("backspace ctrl+x y");
    s.assert_contains(MENU);
}
