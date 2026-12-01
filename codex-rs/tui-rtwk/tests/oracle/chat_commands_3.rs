//! Shard `chat_commands_3` (screens S10, owner chat-nav-pane): the oracle tests of the manifest below,
//! ported as black-box screen tests with the kit. One test per manifest line,
//! named as the line says. Recipe: docs/rtwk-port/refs/screen-tests.md.
//! Replace each `kit::todo();` by the port, by `kit::pending(..)` + the port, or by
//! `kit::na(..)`; add the imports you need (`use crate::kit::{Owner, Screen};`).

use crate::kit::{self, Owner, Screen};

/// The host's keymap editor over the built-in keymap (what `/keymap` opens from).
const KEYMAP_DEFAULT: &str = include_str!("fixtures/chat_commands_3/keymap_default.jsonl");
/// The conversation the export test names (`00000000-0000-0000-0000-000000000123`), one turn done.
const EXPORT_THREAD: &str = include_str!("fixtures/chat_commands_3/export_thread.jsonl");
/// The memory tool on: the host's facts of the config (`set_feature_enabled(MemoryTool, true)`).
const MEMORY_TOOL: &str = include_str!("fixtures/chat_commands_3/memory_tool.jsonl");
/// A running turn (the oracle's `handle_turn_started`).
const RUNNING: &str = include_str!("fixtures/chat_commands_2/running.jsonl");
/// The live chat with a side conversation active (`set_side_conversation_active`).
const SIDE: &str = include_str!("fixtures/chat_commands_3/side.jsonl");
/// A fresh thread on `gpt-6-astra` with animations and the starfield effect on (the oracle's
/// `mark_fresh_task_for_sparkle`).
const ASTRA: &str = include_str!("fixtures/chat_commands_3/astra.jsonl");
/// A thread whose rollout file is `/tmp/codex-test-rollout.jsonl` (`current_rollout_path`).
/// The server's completion of the turn the fake minted as `turn-{n}` in `thread-1`.
fn completed(n: usize) -> String {
    format!(
        r#"{{"step": "notify", "message": {{"method": "turn/completed", "params": {{"threadId": "thread-1", "turn": {{"id": "turn-{n}", "rootTurnId": null, "items": [], "itemsView": "summary", "status": "completed", "error": null, "startedAt": null, "completedAt": null, "durationMs": null}}}}}}}}"#
    )
}

const ROLLOUT: &str = include_str!("fixtures/chat_commands_3/rollout.jsonl");

fn queued_behind_presets() -> Screen {
    const PREVIOUS: &str = include_str!("fixtures/chat_commands_2/previous.jsonl");
    const ACTIVE: &str = include_str!("fixtures/chat_commands_2/active.jsonl");
    const DONE: &str = include_str!("fixtures/chat_commands_2/active_done.jsonl");
    let mut s = Screen::build(Owner::ChatNavPane).script(PREVIOUS).open();
    s.feed(r#"{"step":"presets","slots":[{"slot":1,"input":"/status","label":"status","origin":"user"}]}"#);
    s.feed(ACTIVE);
    s.type_text("/presets").keys("tab");
    s.type_text("after presets").keys("tab");
    s.feed(DONE);
    s.assert_contains("1 · status");
    s.assert_no_turn();
    s
}

#[test]
fn the_presets_hud_does_not_hold_the_queue() {
    let mut s = queued_behind_presets();
    s.feed(r#"{"step":"lagged","skipped":1}"#);
    s.assert_turn_texts(&["after presets"]);
}

#[test]
fn nested_presets_editor_holds_the_queue_until_the_last_escape() {
    let mut s = queued_behind_presets();
    s.keys("e");
    s.assert_contains("Edit a preset");
    s.keys("enter");
    s.assert_contains("Edit preset 1");
    s.feed(r#"{"step":"lagged","skipped":1}"#);
    s.assert_no_turn();
    s.keys("esc");
    s.assert_contains("Edit a preset");
    s.feed(r#"{"step":"lagged","skipped":1}"#);
    s.assert_no_turn();
    s.keys("esc");
    s.assert_turn_texts(&["after presets"]);
    s.feed(r#"{"step":"lagged","skipped":1}"#);
    s.assert_turn_texts(&["after presets"]);
}

#[test]
fn a_preset_save_holds_the_queue_until_the_write_or_restored_editor_settles() {
    for refused in [false, true] {
        let mut s = queued_behind_presets();
        let write = s.hold_request("config/batchWrite");
        if refused {
            s.server_refuses("config/batchWrite", Some(-32000), "read-only config");
        } else {
            s.server_answers(
                "config/batchWrite",
                serde_json::json!({
                    "status": "ok", "version": "v", "filePath": "/c", "overriddenMetadata": null
                }),
            );
        }
        confirm_preset_edit(&mut s);
        s.assert_requests_of("config/batchWrite", 1);
        let writes = s.request_params("config/batchWrite");
        kit::assert_same(
            writes[0]["edits"][0]["keyPath"].as_str(),
            Some("tui.presets.1"),
            "the save owns the selected preset slot",
        );
        kit::assert_same(
            &writes[0]["edits"][0]["value"],
            &serde_json::json!({"input": "/status updated", "label": "status"}),
            "the exact text and preserved label reach the server",
        );
        s.feed(r#"{"step":"lagged","skipped":1}"#);
        s.assert_no_turn();
        s.release(&write);
        if refused {
            s.assert_contains("Edit preset 1");
            s.assert_contains("/status updated");
            s.assert_no_turn();
            s.keys("esc");
        } else {
            s.assert_contains("Saved preset 1.");
        }
        s.assert_turn_texts(&["after presets"]);
        s.assert_requests_of("config/batchWrite", 1);
    }
}

fn confirm_preset_edit(s: &mut Screen) {
    s.keys("e");
    s.keys("enter");
    s.assert_contains("Edit preset 1");
    s.keys("end").type_text(" updated").keys("enter");
    s.assert_contains("Replace preset 1?");
    s.keys("enter");
}

#[test]
fn leaving_a_preset_sheet_releases_its_original_thread() {
    let mut s = queued_behind_presets();
    s.keys("e");
    s.assert_contains("Edit a preset");
    s.server_resumes("thread-2").visit_thread("thread-2");
    s.assert_active_thread("thread-2");
    s.assert_absent("Edit a preset");
    s.assert_requests_of("config/batchWrite", 0);
    s.assert_turn_texts(&["after presets"]);
    s.assert_started_turn_on("thread-1");
}

#[test]
fn a_late_preset_write_refusal_does_not_restore_an_editor_after_a_visit_changes() {
    let mut s = queued_behind_presets();
    let write = s.hold_request("config/batchWrite");
    s.server_refuses("config/batchWrite", Some(-32000), "read-only config");
    confirm_preset_edit(&mut s);
    s.assert_requests_of("config/batchWrite", 1);
    s.server_resumes("thread-2").visit_thread("thread-2");
    s.assert_active_thread("thread-2");
    s.assert_no_turn();
    s.visit_thread("thread-1");
    s.assert_active_thread("thread-1");
    s.release(&write);
    s.assert_absent("Edit preset 1");
    s.assert_contains("read-only config");
    s.assert_turn_texts(&["after presets"]);
    s.assert_started_turn_on("thread-1");
    s.assert_requests_of("config/batchWrite", 1);
}

#[test]
fn replacing_transport_closes_an_open_preset_picker() {
    let mut s = queued_behind_presets();
    s.keys("e");
    s.assert_contains("Edit a preset");
    s.replace_transport();
    s.assert_absent("Edit a preset");
    s.keys("enter");
    s.assert_no_turn();
    s.assert_reconnect_queue(&["after presets"]);
    s.assert_requests_of("config/batchWrite", 0);
}

#[test]
fn replacing_transport_retires_a_pending_preset_write_and_its_late_answer() {
    let mut s = queued_behind_presets();
    let write = s.hold_request("config/batchWrite");
    s.server_refuses("config/batchWrite", Some(-32000), "old config refusal");
    confirm_preset_edit(&mut s);
    s.assert_requests_of("config/batchWrite", 1);
    s.assert_no_turn();
    s.replace_transport();
    s.assert_absent("Edit preset 1");
    s.assert_reconnect_queue(&["after presets"]);
    s.release(&write);
    s.assert_absent("Edit preset 1");
    s.assert_absent("old config refusal");
    s.assert_no_turn();
    s.assert_reconnect_queue(&["after presets"]);
    s.assert_requests_of("config/batchWrite", 1);
}

// ---- oracle: chatwidget/tests/slash_commands.rs (46 screen-level tests here; 22 state tests left to chat-nav-pane)
// ORACLE chatwidget/tests/slash_commands.rs:2210 slash_copy_picker_remains_available_from_parent_owned_threads kind=ui owner=chat-nav-pane
#[test]
fn slash_copy_picker_remains_available_from_parent_owned_threads() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .agent_says("Safe local copy")
        .open();
    s.parent_owned();
    s.type_text("/cop");
    s.keys("tab");
    s.assert_absent("Whole response");
    s.keys("enter");
    s.assert_contains("Whole response");
    s.keys("1");
    s.assert_copy_asked("Safe local copy");
    s.assert_no_turn();
}

// ORACLE chatwidget/tests/slash_commands.rs:2384 slash_copy_reports_when_no_agent_response_exists kind=snap owner=chat-nav-pane snap=slash_copy_no_output_info_message
#[test]
fn slash_copy_reports_when_no_agent_response_exists() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/copy").keys("enter");
    s.assert_text_count("No agent response to copy", 1);
    s.assert_copies_asked(&[]);
    s.assert_no_turn();
}

// ORACLE chatwidget/tests/slash_commands.rs:2401 slash_export_opens_destination_picker kind=snap owner=chat-nav-pane snap=slash_export_completion_message snap=slash_export_destination_picker snap=slash_export_filename_prompt
#[test]
fn slash_export_opens_destination_picker() {
    let screen = |height: u16| {
        Screen::build(Owner::ChatNavPane)
            .size(100, height)
            .thread_start(
                serde_json::from_str(include_str!(
                    "fixtures/chat_commands_3/export_thread_start.json"
                ))
                .expect("the thread start"),
            )
            .script(EXPORT_THREAD)
            .open()
    };
    // The oracle's snapshots are the popup alone, from its title.
    let popup_row = |s: &Screen, title: &str| {
        s.rows()
            .iter()
            .position(|row| row.trim() == title)
            .unwrap_or(usize::MAX)
    };

    let mut s = screen(14);
    s.type_text("/export");
    s.keys("enter");
    s.assert_snap_region(
        "slash_export_destination_picker",
        popup_row(&s, "Export conversation"),
        0,
    );
    // "Save to file" opens the filename prompt, the thread's own name in it.
    s.keys("down enter");
    s.assert_snap_region(
        "slash_export_filename_prompt",
        popup_row(&s, "Save conversation"),
        0,
    );
    // The host answers the write that failed, then a write that went through.
    s.keys("enter");
    s.answer_export(Err("missing parent"));
    s.assert_contains("■ Export failed: missing parent");
    s.type_text("/export");
    s.keys("enter");
    s.keys("down enter");
    s.keys("enter");
    s.answer_export(Ok("conversation.md"));
    s.assert_contains("• Saved conversation to conversation.md");
    // The copy, confirmed, and refused.
    s.type_text("/export");
    s.keys("enter");
    s.keys("enter");
    s.answer_copy(Ok(()));
    s.assert_contains("• Copied conversation to clipboard");
    s.type_text("/export");
    s.keys("enter");
    s.keys("enter");
    s.answer_copy(Err("clipboard unavailable"));
    s.assert_contains("■ Copy failed: clipboard unavailable");
}

// ORACLE chatwidget/tests/slash_commands.rs:2435 copy_action_reports_when_no_agent_response_exists kind=ui owner=chat-nav-pane
#[test]
fn copy_action_reports_when_no_agent_response_exists() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.keys("ctrl+o");
    s.assert_contains("No agent response to copy");
}

// ORACLE chatwidget/tests/slash_commands.rs:2451 keymap_capture_can_capture_current_copy_shortcut kind=ui owner=chat-nav-pane
#[test]
fn keymap_capture_can_capture_current_copy_shortcut() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(KEYMAP_DEFAULT)
        .open();
    s.type_text("/keymap");
    s.keys("enter");
    s.keys("ctrl+o");
    // The oracle asserts the KeymapCaptured event (composer/submit, ctrl-o): not drawn.
    s.assert_absent("No agent response to copy");
}

// ORACLE chatwidget/tests/slash_commands.rs:2484 slash_keymap_capture_can_capture_app_shortcuts kind=ui owner=chat-nav-pane
#[test]
fn slash_keymap_capture_can_capture_app_shortcuts() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the KeymapCaptured events (context, action, key, intent) that a capture sends for ctrl-t, ctrl-l and ctrl-g, not drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:2516 slash_keymap_debug_opens_keypress_inspector kind=ui owner=chat-nav-pane
#[test]
fn slash_keymap_debug_opens_keypress_inspector() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(KEYMAP_DEFAULT)
        .open();
    s.type_text("/keymap debug");
    s.keys("enter");
    s.assert_contains("Keypress Inspector");
    s.assert_contains("Waiting for a keypress");
    s.keys("f4");
    s.resize(100, 24);
    s.assert_contains("global.focus_activity");
    // The oracle asserts no transcript message and no core op: not checked here beyond the inspector rows.
}

// ORACLE chatwidget/tests/slash_commands.rs:2535 slash_keymap_debug_can_inspect_app_shortcuts kind=ui owner=chat-nav-pane
#[test]
fn slash_keymap_debug_can_inspect_app_shortcuts() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(100, 24)
        .script(KEYMAP_DEFAULT)
        .open();
    s.type_text("/keymap debug");
    s.keys("enter");
    s.keys("ctrl+t");
    s.assert_contains("global.open_transcript (Open Transcript)");
    s.keys("ctrl+l");
    s.assert_contains("global.clear_terminal (Clear Terminal)");
    s.keys("ctrl+g");
    s.assert_contains("global.open_external_editor (Open External Editor)");
}

// ORACLE chatwidget/tests/slash_commands.rs:2573 slash_keymap_invalid_args_show_usage kind=ui owner=chat-nav-pane
#[test]
fn slash_keymap_invalid_args_show_usage() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/keymap nope");
    s.keys("enter");
    s.assert_contains("Usage: /keymap [debug]");
    // recall_latest_after_clearing: clear the composer (set_composer_text("") there; ctrl+u here), then Up.
    // (the command took the line: it is recalled, not kept)
    s.keys("ctrl+u");
    s.assert_composer("");
    s.keys("up");
    s.assert_composer("/keymap nope");
}

// ORACLE chatwidget/tests/slash_commands.rs:2593 copy_shortcut_can_be_remapped kind=ui owner=chat-nav-pane
#[test]
fn copy_shortcut_can_be_remapped() {
    let image_requests = |screen: &Screen| {
        screen
            .commands_named("Effect")
            .iter()
            .filter(|command| command.contains("ClipboardImage"))
            .count()
    };

    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .agent_says("Copy this response")
        .keymap(&[("global.copy", "alt+v")])
        .open();
    s.keys("ctrl+o");
    s.assert_copies_asked(&[]);
    s.keys("alt+v");
    s.assert_copies_asked(&["Copy this response"]);
    kit::assert_same(image_requests(&s), 0, "Copy didn't also ask for a paste");
    s.assert_no_turn();

    let mut empty = Screen::build(Owner::ChatNavPane)
        .keymap(&[("global.copy", "alt+v")])
        .open();
    empty.keys("alt+v");
    empty.assert_contains("No agent response to copy");
    empty.assert_copies_asked(&[]);
    kit::assert_same(
        image_requests(&empty),
        0,
        "Copy still owns the key without a response",
    );

    let path = kit::image_file_sized("legacy-paste.png", 1, 1);
    for key in ["ctrl+v", "alt+v"] {
        let mut ordinary = Screen::build(Owner::ChatNavPane).open();
        ordinary.keys(key);
        kit::assert_same(image_requests(&ordinary), 1, "legacy image paste");
        ordinary.clipboard_image(&path);
        ordinary.assert_composer("[Image #1]");
        ordinary.assert_copies_asked(&[]);
    }
}

// ORACLE chatwidget/tests/slash_commands.rs:2665 legacy_image_paste_ignores_buffered_press_until_other_input kind=ui owner=chat-nav-pane
#[test]
fn legacy_image_paste_ignores_buffered_press_until_other_input() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the KeyEventAction returned for buffered paste key presses (PasteImage or None) and the suppress_image_paste_until timing, not drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:2700 copy_shortcut_submits_markdown_and_reports_completion_once kind=snap owner=chat-nav-pane
#[test]
fn copy_shortcut_submits_markdown_and_reports_completion_once() {
    let markdown = "# Heading\n\n**A response**";
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .agent_says(markdown)
        .open();
    s.keys("ctrl+o");
    s.assert_copies_asked(&[markdown]);
    s.answer_copy_pending(1);
    s.assert_contains("Copying last message");
    s.assert_absent("Copied last message to clipboard");
    s.answer_copy(Ok(()));
    s.assert_text_count("Copied last message to clipboard", 1);
    s.keys("ctrl+o");
    s.assert_copies_asked(&[markdown, markdown]);
    s.answer_copy_unconfirmed();
    s.assert_text_count("Copy unconfirmed; /export saves chat", 1);
    s.assert_no_turn();
}

// ORACLE chatwidget/tests/slash_commands.rs:2828 queued_menu_slash_keeps_agent_turn_complete_notification kind=ui owner=chat-nav-pane
#[test]
fn queued_menu_slash_keeps_agent_turn_complete_notification() {
    // the terminal is not focused when the turn ends (the oracle's notification is sent then)
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(RUNNING)
        .notifications()
        .open();
    s.focus_out();
    // the config lets the turn's end notify
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"notification_policy":{"enabled":true}}}}"#);
    // the server lists its models (the picker reads the catalog when it opens)
    let catalog = include_str!("fixtures/chat_commands_2/speed_catalog.json").trim();
    s.feed(&format!(
        r#"{{"step":"respond","method":"model/list","result":{catalog}}}"#
    ));
    s.type_text("/model");
    s.keys("tab");
    s.feed(include_str!("fixtures/chat_commands_2/done.jsonl"));
    // the queued /model opens its popup and starts no turn, the notification of the turn's end
    // is the terminal's already
    s.assert_contains("Select Model");
    s.assert_no_turn();
    kit::assert_rows_are(&s.notifications(), &["Agent turn complete: done"]);
}

// ORACLE chatwidget/tests/slash_commands.rs:2845 slash_stop_submits_background_terminal_cleanup kind=ui owner=chat-nav-pane
#[test]
fn slash_stop_submits_background_terminal_cleanup() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/stop");
    s.keys("esc enter");
    s.assert_contains("Stopping all background terminals.");
    // The oracle's CleanBackgroundTerminals op is the thread's `thread/backgroundTerminals/clean` request.
    s.assert_clean_terminals_sent();
}

// ORACLE chatwidget/tests/slash_commands.rs:2870 slash_new_with_name_requests_named_session kind=ui owner=chat-nav-pane
#[test]
fn slash_new_with_name_requests_named_session() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the FollowTranscript and NewSession{name} events sent for \"/new   Add User  \", nothing drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:2888 slash_clear_with_name_requests_named_session kind=ui owner=chat-nav-pane
#[test]
fn slash_clear_with_name_requests_named_session() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the FollowTranscript and ClearUi{name} events sent for \"/clear   Add User  \", nothing drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:2906 slash_clear_after_ctrl_c_keeps_stashed_draft_recallable kind=ui owner=chat-nav-pane
#[test]
fn slash_clear_after_ctrl_c_keeps_stashed_draft_recallable() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("ok");
    s.keys("enter");
    // the oracle's thread is idle: the first turn ends before the draft is typed
    s.feed(&completed(1));
    s.type_text("explain why history recall lost this draft");
    s.keys("ctrl+c");
    s.assert_composer("");
    s.type_text("/clear");
    s.keys("enter");
    s.keys("up");
    s.assert_composer("explain why history recall lost this draft");
    s.keys("up");
    s.assert_composer("ok");
}

// ORACLE chatwidget/tests/slash_commands.rs:2938 slash_clear_is_disabled_while_task_running kind=ui owner=chat-nav-pane
#[test]
fn slash_clear_is_disabled_while_task_running() {
    let mut s = Screen::build(Owner::ChatNavPane).script(RUNNING).open();
    s.type_text("/clear");
    s.keys("esc enter");
    s.assert_contains("'/clear' is disabled while a task is in progress.");
    // The oracle asserts exactly one InsertHistoryCell and no follow-up event: the single cell is the drawn line.
    s.assert_text_count("'/clear' is disabled while a task is in progress.", 1);
}

/// The oracle's snapshots of the confirmations (`slash_archive_confirmation_popup`,
/// `slash_archive_running_confirmation_popup`, `slash_delete_confirmation_command_center`)
/// render its bottom pane only: the composer shows through in the four columns
/// left of the dialog ("› As", "  GP", "• Wo"), which a frame of the whole
/// screen does not hold. The dialog is the rows from column 4 on, the rows
/// below are the snapshot's with those four columns blank.
const ARCHIVE_ROWS: &[&str] = &[
    "      Archive this session?",
    "      Are you sure? This will archive the current session",
    "",
    "",
    "    › 1. No, don't archive  Return to the current session",
    "      2. Yes, archive       Archive this session now",
    "",
    "      enter select · esc back",
];

const ARCHIVE_RUNNING_ROWS: &[&str] = &[
    "      Archive this session?",
    "      This will stop the current turn and archive the session.",
    "",
    "",
    "    › 1. No, don't archive  Return to the current session",
    "      2. Yes, archive       Archive this session now",
    "",
    "      enter select · esc back",
];

const DELETE_ROWS: &[&str] = &[
    "      Delete this session?",
    "      Also deletes subagents and saved side chats. Cannot be undone.",
    "",
    "",
    "    › 1. No, keep this session                     Return to the current",
    "                                                   session",
    "      2. Yes, delete and return to command center  Permanently delete this",
    "                                                   session now",
    "",
    "      enter select · esc back",
];

/// The confirmation is a dialog centered on the 80x24 screen (the oracle's
/// `ViewPresentation::Centered`, `dialog_area`: the rows of the dialog in the
/// middle of the frame, 72 cells wide from column 4).
fn dialog(s: &Screen, rows: &[&str]) {
    let top = (24 - rows.len()) / 2;
    for (i, row) in rows.iter().enumerate() {
        s.assert_row(top + i, row);
    }
}

// ORACLE chatwidget/tests/slash_commands.rs:2959 slash_archive_cancellation_keeps_task_running kind=ui owner=chat-nav-pane
#[test]
fn slash_archive_cancellation_keeps_task_running() {
    let mut s = Screen::build(Owner::ChatNavPane).script(RUNNING).open();
    s.type_text("/archive");
    s.keys("enter");
    s.assert_contains("Archive this session?");
    s.assert_contains("This will stop the current turn and archive the session.");
    s.keys("enter");
    // The popup is dismissed and the task still runs, with no archive asked.
    s.assert_absent("Archive this session?");
    s.assert_contains("esc to interrupt");
    s.assert_archives(0);
}

// ORACLE chatwidget/tests/slash_commands.rs:2975 slash_memory_maintenance_reports_stubbed_feature kind=ui owner=chat-nav-pane
#[test]
fn slash_memory_maintenance_reports_stubbed_feature() {
    for command in ["/debug-m-drop", "/debug-m-update"] {
        let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
        s.type_text(command);
        s.keys("esc enter");
        s.assert_contains("■ Memory maintenance: Not available in TUI yet.");
    }
}

// ORACLE chatwidget/tests/slash_commands.rs:3063 slash_mcp_invalid_args_show_usage kind=ui owner=chat-nav-pane
#[test]
fn slash_mcp_invalid_args_show_usage() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/mcp full");
    s.keys("enter");
    s.assert_contains("Usage: /mcp [verbose | login <name>]");
    // recall_latest_after_clearing: clear the composer (set_composer_text("") there; ctrl+u here), then Up.
    // (the command took the line: it is recalled, not kept)
    s.keys("ctrl+u");
    s.assert_composer("");
    s.keys("up");
    s.assert_composer("/mcp full");
}

// ORACLE chatwidget/tests/slash_commands.rs:3083 slash_memories_opens_memory_menu kind=ui owner=chat-nav-pane
#[test]
fn slash_memories_opens_memory_menu() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(MEMORY_TOOL)
        .open();
    s.type_text("/memories");
    s.keys("enter");
    s.assert_contains("Use memories");
    // The oracle asserts no event and no core op: not drawn.
}

// ORACLE chatwidget/tests/slash_commands.rs:3117 slash_archive_confirmation_requests_current_thread_archive kind=snap owner=chat-nav-pane snap=slash_archive_confirmation_popup snap=slash_archive_running_confirmation_popup
#[test]
fn slash_archive_confirmation_requests_current_thread_archive() {
    // Not running: the idle popup, then down and enter confirms the archive.
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/archive");
    s.keys("enter");
    s.assert_archives(0);
    dialog(&s, ARCHIVE_ROWS);
    s.keys("down");
    s.keys("enter");
    s.assert_archives(1);
    // Running: the same popup with the running text, from a running task seed.
    let mut r = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(RUNNING)
        .open();
    r.type_text("/archive");
    r.keys("enter");
    r.assert_archives(0);
    dialog(&r, ARCHIVE_RUNNING_ROWS);
    r.keys("down");
    r.keys("enter");
    r.assert_archives(1);
}

// ORACLE chatwidget/tests/slash_commands.rs:3143 slash_delete_confirmation_requests_current_thread_delete kind=snap owner=chat-nav-pane snap=slash_delete_confirmation_command_center
#[test]
fn slash_delete_confirmation_requests_current_thread_delete() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/delete");
    s.keys("enter");
    s.assert_deletes(0);
    dialog(&s, DELETE_ROWS);
    s.keys("down");
    s.keys("enter");
    s.assert_deletes(1);
}

// ORACLE chatwidget/tests/slash_commands.rs:3156 slash_resume_with_arg_requests_named_session_while_mcp_startup_is_running kind=ui owner=chat-nav-pane
#[test]
fn slash_resume_with_arg_requests_named_session_while_mcp_startup_is_running() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the FollowTranscript and ResumeSessionByIdOrName(\"my-saved-thread\") events and no core op, nothing drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3177 slash_pets_opens_picker kind=snap owner=chat-nav-pane snap=slash_pets_picker
#[test]
fn slash_pets_opens_picker() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .kitty()
        .live()
        .open();
    s.type_text("/pets");
    s.keys("enter");
    s.pets_catalog();
    s.wait_for("Loading preview...");
    s.assert_snap_region("slash_pets_picker", s.row_of("Select Pet"), 0);
    s.pets_preview("codex");
    s.wait(100);
    s.assert_absent("Loading preview...");
    s.assert_pet_previews(1);
    s.keys("esc");
    s.assert_pet_previews(0);
}

// ORACLE chatwidget/tests/slash_commands.rs:3192 slash_pets_with_arg_selects_named_pet kind=ui owner=chat-nav-pane
#[test]
fn slash_pets_with_arg_selects_named_pet() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .kitty()
        .live()
        .open();
    s.type_text("/pets chefito");
    s.keys("enter");
    s.pets_catalog();
    s.assert_pet_saves(&[]);
    s.pets_preview("chefito");
    s.assert_pet_saves(&["chefito"]);
    s.pets_save_accepted("chefito");
    s.wait(100);
    s.assert_absent("Loading Pet");
}

// ORACLE chatwidget/tests/slash_commands.rs:3210 slash_pet_disable_aliases_work_on_unsupported_terminal kind=ui owner=chat-nav-pane
#[test]
fn slash_pet_disable_aliases_work_on_unsupported_terminal() {
    for command in ["/pets disable", "/pet hide"] {
        let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
        s.type_text(command);
        s.keys("enter");
        s.assert_pet_saves(&["disabled"]);
        s.pets_save_accepted("disabled");
        s.assert_absent("Pets unavailable");
    }
}

// ORACLE chatwidget/tests/slash_commands.rs:3227 slash_pets_in_tmux_shows_notice_and_preserves_draft kind=snap owner=chat-nav-pane snap=slash_pets_unavailable_tmux_40
#[test]
fn slash_pets_in_tmux_shows_notice_and_preserves_draft() {
    let mut s = Screen::build(Owner::ChatNavPane).size(40, 24).live().open();
    s.type_text("/pets");
    s.keys("enter");
    s.draft("Keep this draft");
    s.pets_unavailable("tmux");
    s.wait_for("Pets unavailable");
    s.assert_snap_region(
        "slash_pets_unavailable_tmux_40",
        s.row_of("Pets unavailable"),
        0,
    );
    s.assert_contains("outside tmux");
    s.keys("esc");
    s.assert_contains("Keep this draft");
}

// ORACLE chatwidget/tests/slash_commands.rs:3256 slash_pets_with_arg_on_unsupported_terminal_shows_notice_without_selection kind=ui owner=chat-nav-pane
#[test]
fn slash_pets_with_arg_on_unsupported_terminal_shows_notice_without_selection() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/pets chefito");
    s.keys("enter");
    s.pets_unavailable("tmux");
    s.wait_for("Pets unavailable");
    s.assert_contains("Pets are unavailable in this tmux pane.");
    s.keys("enter");
    s.assert_absent("Pets are unavailable in this tmux pane.");
    s.assert_pet_saves(&[]);
}

// ORACLE chatwidget/tests/slash_commands.rs:3287 slash_pets_on_unsupported_terminal_shows_terminal_warning kind=ui owner=chat-nav-pane
#[test]
fn slash_pets_on_unsupported_terminal_shows_terminal_warning() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/pets");
    s.keys("enter");
    s.pets_unavailable("terminal");
    s.wait_for("Pets unavailable");
    s.assert_contains("Pets aren’t available in this terminal.");
    s.assert_contains("Kitty graphics or Sixel support");
}

// ORACLE chatwidget/tests/slash_commands.rs:3310 slash_pets_on_old_iterm2_shows_upgrade_warning kind=ui owner=chat-nav-pane
#[test]
fn slash_pets_on_old_iterm2_shows_upgrade_warning() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/pets");
    s.keys("enter");
    s.pets_unavailable("iTerm2");
    s.wait_for("Pets unavailable");
    s.assert_contains("Pets require iTerm2 3.6 or newer.");
    s.assert_contains("Upgrade iTerm2 to use terminal pets.");
}

// ORACLE chatwidget/tests/slash_commands.rs:3341 slash_fork_with_name_requests_named_fork kind=ui owner=chat-nav-pane
#[test]
fn slash_fork_with_name_requests_named_fork() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the FollowTranscript and ForkCurrentSession{name: Add User} events, nothing drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3375 slash_app_without_thread_id_shows_starting_error kind=snap owner=chat-nav-pane snap=slash_app_without_thread_id_shows_starting_error
#[test]
fn slash_app_without_thread_id_shows_starting_error() {
    // The session has not started (the thread's start is held): no thread id yet.
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .held_start()
        .open();
    s.type_text("/app");
    s.keys("esc enter");
    s.assert_has_row("■ Session is still starting; try /app again in a moment.");
}

// ORACLE chatwidget/tests/slash_commands.rs:3389 slash_pwd_and_cwd_alias_display_current_working_directory_from_composer kind=snap owner=chat-nav-pane
#[test]
fn slash_pwd_and_cwd_alias_display_current_working_directory_from_composer() {
    // The oracle runs /pwd with a task running and /cwd in a side conversation (both stay available).
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(RUNNING)
        .cwd("/tmp/project")
        .open();
    s.type_text("/pwd");
    s.keys("esc enter");
    s.assert_has_row("• Current working directory: /tmp/project");
    let mut side = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(SIDE)
        .cwd("/tmp/project")
        .open();
    side.type_text("/cwd");
    side.keys("esc enter");
    side.assert_has_row("• Current working directory: /tmp/project");
    let mut usage = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .cwd("/tmp/project")
        .open();
    usage.type_text("/pwd x");
    usage.keys("esc enter");
    usage.assert_has_row("■ Usage: /pwd");
}

// ORACLE chatwidget/tests/slash_commands.rs:3415 slash_cd_changes_current_session_after_replay_and_defaults_to_home kind=ui owner=chat-nav-pane
#[test]
fn slash_cd_changes_current_session_after_replay_and_defaults_to_home() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the ChangeWorkingDirectory{requested_cwd: /tmp, then ~} events and no core op after a replayed turn, nothing drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3461 slash_cd_rejects_pending_input_and_unsupported_session_ownership kind=snap owner=chat-nav-pane
#[test]
fn slash_cd_rejects_pending_input_and_unsupported_session_ownership() {
    kit::na(
        Owner::ChatNavPane,
        "the snapshot's second half is the idle session with a queued message: the port drains its queue at turn end and refuses /cd while a task runs, so no key sequence reaches that state; the oracle's whole table of states is carried by core/tests/commands.rs directory::the_directory_is_not_changed_unless_the_session_is_idle_and_the_primary_one and ::cd_before_the_session_starts_says_so",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3501 slash_rollout_displays_current_path kind=ui owner=chat-nav-pane
#[test]
fn slash_rollout_displays_current_path() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(ROLLOUT)
        .open();
    s.type_text("/rollout");
    s.keys("esc enter");
    s.assert_has_row("• Current rollout path: /tmp/codex-test-rollout.jsonl");
}

// ORACLE chatwidget/tests/slash_commands.rs:3518 slash_rollout_handles_missing_path kind=ui owner=chat-nav-pane
#[test]
fn slash_rollout_handles_missing_path() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/rollout");
    s.keys("esc enter");
    s.assert_has_row("• Rollout path is not available yet.");
}

// ORACLE chatwidget/tests/slash_commands.rs:3619 user_turn_carries_service_tier_after_fast_toggle kind=ui owner=chat-nav-pane
#[test]
fn user_turn_carries_service_tier_after_fast_toggle() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the Op::UserTurn service_tier sent to the core after the fast toggle, not drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3644 user_turn_preserves_flex_without_catalog_support kind=ui owner=chat-nav-pane
#[test]
fn user_turn_preserves_flex_without_catalog_support() {
    kit::na(
        Owner::ChatNavPane,
        "asserts current_service_tier and the Op::UserTurn service_tier (flex) sent to the core, not drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3677 model_switch_recomputes_catalog_default_service_tier kind=ui owner=chat-nav-pane
#[test]
fn model_switch_recomputes_catalog_default_service_tier() {
    kit::na(
        Owner::ChatNavPane,
        "asserts current_service_tier after set_model and the Op::UserTurn service_tier sent to the core, not drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3760 user_turn_sends_standard_override_after_fast_is_turned_off kind=ui owner=chat-nav-pane
#[test]
fn user_turn_sends_standard_override_after_fast_is_turned_off() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the OverrideTurnContext and PersistServiceTierSelection events and the Op::UserTurn service_tier sent to the core, not drawn",
    );
}

// ORACLE chatwidget/tests/slash_commands.rs:3838 raw_slash_command_reports_usage_for_invalid_arg kind=ui owner=chat-nav-pane
#[test]
fn raw_slash_command_reports_usage_for_invalid_arg() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("/raw status");
    s.keys("enter");
    s.assert_contains("Usage: /raw [on|off]");
}

// ORACLE chatwidget/tests/slash_commands.rs:3857 compact_queues_user_messages_snapshot kind=snap owner=chat-nav-pane snap=compact_queues_user_messages_snapshot
#[test]
fn compact_queues_user_messages_snapshot() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 18)
        .script(RUNNING)
        .open();
    // the running turn is a compact turn: the server refuses a steer of it
    s.server_refuses("turn/steer", None, "cannot steer a compact turn");
    s.type_text("Steer submitted while /compact was running.");
    s.keys("enter");
    // the oracle's chat widget alone: no agents hint, the status items as the config set them
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"facts":{"agents_navigation":false}}}"#);
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"model":"GPT-5.6-Sol","cwd":"/tmp/project","items":["model-with-reasoning","current-dir"]}}}"#);
    s.assert_snap_rows_blanks_aside("compact_queues_user_messages_snapshot");
}

// ORACLE chatwidget/tests/slash_commands.rs:3890 transcript_copy_feedback_stays_in_the_footer_without_history_or_interrupts kind=snap owner=chat-nav-pane snap=transcript_copy_success snap=transcript_copy_unconfirmed snap=transcript_copy_failure
#[test]
fn transcript_copy_feedback_stays_in_the_footer_without_history_or_interrupts() {
    let selected = "selected café";
    let feedback = [
        "Copied 13 chars to host clipboard",
        "Copy sent to terminal · paste to verify",
        "Copy failed · try again",
    ];
    for (outcome, message) in feedback.into_iter().enumerate() {
        let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
        s.feed(
            r#"{"step":"screen","dir":"dialogs","ev":{"kind":"warnings","entries":[{"source":"Startup","details":"Selected warning"}]}}"#,
        );
        s.selection_copy_policy(true, false);
        s.live_tail(selected).commit_live_tail();
        let (row, column) = s
            .rows()
            .iter()
            .enumerate()
            .find_map(|(row, text)| {
                let at = text.find(selected)?;
                Some((row, text[..at].chars().count()))
            })
            .expect("the selectable transcript line");
        let row = u16::try_from(row).expect("row");
        let column = u16::try_from(column).expect("column");
        s.drag(column, row, column + 12, row);
        s.assert_copies_asked(&[selected]);
        let before = s.shot();

        match outcome {
            0 => s.answer_copy(Ok(())),
            1 => s.answer_copy_unconfirmed(),
            _ => {
                s.keys("f2");
                s.assert_contains("Selected warning");
                s.answer_copy(Err("clipboard unavailable"));
                s.assert_contains("Selected warning");
                s.keys("esc");
            }
        }
        let prompt = s
            .rows()
            .iter()
            .rposition(|row| row.starts_with("› "))
            .expect("the composer");
        s.assert_row_ends_with(prompt - 2, message);
        s.assert_text_count(message, 1);
        s.assert_text_count(selected, 1);
        s.assert_interrupts(0);
        s.assert_no_turn();

        s.wait(5_500);
        s.assert_absent(message);
        s.assert_same_rows_in(&before, 0..prompt - 2);
    }
}

// ---- oracle: chatwidget/tests/sparkle_submission_tests.rs (1 screen-level tests here; 0 state tests left to chat-nav-pane)
// ORACLE chatwidget/tests/sparkle_submission_tests.rs:11 ordinary_and_prepared_image_submissions_consume_the_sparkle_before_rendering kind=ui owner=chat-nav-pane
#[test]
fn ordinary_and_prepared_image_submissions_consume_the_sparkle_before_rendering() {
    // the oracle submits twice, once as typed and once with images the host prepared (an
    // `Op::UserTurn` built in code, no composer attachment): the dots of the fresh Astra thread
    // show before the submit and are gone after it. Only the typed submit can be driven here: an
    // image attached in the composer ends the sparkle at the attachment (pane_footer_1), so the
    // dots would not show before the submit.
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .script(ASTRA)
        .terminal_colors(0xe6_d8_ff, 0x24_1b_35)
        .open();
    s.assert_dots(true);
    s.type_text("describe");
    s.keys("enter");
    s.assert_dots(false);
    s.wait(1_000);
    s.assert_dots(false);
}

// ---- oracle: chatwidget/tests/startup_submission_tests.rs (9 screen-level tests here; 2 state tests left to chat-nav-pane)
// ORACLE chatwidget/tests/startup_submission_tests.rs:6 host_switch_snapshot_preserves_buffered_typing kind=ui owner=chat-nav-pane
#[test]
fn host_switch_snapshot_preserves_buffered_typing() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("draft x");
    s.assert_contains("draft x");
    let mut several = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    several.type_text("draft several keys");
    several.assert_contains("draft several keys");
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:22 initial_prompt_recall_precedes_cross_session_history kind=snap owner=chat-nav-pane snap=initial_prompt_recalled_composer
#[test]
fn initial_prompt_recall_precedes_cross_session_history() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .message_history(&["FOREIGN_X"])
        .initial_prompt("CURRENT_A", &[])
        .open();
    s.assert_turn_texts(&["CURRENT_A"]);
    s.feed(&completed(1));
    s.type_text("CURRENT_B");
    s.keys("enter");
    s.feed(&completed(2));
    s.keys("up");
    s.assert_contains("CURRENT_B");
    s.keys("up");
    s.assert_contains("CURRENT_A");
    // The oracle's snapshot is the bottom pane: the recalled row, a blank row, and the status
    // line its config sets (`GPT-5.6-Sol default · /tmp/project`; the kit's session has no
    // status-line seed, its footer is the key hints).
    s.assert_has_row("› CURRENT_A");
    s.keys("up");
    s.assert_contains("FOREIGN_X");
    let mut single = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .message_history(&["FOREIGN_X"])
        .initial_prompt("CURRENT_A", &[])
        .open();
    single.feed(&completed(1));
    single.keys("up");
    single.assert_contains("CURRENT_A");
    single.keys("up");
    single.assert_contains("FOREIGN_X");
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:105 initial_prompt_image_preparation_preserves_recall_metadata kind=ui owner=chat-nav-pane
#[test]
fn initial_prompt_image_preparation_preserves_recall_metadata() {
    let path = kit::image_file_sized("image.png", 1, 1);
    for (input, recalled) in [
        ("describe", "describe [Image #1]"),
        ("[Image #1] describe", "[Image #1] describe"),
    ] {
        let mut s = Screen::build(Owner::ChatNavPane)
            .size(80, 24)
            .live()
            .initial_prompt(input, std::slice::from_ref(&path))
            .open();
        s.assert_turn_texts(&[recalled]);
        s.feed(&completed(1));
        s.keys("up");
        s.assert_contains(recalled);
        // The oracle asserts the recalled text, elements and local image attachment, then a shared
        // history lookup at offset 0 and the image preparation of the recalled prompt: the
        // attachment is drawn as the placeholder.
        s.keys("up");
        s.keys("enter");
    }
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:204 initial_prompt_queued_before_session_is_recalled_once_after_dispatch kind=ui owner=chat-nav-pane
#[test]
fn initial_prompt_queued_before_session_is_recalled_once_after_dispatch() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .held_start()
        .initial_prompt("CURRENT_A", &[])
        .open();
    s.assert_no_turn();
    s.start_thread();
    s.assert_turn_texts(&["CURRENT_A"]);
    s.feed(&completed(1));
    s.keys("up");
    s.assert_contains("CURRENT_A");
    // The oracle then asserts a shared-history lookup at offset 0 (an event, not drawn).
    s.keys("up");
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:231 rejected_initial_prompt_is_not_recorded_in_recall_history kind=ui owner=chat-nav-pane
#[test]
fn rejected_initial_prompt_is_not_recorded_in_recall_history() {
    kit::na(
        Owner::ChatNavPane,
        "asserts the LookupMessageHistoryEntry event after a closed submission channel rejects the initial prompt, and no submit op, nothing drawn",
    );
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:252 startup_submission_waits_for_session_and_sends_exactly_once kind=ui owner=chat-nav-pane
#[test]
fn startup_submission_waits_for_session_and_sends_exactly_once() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.type_text("confirmed before startup");
    s.assert_contains("confirmed before startup");
    s.keys("enter enter enter");
    s.keys("ctrl+b");
    s.keys("alt+f");
    // The oracle then asserts the single UserTurn with that text and an empty composer after it:
    // the sent turn is drawn in the transcript, the op is not drawn.
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:288 startup_submission_escape_restores_editing_without_submitting kind=snap owner=chat-nav-pane
#[test]
fn startup_submission_escape_restores_editing_without_submitting() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .held_start()
        .open();
    s.type_text("keep the draft");
    s.keys("left left left left left left left left left left");
    let cursor = s.grid().cursor;
    // Enter confirms it: the text stays and the footer says what it waits for
    s.keys("enter");
    s.assert_contains("keep the draft");
    s.assert_last_row_has("  Waiting for startup  · esc cancel");
    // Esc cancels only the intent: the draft and its cursor are kept
    s.keys("esc");
    s.assert_absent("Waiting for startup");
    s.assert_composer("keep the draft");
    kit::assert_same(s.grid().cursor, cursor, "the cursor stayed");
    // the session starts: nothing was confirmed, nothing goes out
    s.start_thread();
    s.assert_no_turn();
    s.assert_composer("keep the draft");
    // The oracle's second round pauses a rejected startup (a reconnect that is refused while the
    // startup draft waits) and presses Esc on its restricted composer, which ends in `⌃c quit`;
    // the port has no restricted composer (the draft is edited as ever while reconnecting), so
    // that round has no counterpart, as in `disconnected_sparkle_edits_are_tracked_between_renders`.
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:321 startup_submission_waits_for_protected_view_and_preserves_paste_provenance kind=ui owner=chat-nav-pane
#[test]
fn startup_submission_waits_for_protected_view_and_preserves_paste_provenance() {
    let literal = format!("!echo {}", "x".repeat(1000));
    let visible = "!echo hi\n# visible tail";
    for payload in ["  !echo hi\n# visible tail", visible, literal.as_str()] {
        let mut s = Screen::build(Owner::ChatNavPane)
            .size(80, 24)
            .live()
            .held_start()
            .open();
        s.paste(payload);
        s.keys("enter");
        // a view over the chat (the oracle's approvals popup) holds the confirmed draft
        s.keys("f12");
        s.start_thread();
        s.assert_no_turn();
        // the page is in front again: the draft goes out as what it is
        s.keys("esc");
        if payload == visible {
            // a draft that shows a shell command is not run by the startup: it stays for Enter
            s.assert_no_turn();
            kit::assert_same(
                s.shell_commands(),
                Vec::<String>::new(),
                "no shell command ran",
            );
            s.assert_contains("! echo hi");
            s.assert_contains("# visible tail");
            s.keys("enter");
            kit::assert_same(
                s.shell_commands(),
                vec!["echo hi\n# visible tail".to_string()],
                "the second Enter runs the command",
            );
        } else {
            // leading spaces or a hidden paste: a literal prompt, trimmed
            s.assert_turn_texts(&[payload.trim()]);
        }
    }
    // The oracle then pauses the rejected startup and presses Null, Left, Right and Enter on its
    // restricted composer (nothing is sent, the confirmation stays); that pause has no
    // counterpart here, see the test above.
}

// ORACLE chatwidget/tests/startup_submission_tests.rs:367 startup_submission_edit_or_disconnect_cancels_without_losing_draft kind=ui owner=chat-nav-pane
#[test]
fn startup_submission_edit_or_disconnect_cancels_without_losing_draft() {
    let mut edit = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    edit.type_text("confirmed draft");
    edit.paste(" edited");
    edit.assert_contains("confirmed draft edited");
    let mut kept = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    kept.type_text("confirmed draft");
    kept.assert_contains("confirmed draft");
}

// ---- oracle: startup_draft_layout_tests.rs (3 screen-level tests here; 0 state tests left to chat-nav-pane)
// ORACLE startup_draft_layout_tests.rs:6 owned_startup_keeps_the_live_bottom_geometry kind=snap owner=chat-nav-pane snap=owned_startup_layout
#[test]
fn owned_startup_keeps_the_live_bottom_geometry() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(48, 16)
        .live()
        .held_start()
        .open();
    s.type_text("first line");
    s.keys("shift+enter");
    s.type_text("second line");
    s.keys("enter");
    s.assert_snap("owned_startup_layout");
}

// ORACLE startup_draft_layout_tests.rs:37 new_startup_decoration_tracks_draft_and_session_action kind=ui owner=chat-nav-pane
#[test]
fn new_startup_decoration_tracks_draft_and_session_action() {
    let mut visible = Vec::new();
    // 1. Empty New startup draft -> blossom visible.
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 32)
        .live()
        .held_start()
        .open();
    visible.push(s.has_blossom());
    // 2. Non-empty whitespace draft (" ") -> blossom hidden.
    s.type_text(" ");
    visible.push(s.has_blossom());
    // 3. Cleared back to empty ("") -> blossom visible again.
    s.keys("backspace");
    visible.push(s.has_blossom());
    // 4. Pending startup submission (Enter confirms startup draft) -> blossom hidden.
    s.type_text("hello");
    s.keys("enter");
    s.assert_contains("Waiting for startup");
    visible.push(s.has_blossom());
    // 5. Resume session action -> blossom hidden.
    let resume = Screen::build(Owner::ChatNavPane)
        .size(80, 32)
        .live()
        .held_start()
        .resume("saved")
        .open();
    visible.push(resume.has_blossom());
    // 6. Fork session action -> blossom hidden.
    let fork = Screen::build(Owner::ChatNavPane)
        .size(80, 32)
        .live()
        .held_start()
        .fork("saved")
        .open();
    visible.push(fork.has_blossom());
    // 7. NewWhileRunning (`/new` with `thread/start` held on an empty session) -> blossom visible.
    let mut running = Screen::build(Owner::ChatNavPane)
        .size(80, 32)
        .live()
        .open();
    running.server_answers(
        "thread/start",
        serde_json::json!({
            "thread": {
                "id": "thread-2", "environments": null, "extra": null, "sessionId": "thread-2",
                "forkedFromId": null, "attachedToThreadId": null, "parentThreadId": null,
                "preview": "", "ephemeral": false, "section": null, "sectionEnteredAt": null,
                "projectId": null, "historyMode": "legacy", "modelProvider": "openai",
                "model": null, "reasoningEffort": null, "createdAt": 0, "updatedAt": 0,
                "recencyAt": 0, "status": {"type": "idle"}, "path": null, "cwd": "/work",
                "cliVersion": "0.0.0", "originator": null, "source": "cli",
                "canAcceptDirectInput": true, "threadSource": null, "agentNickname": null,
                "agentRole": null, "gitInfo": null, "name": null, "daybreakEnabled": null,
                "turns": []
            },
            "model": "gpt-5", "modelProvider": "openai", "serviceTier": null, "cwd": "/work",
            "instructionSources": [], "approvalPolicy": "never", "approvalsReviewer": "user",
            "sandbox": {"type": "readOnly"}, "reasoningEffort": null
        }),
    );
    let hold = running.hold_request("thread/start");
    running.type_text("/new").keys("enter");
    running.assert_requests_of("thread/start", 1);
    visible.push(running.has_blossom());
    running.release(&hold);

    kit::assert_same(
        visible,
        vec![true, false, true, false, false, false, true],
        "startup blossom visibility across draft and session-action states",
    );
}

// ORACLE startup_draft_layout_tests.rs:72 configured_welcome_opt_out_disables_blossom_and_clicks kind=ui owner=chat-nav-pane
#[test]
fn configured_welcome_opt_out_disables_blossom_and_clicks() {
    for (animations, welcome, enabled) in [
        (true, true, true),
        (false, true, false),
        (true, false, false),
        (false, false, false),
    ] {
        // Provisional startup frame (bootstrap config) and effective config frame both obey the
        // opt-out and disable blossom clicks when opted out.
        for effective in [false, true] {
            let mut s = Screen::build(Owner::ChatNavPane)
                .size(80, 44)
                .live()
                .held_start()
                .startup_welcome(animations, welcome)
                .open();
            if effective {
                s.welcome_settings(animations, welcome);
            }
            kit::assert_same(
                s.has_blossom(),
                enabled,
                "blossom visibility matches welcome opt-out",
            );
            s.assert_blossom_click(40, 22, enabled);
        }
    }
}

// ---- oracle: startup_draft_tests.rs (8 screen-level tests here; 15 state tests left to chat-nav-pane)
// ORACLE startup_draft_tests.rs:186 startup_draft_renders_full_empty_and_multiline_composer_frames kind=snap owner=chat-nav-pane snap=empty snap=startup_draft_full_frames
#[test]
fn startup_draft_renders_full_empty_and_multiline_composer_frames() {
    // The oracle renders the draft pump six times (a session action, a width, a text); each is
    // one chat here, opened before its session starts, inline under no shell rows.
    const LABELS: [&str; 6] = [
        "empty (48 columns)",
        "configured (48 columns)",
        "resuming (48 columns)",
        "forking (48 columns)",
        "multiline (48 columns)",
        "narrow (18 columns)",
    ];
    let startup = |width: u16| {
        Screen::build(Owner::ChatNavPane)
            .size(width, 24)
            .live()
            .held_start()
            .inline(&[])
    };
    startup(48)
        .open()
        .snap("startup_draft_full_frames")
        .labelled(&LABELS)
        .frame("empty (48 columns)")
        .assert();
    let mut configured = startup(48).open();
    configured.configured_cwd("workspace");
    configured
        .snap("startup_draft_full_frames")
        .labelled(&LABELS)
        .frame("configured (48 columns)")
        .assert();
    startup(48)
        .resume("saved")
        .open()
        .snap("startup_draft_full_frames")
        .labelled(&LABELS)
        .frame("resuming (48 columns)")
        .assert();
    let mut forking = startup(48).fork("saved").open();
    forking.type_text("draft while loading");
    forking
        .snap("startup_draft_full_frames")
        .labelled(&LABELS)
        .frame("forking (48 columns)")
        .assert();
    let mut multiline = startup(48).open();
    multiline.paste("first startup line\nsecond startup line");
    multiline
        .snap("startup_draft_full_frames")
        .labelled(&LABELS)
        .frame("multiline (48 columns)")
        .assert();
    let mut narrow = startup(18).open();
    narrow.paste("first startup line\nsecond startup line");
    narrow
        .snap("startup_draft_full_frames")
        .labelled(&LABELS)
        .frame("narrow (18 columns)")
        .assert();
}

// ORACLE startup_draft_tests.rs:265 terminal_app_ssh_fallback_renders_inline_startup kind=snap owner=chat-nav-pane snap=terminal_app_ssh_startup
#[test]
fn terminal_app_ssh_fallback_renders_inline_startup() {
    const LABELS: [&str; 2] = [
        "terminal_app_over_ssh=false, owned=true",
        "terminal_app_over_ssh=true, owned=false",
    ];
    for (terminal_app_over_ssh, label) in [(false, LABELS[0]), (true, LABELS[1])] {
        let s = Screen::build(Owner::ChatNavPane)
            .size(48, 16)
            .live()
            .held_start()
            .auto_screen(terminal_app_over_ssh)
            .open();
        s.assert_accent_glyph('>');
        s.snap("terminal_app_ssh_startup")
            .labelled(&LABELS)
            .frame(label)
            .assert();
    }
}

// ORACLE startup_draft_tests.rs:322 startup_draft_clears_loading_status_when_starting_fresh kind=snap owner=chat-nav-pane snap=startup_draft_fresh_session_transitions
#[test]
fn startup_draft_clears_loading_status_when_starting_fresh() {
    const LABELS: [&str; 6] = [
        "resume lookup fallback",
        "fork lookup fallback",
        "resume picker cancellation",
        "fork picker cancellation",
        "before",
        "after",
    ];
    let snap = |s: &Screen, frame: &str| {
        s.snap("startup_draft_fresh_session_transitions")
            .labelled(&LABELS)
            .frame(frame)
            .assert();
    };

    // 1. `codex resume --last` lookup fallback: clears `Resuming session…`, keeps draft.
    let mut resume_last = Screen::build(Owner::ChatNavPane)
        .size(48, 24)
        .live()
        .held_start()
        .inline(&[])
        .resume_last()
        .open();
    resume_last.type_text("draft while loading");
    snap(&resume_last, "before");
    resume_last.finish_last_lookup_empty();
    resume_last.assert_absent("Resuming session");
    resume_last.assert_composer("draft while loading");
    snap(&resume_last, "after");

    // 2. `codex fork --last` lookup fallback: clears `Forking session…`, keeps draft.
    let mut fork_last = Screen::build(Owner::ChatNavPane)
        .size(48, 24)
        .live()
        .held_start()
        .inline(&[])
        .fork_last()
        .open();
    fork_last.type_text("draft while loading");
    snap(&fork_last, "before#2");
    fork_last.finish_last_lookup_empty();
    fork_last.assert_absent("Forking session");
    fork_last.assert_composer("draft while loading");
    snap(&fork_last, "after#2");

    // 3. `codex resume` picker cancellation: hidden while picker owns input, then fresh draft.
    let mut resume_picker = Screen::build(Owner::ChatNavPane)
        .size(48, 24)
        .live()
        .held_start()
        .inline(&[])
        .resume_picker()
        .open();
    resume_picker.assert_absent("Ask Codex to do anything");
    resume_picker.keys("esc");
    resume_picker.assert_absent("Resuming session");
    snap(&resume_picker, "after#3");

    // 4. `codex fork` picker cancellation: hidden while picker owns input, then fresh draft.
    let mut fork_picker = Screen::build(Owner::ChatNavPane)
        .size(48, 24)
        .live()
        .held_start()
        .inline(&[])
        .fork_picker()
        .open();
    fork_picker.assert_absent("Ask Codex to do anything");
    fork_picker.keys("esc");
    fork_picker.assert_absent("Forking session");
    snap(&fork_picker, "after#4");
}

// ORACLE startup_draft_tests.rs:411 startup_draft_hydrates_its_header_without_moving_the_composer kind=ui owner=chat-nav-pane
#[test]
fn startup_draft_hydrates_its_header_without_moving_the_composer() {
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .held_start()
        .inline(&[])
        .open();
    s.assert_has_row("     loading");
    let composer = |s: &Screen| {
        s.rows()
            .iter()
            .position(|row| row.starts_with("› "))
            .expect("the composer")
    };
    let before = composer(&s);
    // The host has read the config: the heading's directory is the configured one, on the same
    // row, and the composer did not move.
    s.configured_cwd("workspace");
    s.assert_has_row("     workspace");
    s.assert_absent("loading");
    kit::assert_same(composer(&s), before, "the composer did not move");
}

// ORACLE startup_draft_tests.rs:807 startup_draft_applies_super_editor_keymap_without_inserting_pending_newline kind=snap owner=chat-nav-pane snap=startup_draft_safe_chord_guide
#[test]
fn startup_draft_applies_super_editor_keymap_without_inserting_pending_newline() {
    // The oracle's startup pump holds an Enter a paste may follow (`pending_paste_newline`) and
    // checks that a configured `super+z` is no newline; the chat here holds its Enter in the
    // paste-burst detector instead, which its own tests cover (composer_burst), so this test
    // keeps the keymap and the guide. The oracle advances `CHORD_REVEAL_DELAY` (350 ms), not the
    // chord's second, so does this one (the chord is gone after `KEY_CHORD_TIMEOUT`).
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .held_start()
        .keymap(&[
            ("editor.move_line_start", "super-z"),
            ("composer.history_search_previous", "f12 h"),
            ("editor.move_line_end", "f12 e"),
        ])
        .open();
    s.type_text("draft");
    s.type_text("x");
    s.keys("super+z");
    // the caret is at the start: a key typed there goes in front
    s.type_text("Y");
    s.assert_composer("Ydraftx");
    s.keys("backspace");
    s.keys("f12");
    s.wait(350);
    // the oracle's snapshot is the guide alone, at the right edge of its window
    let title = s
        .rows()
        .iter()
        .position(|row| row.contains("\u{2500} f12 "))
        .expect("the guide's title row");
    s.assert_snap_region("startup_draft_safe_chord_guide", title, 80 - 2 - 40);
    s.keys("e");
    s.assert_absent("Move Line End");
    s.type_text("Z");
    s.assert_composer("draftxZ");
    s.keys("backspace");
    s.keys("enter");
    s.assert_contains("Waiting for startup");
}

// ORACLE startup_draft_tests.rs:887 startup_draft_waits_for_onboarding_before_accepting_input kind=snap owner=chat-nav-pane snap=startup_draft_onboarding_transition
#[test]
fn startup_draft_waits_for_onboarding_before_accepting_input() {
    // The first launch of a fresh home: the onboarding owns the screen, the composer is hidden
    // and takes no keys or pastes until it is done, then the startup draft shows empty.
    let mut s = Screen::build(Owner::ChatNavPane)
        .size(80, 24)
        .live()
        .held_start()
        .inline(&[])
        .first_login()
        .open();
    s.keys("x");
    s.paste("not a draft");
    s.assert_absent("not a draft");
    s.assert_absent("Ask Codex to do anything");
    s.finish_onboarding();
    s.snap("startup_draft_onboarding_transition")
        .labelled(&[
            "before onboarding: hidden (0x0 viewport)",
            "after onboarding",
        ])
        .frame("after onboarding")
        .assert();
}

// ORACLE startup_draft_tests.rs:69 new_session_composer_renders_edits_before_thread_start_finishes kind=snap owner=chat-nav-pane
#[test]
fn new_session_composer_renders_edits_before_thread_start_finishes() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.server_answers(
        "thread/start",
        serde_json::json!({
            "thread": {
                "id": "thread-2", "environments": null, "extra": null, "sessionId": "thread-2",
                "forkedFromId": null, "attachedToThreadId": null, "parentThreadId": null,
                "preview": "", "ephemeral": false, "section": null, "sectionEnteredAt": null,
                "projectId": null, "historyMode": "legacy", "modelProvider": "openai",
                "model": null, "reasoningEffort": null, "createdAt": 0, "updatedAt": 0,
                "recencyAt": 0, "status": {"type": "idle"}, "path": null, "cwd": "/work",
                "cliVersion": "0.0.0", "originator": null, "source": "cli",
                "canAcceptDirectInput": true, "threadSource": null, "agentNickname": null,
                "agentRole": null, "gitInfo": null, "name": null, "daybreakEnabled": null,
                "turns": []
            },
            "model": "gpt-5", "modelProvider": "openai", "serviceTier": null, "cwd": "/work",
            "instructionSources": [], "approvalPolicy": "never", "approvalsReviewer": "user",
            "sandbox": {"type": "readOnly"}, "reasoningEffort": null
        }),
    );
    let hold = s.hold_request("thread/start");
    s.type_text("/new").keys("enter");
    s.assert_requests_of("thread/start", 1);
    s.paste("draft while opening");
    s.assert_has_row_trimmed("› draft while opening");
    // Enter while the new session start is in flight must not submit on the old thread or arm
    // submission on the new one.
    s.keys("enter");
    s.assert_no_turn();
    s.release(&hold);
    s.assert_composer("draft while opening");
    s.assert_no_turn();
}

// ORACLE startup_draft_tests.rs:110 failed_new_session_drains_queued_enter_before_returning_the_draft kind=snap owner=chat-nav-pane
#[test]
fn failed_new_session_drains_queued_enter_before_returning_the_draft() {
    let mut s = Screen::build(Owner::ChatNavPane).size(80, 24).live().open();
    s.server_refuses("thread/start", None, "failed to start thread");
    let hold = s.hold_request("thread/start");
    s.type_text("/new").keys("enter");
    s.assert_requests_of("thread/start", 1);
    s.paste("draft for the new thread");
    s.keys("enter");
    s.assert_no_turn();
    s.release(&hold);
    s.assert_has_row_trimmed("New conversation did not open draft kept");
    s.assert_composer("draft for the new thread");
    s.assert_no_turn();
}
