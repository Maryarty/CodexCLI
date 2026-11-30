// test root: pages
//! A queued `/ps` draws no popup: the oracle drains past it (`slash_dispatch.rs`
//! `queued_command_drain_result`: `Ps` is `Continue`, and `no_modal_or_popup_active` holds because
//! `add_ps_output` only inserts a history cell), so the follow-up queued after it goes out when the
//! running turn ends.

use crate::kit::{Owner, Screen};

const RUNNING: &str = include_str!("../oracle/fixtures/chat_commands_2/running.jsonl");
const DONE: &str = include_str!("../oracle/fixtures/chat_commands_2/done.jsonl");

#[test]
fn a_queued_ps_lets_the_queue_go_on() {
    let mut s = Screen::build(Owner::ChatNavPane).script(RUNNING).open();
    s.type_text("/ps").keys("tab");
    s.type_text("hello after ps").keys("tab");
    s.assert_no_turn();
    s.feed(DONE);
    s.assert_contains("Background terminals");
    s.assert_turn_texts(&["hello after ps"]);
}
