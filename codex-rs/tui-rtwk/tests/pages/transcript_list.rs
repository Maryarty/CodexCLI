// test root: pages
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! The transcript is a lazy list (Flutter's `ListView.builder`): a thread of hundreds of turns
//! builds the rows in view and a few around them, and keeps no more than the list's own bound of
//! the ones the reader scrolled past, never the whole history. The proof counts the row elements
//! of the live tree (`Screen::built`); the oracle's own viewport over cached rows has no
//! counterpart here.

use rtwk::scroll::ListView;
use serde_json::{Value, json};

use crate::kit::{Owner, Screen, replay_turn};

/// The widget type of one row of the transcript list.
const ROW: &str = "MountedRow";

/// The rows a screen of the list shows and builds around its edges.
const WINDOW: usize = 24;

/// One finished turn: a prompt and its one-line answer.
fn turn(id: usize) -> Value {
    replay_turn(
        &format!("turn-{id}"),
        json!([
            {"type": "userMessage", "id": format!("user-{id}"), "clientId": null,
             "content": [{"type": "text", "text": format!("prompt {id:03}"), "text_elements": []}]},
            {"type": "agentMessage", "id": format!("agent-{id}"), "text": format!("answer {id:03}"),
             "phase": "final_answer", "memoryCitation": null, "moderation": null,
             "delivery": null, "questions": null}
        ]),
    )
}

/// A chat whose thread holds `n` turns, 80x24, a draft typed so that the footer is the
/// transcript's alone.
fn thread(n: usize) -> Screen {
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .replay(Vec::new())
        .open();
    s.wait_for("Ask Codex to do anything");
    s.history_page((1..=n).rev().map(turn).collect(), None);
    s.type_text("draft");
    s
}

#[test]
fn a_long_thread_builds_only_the_rows_it_shows() {
    let short = thread(20);
    let long = thread(400);
    long.assert_contains("answer 400");
    assert!(
        !long.text().contains("prompt 001"),
        "the first turn is far above:\n{}",
        long.text()
    );
    let (few, many) = (short.built(ROW), long.built(ROW));
    assert!(few > 0, "the short thread built no rows");
    // twenty times the history: the rows of one screenful, no more
    assert!(
        many <= few.max(WINDOW),
        "{many} rows built for 400 turns, {few} for 20"
    );
}

#[test]
fn a_reader_going_up_a_long_thread_keeps_the_lists_bound_of_rows_built() {
    let mut s = thread(400);
    let bound = ListView::DEFAULT_MAX_KEPT + WINDOW;
    let mut most = 0;
    // the wheel takes the reader up through the history, far past what the list keeps
    for _ in 0..80 {
        s.wheel_up(10, 10, 5);
        most = most.max(s.built(ROW));
    }
    assert!(
        !s.text().contains("answer 400"),
        "the reader is still at the end:\n{}",
        s.text()
    );
    assert!(
        most <= bound,
        "{most} rows built going up in 400 turns, a bound of {bound}"
    );
    // the control that takes the reader back to the last row: its turn is drawn again
    s.click_text("Back to bottom");
    s.assert_contains("answer 400");
}
