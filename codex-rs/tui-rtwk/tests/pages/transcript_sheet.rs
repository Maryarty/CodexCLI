// test root: pages
//! The detailed transcript alone (Ctrl+T's presentation, oracle `pager_overlay/transcript.rs`):
//! the whole transcript with its reasoning, the pager's keys over the thread's follow
//! controller, the wheel; and the prompts browsed in the chat (oracle `app_backtrack.rs`,
//! `prompt_navigation.rs`).
//!
//! Deleted with the transcript sheet (a test-only stand-in for the overlay: production never had
//! it, the page shows the details in place): the title row of slashes, the status row naming the
//! select key, the two hint rows, the percent rule, closing the sheet and the owned sheet's lack
//! of chrome. They tested the stand-in's chrome; the keys and the browsing they reached are the
//! tests below.
//!
//! The kit's `sheet_basic` is a prompt, a reasoning summary and an answer of forty rows;
//! `sheet_prompts` is three prompts with a short answer each.

use crate::kit::{Owner, Screen};

fn reader() -> Screen {
    Screen::build(Owner::ChatLive)
        .size(60, 12)
        .fixture("sheet_basic")
        .view_only()
        .open()
}

#[test]
fn the_reader_shows_the_reasoning_the_chat_hides() {
    let mut s = reader();
    s.keys("home");
    s.assert_contains("hello");
    s.assert_contains("Detailed reasoning goes here.");
}

#[test]
fn up_down_and_the_page_keys_scroll_the_transcript() {
    let mut s = reader();
    // the chat's list starts at its last row: the reader shares it
    s.assert_contains("row 39");
    s.keys("home");
    s.assert_contains("hello");
    s.assert_absent("row 39");
    s.keys("down down down down");
    s.assert_absent("hello");
    s.keys("end");
    s.assert_contains("row 39");
    s.keys("pageup");
    s.assert_absent("row 39");
    s.keys("pagedown");
    s.assert_contains("row 39");
}

#[test]
fn the_wheel_scrolls_the_transcript() {
    let mut s = reader();
    s.wheel_up(5, 3, 3);
    s.assert_absent("row 39");
    s.wheel_down(5, 3, 30);
    s.assert_contains("row 39");
}

// ---- browsing prompts in the chat (oracle `app_backtrack.rs`, `prompt_navigation.rs`)

/// All three prompts in view at once.
fn tall() -> Screen {
    Screen::build(Owner::ChatLive)
        .size(100, 30)
        .fixture("sheet_prompts")
        .open()
}

#[test]
fn browsing_reverses_the_body_of_the_marked_prompt_only() {
    let mut s = tall();
    s.assert_text_style("third prompt", "!reversed");
    s.keys("esc esc");
    // the newest prompt is marked first
    s.assert_text_style("third prompt", "reversed");
    s.assert_text_style("second prompt", "!reversed");
    s.assert_text_style("first prompt", "!reversed");
    s.keys("left");
    s.assert_text_style("second prompt", "reversed");
    s.assert_text_style("third prompt", "!reversed");
}

#[test]
fn the_mark_goes_when_browsing_ends() {
    let mut s = tall();
    s.keys("esc esc");
    s.assert_text_style("third prompt", "reversed");
    s.keys("esc");
    s.assert_text_style("third prompt", "!reversed");
}

#[test]
fn a_marked_prompt_out_of_view_is_scrolled_into_view() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(60, 12)
        .fixture("sheet_basic")
        .open();
    // the chat starts at the end of a long answer: the prompt is far above
    s.assert_absent("hello");
    s.keys("esc esc");
    s.assert_contains("hello");
    s.assert_text_style("hello", "reversed");
    // the least that shows it: the reader does not jump to the top of the list
    s.keys("esc");
    s.keys("end");
    s.assert_absent("hello");
    s.keys("esc esc");
    s.assert_contains("hello");
}
