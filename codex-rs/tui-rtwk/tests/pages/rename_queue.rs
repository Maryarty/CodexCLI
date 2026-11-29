// test root: pages
//! A queued bare `/rename` opens its name dialog and the oracle sets no hold for it (`interaction.rs`
//! `show_rename_prompt`): the queue goes on when the popup is gone (`on_modal_or_popup_closed`). In
//! the port the page that ran the command resumes the queue when it is in front again, wherever the
//! user went while the dialog was open.

use crate::kit::{Owner, Screen};

const RUNNING: &str = include_str!("../oracle/fixtures/chat_commands_2/running.jsonl");
const DONE: &str = include_str!("../oracle/fixtures/chat_commands_2/done.jsonl");

#[test]
fn a_name_dialog_left_by_a_thread_switch_still_releases_the_queue_when_it_is_gone() {
    let mut s = Screen::build(Owner::ChatNavPane).script(RUNNING).open();
    s.type_text("/rename").keys("tab");
    s.type_text("hello after rename").keys("tab");
    s.feed(DONE);
    s.assert_contains("Name thread");
    s.assert_no_turn();
    s.server_resumes("thread-2").visit_thread("thread-2");
    s.assert_active_thread("thread-2");
    s.visit_thread("thread-1");
    s.assert_active_thread("thread-1");
    s.keys("esc");
    s.assert_absent("Name thread");
    s.assert_turn_texts(&["hello after rename"]);
}
