// test root: pages
//! What a queued slash command leaves the queue with, for the commands of the verb slices
//! (oracle `slash_dispatch.rs` `queued_command_drain_result`): `/mcp`, `/diff` and `/daemon` open
//! no popup when they run (a loading cell, an ask of the host), so the queue goes on past them;
//! `/feedback` and `/setup-default-sandbox` are `Stop`, the follow-up queued after them waits.

use codex_tui_core::app::Command;
use codex_tui_core::app::effects::Ask;

use crate::kit::{Owner, Screen};

const RUNNING: &str = include_str!("../oracle/fixtures/chat_commands_2/running.jsonl");
const DONE: &str = include_str!("../oracle/fixtures/chat_commands_2/done.jsonl");

/// A turn runs; `command` and then `follow_up` are queued behind it (Tab); the turn ends.
fn drained(script: &'static str, command: &str, follow_up: &str) -> Screen {
    let mut s = Screen::build(Owner::ChatNavPane).script(script).open();
    // Dismiss the slash command popup before queueing with Tab (commands with finite argument
    // completions like `/mcp` complete to `/mcp ` on Tab while the popup is open).
    s.type_text(command).keys("esc tab");
    s.type_text(follow_up).keys("tab");
    s.assert_no_turn();
    s.feed(DONE);
    s
}

fn asked(s: &Screen, ask: impl Fn(&Ask) -> bool) -> bool {
    s.commands()
        .iter()
        .any(|c| matches!(c, Command::Effect { ask: a, .. } if ask(a)))
}

#[test]
fn a_queued_mcp_lets_the_queue_go_on() {
    let s = drained(RUNNING, "/mcp", "hello after mcp");
    assert_eq!(s.request_params("mcpServerStatus/list").len(), 1);
    s.assert_turn_texts(&["hello after mcp"]);
}

#[test]
fn a_queued_diff_lets_the_queue_go_on() {
    let s = drained(RUNNING, "/diff", "hello after diff");
    assert!(asked(&s, |a| matches!(a, Ask::GitDiff { .. })));
    s.assert_turn_texts(&["hello after diff"]);
}

#[test]
fn a_queued_daemon_lets_the_queue_go_on() {
    let s = drained(RUNNING, "/daemon", "hello after daemon");
    s.assert_contains("Daemon");
    s.assert_turn_texts(&["hello after daemon"]);
}

#[test]
fn a_queued_feedback_holds_the_queue_behind_its_sheet() {
    let s = drained(RUNNING, "/feedback", "hello after feedback");
    s.assert_contains("How was this?");
    s.assert_no_turn();
}

#[test]
fn a_queued_elevate_sandbox_holds_the_queue() {
    const DEGRADED: &str = concat!(
        include_str!("../oracle/fixtures/chat_commands_2/running.jsonl"),
        "\n",
        r#"{"step":"screen","dir":"chat","ev":{"flags":{"allow_elevate_sandbox":true}}}"#,
        "\n",
        r#"{"step":"fact","feature":"windows_sandbox","fact":{"kind":"environment","mode":"unelevated","host":"local"}}"#,
    );
    let s = drained(DEGRADED, "/setup-default-sandbox", "hello after setup");
    assert_eq!(s.request_params("windowsSandbox/setupStart").len(), 1);
    s.assert_no_turn();
}
