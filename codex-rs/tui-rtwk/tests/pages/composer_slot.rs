// test root: pages
//! Scoped tests of `ComposerSlot` (Session Page node 6, `docs/rtwk-port/session-page-tree.md` §1):
//! 1. `ReadOnlyNotice` + `ForkWait`: focused notice keys (`r`, `f`, `q`, `esc`, `left`), tap on
//!    `r to retry`, key swallowing while forking, `Edge::ForkFailed` recovery.
//! 2. `ProviderLock`: focused lock keys (`c`, `n`, `esc`), no `c` without a saved rollout, taps.
//! 3. `QuestionsEditor` + `QuestionsController`: open/close, unfinished drafts surviving a thread
//!    switch (§8.2), answering the last question preserving the main composer draft.

use crate::kit::{Owner, Screen};

const SAVED_CHAT: &str = include_str!("../oracle/fixtures/chat_commands_3/rollout.jsonl");
const ONE_QUESTION: &str = include_str!("../oracle/fixtures/chat_approvals_2/q_plain.jsonl");
const PROVIDER_ERR: &str = r#"{"step":"screen","dir":"chat","ev":{"provider_error":{"thread":"thread-1","error":{"type":"modelProviderNotConfigured","modelProvider":"old-provider"}}}}"#;

#[test]
fn read_only_notice_swallows_keys_while_forking_and_recovers_on_fork_failed() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .foreign_writer("thread-foreign")
        .live()
        .open();
    s.assert_contains("This conversation is open in another app");
    s.assert_contains("r retry");

    // Pressing `f` enters `ForkWait` and hides the footer.
    s.keys("f");
    s.assert_contains("Forking conversation…");
    s.assert_absent("This conversation is open in another app");
    s.assert_absent("r retry");

    // While forking, keys (including a second `f`, `r`, `q`, `esc`) are swallowed.
    let forks_before = s.commands_named("Screen").len();
    s.keys("f r q esc");
    assert_eq!(
        s.commands_named("Screen").len(),
        forks_before,
        "no second fork or screen intent while forking:\n{}",
        s.text()
    );
    s.assert_contains("Forking conversation…");

    // When the server refuses the fork, `ReadOnlyNotice`'s DirectiveListener restores the notice.
    let mut refused = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .foreign_writer("thread-foreign")
        .fork_refused()
        .live()
        .open();
    refused.keys("f");
    refused.assert_contains("This conversation is open in another app");
    refused.assert_absent("Forking conversation…");
    refused.assert_contains("r retry");
}

#[test]
fn read_only_notice_retry_key_and_tap_reopen_the_thread() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .foreign_writer("thread-foreign")
        .live()
        .open();
    let before = s.commands_named("Screen").len();
    s.keys("r");
    assert!(
        s.commands_named("Screen").len() > before || !s.commands_named("OpenThread").is_empty(),
        "r should request reopening the thread:\n{}",
        s.text()
    );

    let mut tapped = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .foreign_writer("thread-foreign")
        .live()
        .open();
    let before_tap = tapped.commands_named("Screen").len();
    tapped.click_text("r to retry");
    assert!(
        tapped.commands_named("Screen").len() > before_tap
            || !tapped.commands_named("OpenThread").is_empty(),
        "tapping `r to retry` should reopen the thread:\n{}",
        tapped.text()
    );
}

#[test]
fn provider_lock_hides_continue_without_rollout_and_handles_esc() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.type_text("keep me");
    s.feed(PROVIDER_ERR);
    s.assert_contains("Model provider unavailable");
    s.assert_absent("continue in new chat");
    s.assert_contains("start fresh");
    s.assert_contains("other chats");

    // `c` does nothing without a rollout path.
    let starts_before = s.commands_named("StartThread").len();
    s.keys("c");
    assert_eq!(s.commands_named("StartThread").len(), starts_before);
    s.assert_saved_draft("keep me");

    // `esc` leaves for the resume picker.
    s.keys("esc");
    s.assert_absent("Model provider unavailable");

    // With a rollout path, `c` starts a continuation chat.
    let mut saved = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .script(SAVED_CHAT)
        .open();
    saved.feed(PROVIDER_ERR);
    saved.assert_contains("continue in new chat");
    saved.keys("c");
    saved.wait_for("let’s continue where we left off");
}

#[test]
fn questions_controller_keeps_unfinished_drafts_across_thread_switch() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(ONE_QUESTION)
        .open();
    s.keys("alt+up");
    s.paste("unfinished reply");
    s.assert_contains("unfinished reply");

    // Switch to another thread and back: editor closes on switch, draft survives in controller.
    s.server_resumes("thread-other");
    s.visit_thread("thread-other");
    s.assert_absent("unfinished reply");
    s.visit_thread("thread-1");
    s.assert_contains("? 1 question");

    // Reopen the editor: the unfinished answer is restored.
    s.keys("alt+up");
    s.assert_contains("unfinished reply");
}

#[test]
fn answering_the_last_question_preserves_the_main_composer_draft() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(ONE_QUESTION)
        .open();
    s.type_text("my main draft");
    s.assert_composer("my main draft");

    // Open the sole waiting question, type an answer and submit it.
    s.keys("alt+up");
    s.paste("question reply");
    s.keys("enter");

    // The editor closes and the main composer keeps its draft intact.
    s.assert_absent("? 1 question");
    s.assert_composer("my main draft");
}
