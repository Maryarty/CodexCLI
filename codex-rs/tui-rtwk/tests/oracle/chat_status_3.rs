//! Shard `chat_status_3` (screens S10, owner ui-pane): the oracle tests of the manifest below,
//! ported as black-box screen tests with the kit. One test per manifest line,
//! named as the line says. Recipe: docs/rtwk-port/refs/screen-tests.md.
//! Replace each `kit::todo();` by the port, by `kit::pending(..)` + the port, or by
//! `kit::na(..)`; add the imports you need (`use crate::kit::{Owner, Screen};`).

use crate::kit::{self, Owner, Screen};

/// The live seed's session (thread `thread-1`) with a running turn `turn-1`.
const RUNNING: &str = include_str!("fixtures/chat_status_1/running_turn.jsonl");

/// A server notification `method` of the thread `thread-1` (`params` as JSON).
fn notify(method: &str, params: serde_json::Value) -> String {
    serde_json::json!({"step": "notify", "message": {"method": method, "params": params}})
        .to_string()
}

/// `item/agentMessage/delta` of the answer `msg-1`.
fn answer_delta(delta: &str) -> String {
    notify(
        "item/agentMessage/delta",
        serde_json::json!({"threadId": "thread-1", "turnId": "turn-1", "itemId": "msg-1", "delta": delta}),
    )
}

/// `item/started` and `item/completed` of `item` of the turn `turn-1`.
fn item_run(item: &serde_json::Value) -> String {
    let started = notify(
        "item/started",
        serde_json::json!({"threadId": "thread-1", "turnId": "turn-1", "item": item, "startedAtMs": 0}),
    );
    let completed = notify(
        "item/completed",
        serde_json::json!({"threadId": "thread-1", "turnId": "turn-1", "item": item, "startedAtMs": null, "completedAtMs": 0}),
    );
    format!("{started}\n{completed}")
}

/// The completed subagent `/root/stack_tip` of the oracle.
fn subagent_completed() -> serde_json::Value {
    serde_json::json!({"type": "subAgentActivity", "id": "activity-1", "model": null,
        "reasoningEffort": null, "kind": "completed",
        "agentThreadId": "00000000-0000-0000-0000-000000000001", "agentPath": "/root/stack_tip"})
}

/// `turn/completed` of `turn-1` as `status`.
fn turn_over(status: &str) -> String {
    notify(
        "turn/completed",
        serde_json::json!({"threadId": "thread-1", "turn": {"id": "turn-1", "rootTurnId": null,
            "items": [], "itemsView": "full", "status": status, "error": null, "startedAt": null,
            "completedAt": null, "durationMs": null}}),
    )
}

/// The oracle's answer, in two parts (the first ends a paragraph).
const PREFIX: &str = "The top is PR #42.\n\n";
const SUFFIX: &str = "Branch: feature/rollout.";

/// A bottom popup of the live chat at 100 columns. The oracle renders the popup
/// alone, so its rows are the last rows of our screen (the bottom pane).
fn bottom_popup(script: &'static str, command: &str, snap: &str) -> Screen {
    popup_of(script, command, snap, false)
}

/// The oracle's test chat has no thread id: the session's start stays unanswered.
fn bottom_popup_no_thread(script: &'static str, command: &str, snap: &str) -> Screen {
    popup_of(script, command, snap, true)
}

fn popup_of(script: &'static str, command: &str, snap: &str, no_thread: bool) -> Screen {
    let mut open = Screen::build(Owner::UiPane).size(100, 24).script(script);
    if no_thread {
        open = open.held_start();
    }
    let mut s = open.open();
    s.type_text(command);
    s.keys("enter");
    let (_, rows) = kit::snap_size(snap);
    s.assert_snap_region(snap, 24usize.saturating_sub(rows), 0);
    s
}

// ---- oracle: chatwidget/tests/status_surface_previews.rs (18 screen-level tests here; 5 state tests left to ui-pane)
// ORACLE chatwidget/tests/status_surface_previews.rs:8 thread_color_preview_matches_footer kind=snap owner=ui-pane
#[test]
fn thread_color_preview_matches_footer() {
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/preview_color.jsonl"))
        .open();
    s.type_text("/statusline");
    s.keys("enter");
    // The oracle's preview Line, with colors on: the name in the thread color, the dot grey.
    s.assert_contains("Named task · Named task");
    // The oracle's thread has id 42, whose slot in the palette is (242, 205, 205); the harness's
    // thread is `thread-1`, whose slot is (245, 194, 231). Same palette, same rule.
    s.assert_text_style("Named task", "fg=Rgb(245, 194, 231)");
    // The dot is the secondary text colour, not the thread's (the oracle pins its blend of the
    // default colours it forces, (140, 140, 140); this terminal's default colours are its own).
    s.assert_text_style("·", "!bold");
}

// ORACLE chatwidget/tests/status_surface_previews.rs:129 status_surface_preview_lines_live_only_snapshot kind=snap owner=ui-pane snap=status_surface_previews_live_only
#[test]
fn status_surface_preview_lines_live_only_snapshot() {
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/preview_live.jsonl"))
        .open();
    // The oracle's two preview lines are the preview rows of the /statusline and /title setup popups.
    s.type_text("/statusline");
    s.keys("enter");
    s.assert_contains("preview-live-root · feature/live-preview-branch · Live preview thread");
    s.keys("esc");
    s.type_text("/title");
    s.keys("enter");
    s.assert_contains(
        "preview-live-root | Live preview thread | feature/live-preview-branch | Tasks 2/5",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:155 status_line_setup_popup_live_only_snapshot kind=snap owner=ui-pane snap=status_line_setup_popup_live_only
#[test]
fn status_line_setup_popup_live_only_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/preview_live.jsonl"),
        "/statusline",
        "status_line_setup_popup_live_only",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:185 status_surface_preview_lines_hardcoded_only_snapshot kind=snap owner=ui-pane snap=status_surface_previews_hardcoded_only
#[test]
fn status_surface_preview_lines_hardcoded_only_snapshot() {
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/hardcoded_line.jsonl"))
        .held_start()
        .open();
    // The oracle's two preview lines are the preview rows of the /statusline and /title setup popups.
    s.type_text("/statusline");
    s.keys("enter");
    s.assert_contains(
        "my-project · feat/awesome-feature · thread title · Read Only · Ask for approval",
    );
    s.keys("esc");
    s.type_text("/title");
    s.keys("enter");
    s.assert_contains("thread title | feat/awesome-feature | Tasks 0/0");
}

// ORACLE chatwidget/tests/status_surface_previews.rs:224 status_line_setup_popup_hardcoded_only_snapshot kind=snap owner=ui-pane snap=status_line_setup_popup_hardcoded_only
#[test]
fn status_line_setup_popup_hardcoded_only_snapshot() {
    bottom_popup_no_thread(
        include_str!("fixtures/chat_status_3/hardcoded_status_popup.jsonl"),
        "/statusline",
        "status_line_setup_popup_hardcoded_only",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:241 status_line_setup_popup_workspace_headline_snapshot kind=snap owner=ui-pane snap=status_line_setup_popup_workspace_headline
#[test]
fn status_line_setup_popup_workspace_headline_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/headline_popup.jsonl"),
        "/statusline",
        "status_line_setup_popup_workspace_headline",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:253 status_surface_preview_lines_mixed_snapshot kind=snap owner=ui-pane snap=status_surface_previews_mixed
#[test]
fn status_surface_preview_lines_mixed_snapshot() {
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/mixed_line.jsonl"))
        .open();
    // The oracle's two preview lines are the preview rows of the /statusline and /title setup popups.
    s.type_text("/statusline");
    s.keys("enter");
    s.assert_contains("my-project · feature/mixed-preview · Mixed preview thread");
    s.keys("esc");
    s.type_text("/title");
    s.keys("enter");
    s.assert_contains("project | Mixed preview thread | Tasks 0/0");
}

// ORACLE chatwidget/tests/status_surface_previews.rs:276 status_surface_preview_lines_rate_limits_snapshot kind=snap owner=ui-pane snap=status_surface_previews_rate_limits
#[test]
fn status_surface_preview_lines_rate_limits_snapshot() {
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/rate_limits.jsonl"))
        .open();
    // The oracle's two preview lines are the preview rows of the /statusline and /title setup popups.
    s.type_text("/statusline");
    s.keys("enter");
    s.assert_contains("monthly 65% left · weekly 50% left");
    s.keys("esc");
    s.type_text("/title");
    s.keys("enter");
    s.assert_contains("monthly 65% left | weekly 50% left");
}

// ORACLE chatwidget/tests/status_surface_previews.rs:293 status_surface_preview_lines_thread_usage_snapshot kind=snap owner=ui-pane snap=status_surface_previews_thread_usage
#[test]
fn status_surface_preview_lines_thread_usage_snapshot() {
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/usage_line.jsonl"))
        .open();
    // The oracle's two preview lines are the preview rows of the /statusline and /title setup popups.
    s.type_text("/statusline");
    s.keys("enter");
    s.assert_contains("5.2 credits · ~$0.21");
    s.keys("esc");
    s.type_text("/title");
    s.keys("enter");
    s.assert_contains("5.2 credits | ~$0.21");
}

// ORACLE chatwidget/tests/status_surface_previews.rs:440 status_line_setup_popup_rate_limits_snapshot kind=snap owner=ui-pane snap=status_line_setup_popup_rate_limits
#[test]
fn status_line_setup_popup_rate_limits_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/rate_limits.jsonl"),
        "/statusline",
        "status_line_setup_popup_rate_limits",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:455 status_line_setup_popup_mixed_snapshot kind=snap owner=ui-pane snap=status_line_setup_popup_mixed
#[test]
fn status_line_setup_popup_mixed_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/mixed_status_popup.jsonl"),
        "/statusline",
        "status_line_setup_popup_mixed",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:476 terminal_title_setup_popup_live_only_snapshot kind=snap owner=ui-pane snap=terminal_title_setup_popup_live_only
#[test]
fn terminal_title_setup_popup_live_only_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/preview_live.jsonl"),
        "/title",
        "terminal_title_setup_popup_live_only",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:496 terminal_title_setup_popup_hardcoded_only_snapshot kind=snap owner=ui-pane snap=terminal_title_setup_popup_hardcoded_only
#[test]
fn terminal_title_setup_popup_hardcoded_only_snapshot() {
    bottom_popup_no_thread(
        include_str!("fixtures/chat_status_3/hardcoded_title_popup.jsonl"),
        "/title",
        "terminal_title_setup_popup_hardcoded_only",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:511 terminal_title_setup_popup_mixed_snapshot kind=snap owner=ui-pane snap=terminal_title_setup_popup_mixed
#[test]
fn terminal_title_setup_popup_mixed_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/mixed_title_popup.jsonl"),
        "/title",
        "terminal_title_setup_popup_mixed",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:531 terminal_title_setup_popup_rate_limits_snapshot kind=snap owner=ui-pane snap=terminal_title_setup_popup_rate_limits
#[test]
fn terminal_title_setup_popup_rate_limits_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/rate_limits.jsonl"),
        "/title",
        "terminal_title_setup_popup_rate_limits",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:546 terminal_title_setup_popup_thread_usage_snapshot kind=snap owner=ui-pane snap=terminal_title_setup_popup_thread_usage
#[test]
fn terminal_title_setup_popup_thread_usage_snapshot() {
    bottom_popup(
        include_str!("fixtures/chat_status_3/usage_title_popup.jsonl"),
        "/title",
        "terminal_title_setup_popup_thread_usage",
    );
}

// ORACLE chatwidget/tests/status_surface_previews.rs:174 status_line_setup_popup_cloud_hides_create kind=snap owner=ui-pane snap=status_line_setup_popup_native_cloud
#[test]
fn status_line_setup_popup_cloud_hides_create() {
    const CLOUD: &str = r#"{"step":"seed","seed":"session","thread":"thread-1"}
{"step":"screen","dir":"chat","ev":{"status":{"model":"GPT-5.6-Sol","cwd":"/tmp/project","statusline_extensions":true,"cloud":true}}}"#;
    bottom_popup(CLOUD, "/statusline", "status_line_setup_popup_native_cloud");
}

// ORACLE chatwidget/tests/status_surface_previews.rs:560 missing_project_root_uses_different_status_and_title_preview_sources kind=snap owner=ui-pane
#[test]
fn missing_project_root_uses_different_status_and_title_preview_sources() {
    const LOCAL: &str = r#"{"step":"seed","seed":"session","thread":"thread-1"}
{"step":"screen","dir":"chat","ev":{"status":{"cwd":"/tmp/project","items":["project-name"],"terminal_title":["project-name"]}}}"#;
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(LOCAL)
        .open();
    s.type_text("/statusline");
    s.keys("enter");
    s.assert_has_row("  my-project");
    s.keys("esc");
    s.type_text("/title");
    s.keys("enter");
    s.assert_has_row("  project");
    s.keys("esc");

    const REMOTE: &str = r#"{"step":"seed","seed":"session","thread":"thread-1"}
{"step":"screen","dir":"chat","ev":{"status":{"cwd":"D:\\workspace\\remote","cloud":true,"terminal_title":["project-name"]}}}"#;
    let mut remote = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(REMOTE)
        .open();
    remote.type_text("/title");
    remote.keys("enter");
    remote.assert_has_row("  remote");
}

// ---- oracle: chatwidget/tests/subagent_activity_tests.rs (2 screen-level tests here; 1 state tests left to ui-pane)
// ORACLE chatwidget/tests/subagent_activity_tests.rs:81 subagent_completion_preserves_stream_and_authoritative_answer kind=snap owner=ui-pane
#[test]
fn subagent_completion_preserves_stream_and_authoritative_answer() {
    // The oracle loops over three orders of deltas and activity (answer before activity;
    // activity between the deltas; a dropped final delta). Each ends with the same finalized
    // transcript rows, its inline snapshot; the events and the stream and interrupt fields are state.
    let answer = format!("{PREFIX}{SUFFIX}");
    for (before, after) in [(answer.as_str(), ""), (PREFIX, SUFFIX), (PREFIX, "")] {
        let mut s = Screen::build(Owner::UiPane)
            .size(80, 24)
            .script(RUNNING)
            .open();
        s.feed(&answer_delta(before));
        s.feed(&item_run(&subagent_completed()));
        if !after.is_empty() {
            s.feed(&answer_delta(after));
        }
        let done = serde_json::json!({"type": "agentMessage", "id": "msg-1", "text": answer,
            "phase": "final_answer", "memoryCitation": null});
        s.feed(&notify(
            "item/completed",
            serde_json::json!({"threadId": "thread-1", "turnId": "turn-1", "item": done,
                "startedAtMs": null, "completedAtMs": 0}),
        ));
        s.feed(&turn_over("completed"));
        s.assert_in_order(&[
            "• The top is PR #42.",
            "  Branch: feature/rollout.",
            "• Completed `/root/stack_tip`",
        ]);
    }
}

// ORACLE chatwidget/tests/subagent_activity_tests.rs:136 interrupted_answer_flushes_queued_subagent_activity kind=ui owner=ui-pane
#[test]
fn interrupted_answer_flushes_queued_subagent_activity() {
    // The visible part: the interruption notice after the answer and the subagent activity.
    // The event order and the stream and interrupt fields are state, not rows.
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(RUNNING)
        .open();
    s.feed(&answer_delta(PREFIX));
    s.feed(&item_run(&subagent_completed()));
    s.feed(&turn_over("interrupted"));
    s.assert_in_order(&[
        "• The top is PR #42.",
        "• Completed `/root/stack_tip`",
        "■ Conversation interrupted",
    ]);
}

// ---- oracle: chatwidget/tests/terminal_program_status.rs (2 screen-level tests here; 0 state tests left to ui-pane)
// ORACLE chatwidget/tests/terminal_program_status.rs:11 session_status_follows_existing_lifecycle_state kind=ui owner=ui-pane
#[test]
fn session_status_follows_existing_lifecycle_state() {
    // The oracle's sequence of program states (Idle, Working, Blocked, Working, Done, Idle)
    // is state; the visible part is the background-terminal line in the bottom popup.
    let s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(include_str!("fixtures/chat_status_3/session_status.jsonl"))
        .open();
    s.assert_contains("1 background terminal running");
}

// ORACLE chatwidget/tests/terminal_program_status.rs:63 session_status_detail_uses_only_foreground_activity kind=snap owner=ui-pane
#[test]
fn session_status_detail_uses_only_foreground_activity() {
    kit::na(
        Owner::UiPane,
        "asserts the iTerm session detail string of each program status, an escape sent to the terminal (a helper's return), not a screen row or the window title",
    );
}

// ---- oracle: chatwidget/tests/terminal_title.rs (4 screen-level tests here; 3 state tests left to ui-pane)
// ORACLE chatwidget/tests/terminal_title.rs:8 daybreak_status_surfaces_follow_the_thread_preference kind=snap owner=ui-pane
#[test]
fn daybreak_status_surfaces_follow_the_thread_preference() {
    let mut s = Screen::build(Owner::UiPane).size(100, 24).live().open();
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"items":["daybreak"],"terminal_title":["daybreak"]}}}"#);
    s.assert_title("Daybreak off");
    s.assert_has_row_trimmed("Daybreak off");

    let enabled = include_str!("fixtures/chat_status_3/mixed_status_popup.jsonl")
        .lines()
        .filter(|line| line.contains(r#""method":"thread/started""#))
        .collect::<Vec<_>>()
        .join("\n");
    s.feed(&enabled);
    s.assert_title("Daybreak on");
    s.assert_has_row_trimmed("Daybreak on");

    s.feed(r#"{"step":"screen","dir":"chat","ev":{"flags":{"side_conversation_active":true}}}"#);
    s.assert_title("Daybreak off");
    s.assert_has_row_trimmed("Daybreak off");
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"flags":{"side_conversation_active":false}}}"#);
    s.assert_title("Daybreak on");
    s.assert_has_row_trimmed("Daybreak on");
}

// ORACLE chatwidget/tests/terminal_title.rs:38 goal_clock_refresh_redraws_only_when_elapsed_label_changes kind=snap owner=ui-pane
#[test]
fn goal_clock_refresh_redraws_only_when_elapsed_label_changes() {
    // oracle: an active goal with 60 s used, no budget, on a running turn: the indicator reads the
    // elapsed time, redrawn when its label changes (each minute), not on every tick. The goal and
    // the turn start at the moment the app's clock says (the wall clock, which the shell tells the
    // app when the app asks to be woken), so the minute passes by the `clock` step.
    let now = kit::unix_now();
    let mut s = Screen::build(Owner::UiPane).size(100, 24).live().open();
    s.feed(&format!(
        r#"{{"step":"clock","secs":{now}}}
{{"step":"notify","message":{{"method":"thread/goal/updated","params":{{"threadId":"thread-1","turnId":null,"goal":{{"threadId":"thread-1","objective":"Keep improving the benchmark","status":"active","tokenBudget":null,"tokensUsed":0,"timeUsedSeconds":60,"createdAt":{now},"updatedAt":{now}}}}}}}}}
{{"step":"notify","message":{{"method":"turn/started","params":{{"threadId":"thread-1","turn":{{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":{now},"completedAt":null,"durationMs":null}}}}}}}}
"#
    ));
    s.assert_contains("Pursuing goal (1m)");
    s.feed(&format!("{{\"step\":\"clock\",\"secs\":{}}}\n", now + 59));
    s.assert_contains("Pursuing goal (1m)");
    s.feed(&format!("{{\"step\":\"clock\",\"secs\":{}}}\n", now + 60));
    s.assert_contains("Pursuing goal (2m)");
    // (the draw requests and the refresh deadline are state, not drawn: `core/tests/goal.rs`
    // `goal_clock_wakes_when_the_elapsed_label_changes`)
}

// ORACLE chatwidget/tests/terminal_title.rs:96 terminal_title_shows_action_required_while_exec_approval_is_pending kind=ui owner=ui-pane
#[test]
fn terminal_title_shows_action_required_while_exec_approval_is_pending() {
    // oracle: a task runs, an exec approval arrives: the title holds the line that says so and the
    // project; the spinner is not shown. Answering restores the title with the project.
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/action_required.jsonl"))
        .open();
    s.assert_title_ends_with("project");
    s.feed(
        r#"{"step":"request","message":{"method":"item/commandExecution/requestApproval","id":1,"params":{"kind":"command","itemId":"call-action-required","approvalId":"call-action-required","environmentId":null,"command":"bash -lc \"echo hello\"","cwd":"/tmp","reason":"need confirmation","threadId":"thread-1","turnId":"turn-1","startedAtMs":0}}}"#,
    );
    s.assert_title("[ ! ] Action Required | project");
    s.keys("y");
    s.assert_title_has("project");
    s.assert_title_lacks("Action Required");
}

// ORACLE chatwidget/tests/terminal_title.rs:286 thread_identity_renders_names_and_fallbacks_on_both_surfaces kind=snap owner=ui-pane
#[test]
fn thread_identity_renders_names_and_fallbacks_on_both_surfaces() {
    // oracle: a thread id and no name, animations off. Surfaces: the status line (thread-name,
    // thread-title, session-id) and the title (the same ids; the id is cut to 32 graphemes).
    // The live harness names its thread `thread-1` (the seed's `thread` is ignored: a kit need),
    // so the oracle's 36-character id is not on this screen; its cut to `...44665...` is
    // `a_title_part_is_cut_to_its_graphemes_with_dots` in status_surfaces.rs.
    let id = "thread-1";
    let cut = "thread-1";
    let mut s = Screen::build(Owner::UiPane)
        .size(100, 24)
        .script(include_str!("fixtures/chat_status_3/thread_identity.jsonl"))
        .open();
    // unnamed: the name is omitted, the thread title falls back to the id
    s.assert_title(&format!("{id} | {cut}"));
    s.assert_has_row_trimmed(&format!("{id} · {id}"));
    // the default title: the project alone (no activity: animations are off)
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"project_root":"project","animations":false,"items":[]}}}"#);
    s.assert_title("project");
    s.feed(r#"{"step":"notify","message":{"method":"thread/name/updated","params":{"threadId":"thread-1","threadName":"Fix login timeout"}}}"#);
    s.assert_title("Fix login timeout | project");
    // named: the three ids on both surfaces
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"project_root":"project","animations":false,"items":["thread-name","thread-title","session-id"],"terminal_title":["thread-name","thread","session-id"]}}}"#);
    s.assert_title(&format!("Fix login timeout | Fix login timeout | {cut}"));
    s.assert_has_row_trimmed(&format!("Fix login timeout · Fix login timeout · {id}"));
    // a name of blanks is no name
    s.feed(r#"{"step":"notify","message":{"method":"thread/name/updated","params":{"threadId":"thread-1","threadName":"  "}}}"#);
    s.assert_title(&format!("{id} | {cut}"));
}

// ---- oracle: chatwidget/tests/tool_activity_tests.rs (1 screen-level tests here; 0 state tests left to ui-pane)
// ORACLE chatwidget/tests/tool_activity_tests.rs:4 image_result_live_and_replay_render_in_the_owning_call kind=snap owner=ui-pane
#[test]
fn image_result_live_and_replay_render_in_the_owning_call() {
    // The oracle renders the one call's cell live and by replay; both equal the same snapshot.
    // The cell's row on the transcript is set by ui-pane with the seed.
    let item = |done: bool| {
        serde_json::json!({
            "type": "mcpToolCall", "id": "image", "server": "node_repl", "tool": "js",
            "status": if done { "completed" } else { "inProgress" },
            "arguments": {"title": "Inspect screenshot", "code": "showImage()"},
            "appContext": null, "mcpAppUi": null, "pluginId": null, "readOnlyHint": null,
            "result": done.then(|| serde_json::json!({"content": [
                {"type": "text", "text": "Screenshot captured"},
                {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="}
            ], "structuredContent": null, "_meta": null, "isError": false})),
            "error": null, "durationMs": done.then_some(5)
        })
    };
    let notes = |done| {
        let mut call = item(done);
        call["id"] = serde_json::json!("notes");
        call["arguments"]["title"] = serde_json::json!("Read notes");
        if done {
            call["result"]["content"] = serde_json::json!([{"type":"text", "text":"Notes result"}]);
        }
        call
    };
    let at = |s: &Screen| {
        s.rows()
            .iter()
            .position(|row| row.starts_with("• Inspect screenshot"))
            .unwrap_or_else(|| panic!("no call cell:\n{}", s.text()))
    };
    let mut live = Screen::build(Owner::UiPane)
        .size(80, 24)
        .inline(&[])
        .script(RUNNING)
        .open();
    let started = item_run(&item(false));
    live.feed(started.split('\n').next().unwrap_or_default());
    let notes_run = item_run(&notes(true));
    live.feed(notes_run.split('\n').nth(1).unwrap_or_default());
    let completed = item_run(&item(true));
    live.feed(completed.split('\n').nth(1).unwrap_or_default());
    live.assert_snap_region(
        "image_result_live_and_replay_render_in_the_owning_call",
        at(&live),
        0,
    );
    let replay = Screen::build(Owner::UiPane)
        .size(80, 24)
        .inline(&[])
        .replay(vec![kit::replay_turn(
            "turn-1",
            serde_json::json!([item(true), notes(true)]),
        )])
        .open();
    replay.assert_snap_region(
        "image_result_live_and_replay_render_in_the_owning_call",
        at(&replay),
        0,
    );
    for shown in [&live, &replay] {
        shown.assert_in_order(&[
            "Inspect screenshot",
            "Screenshot captured",
            "Returned image",
            "Read notes",
            "Notes result",
        ]);
    }
}

// ---- oracle: status_indicator_widget.rs (8 screen-level tests here; 3 state tests left to ui-pane)
// ORACLE status_indicator_widget.rs:399 renders_with_working_header kind=snap owner=ui-pane snap=renders_with_working_header
#[test]
fn renders_with_working_header() {
    Screen::build(Owner::UiPane)
        .size(80, 2)
        .entry("chat", "working_row")
        .first_frame()
        .open()
        .assert_snap("renders_with_working_header");
}

// ORACLE status_indicator_widget.rs:419 renders_truncated kind=snap owner=ui-pane snap=renders_truncated
#[test]
fn renders_truncated() {
    Screen::build(Owner::UiPane)
        .size(20, 2)
        .entry("chat", "working_row")
        .first_frame()
        .open()
        .assert_snap("renders_truncated");
}

// ORACLE status_indicator_widget.rs:439 renders_wrapped_details_panama_two_lines kind=snap owner=ui-pane snap=renders_wrapped_details_panama_two_lines
#[test]
fn renders_wrapped_details_panama_two_lines() {
    Screen::build(Owner::UiPane)
        .size(30, 3)
        .entry("chat", "working_row_wrapped_details")
        .first_frame()
        .open()
        .assert_snap("renders_wrapped_details_panama_two_lines");
}

// ORACLE status_indicator_widget.rs:469 renders_without_spinner_when_animations_disabled kind=ui owner=ui-pane
#[test]
fn renders_without_spinner_when_animations_disabled() {
    let s = Screen::build(Owner::UiPane)
        .size(80, 1)
        .entry("chat", "working_row_no_animations")
        .first_frame()
        .open();
    s.assert_row_starts_with(0, "Working (0s • esc to interrupt)");
}

// ORACLE status_indicator_widget.rs:494 renders_remapped_interrupt_hint kind=snap owner=ui-pane snap=renders_remapped_interrupt_hint
#[test]
fn renders_remapped_interrupt_hint() {
    Screen::build(Owner::UiPane)
        .size(80, 1)
        .keymap(&[("chat.interrupt_turn", "f12")])
        .entry("chat", "working_row_remapped_interrupt")
        .first_frame()
        .open()
        .assert_snap("renders_remapped_interrupt_hint");
}

// ORACLE status_indicator_widget.rs:515 hook_status_reflows_without_displacing_controls_or_details kind=snap owner=ui-pane snap=hook_status_reflows_with_background_activity snap=hook_status_reflows_without_background_activity
#[test]
fn hook_status_reflows_without_displacing_controls_or_details() {
    // The oracle draws the row alone at four widths: the fit width (2 rows), one column less
    // (3 rows), 24 columns (3 rows) and the fit width again.
    for (entry, snap, widths) in [
        (
            "working_row_hook",
            "hook_status_reflows_without_background_activity",
            [61u16, 60, 24, 61],
        ),
        (
            "working_row_hook_terminal",
            "hook_status_reflows_with_background_activity",
            [124u16, 123, 24, 124],
        ),
    ] {
        let mut s = Screen::build(Owner::UiPane)
            // wider than every frame: a resize to the opening size would blank the screen
            .size(130, 24)
            // the oracle counts a halfwidth katakana's sound mark as a cell of its own
            .legacy_text()
            .entry("chat", entry)
            .first_frame()
            .open();
        for (i, width) in widths.into_iter().enumerate() {
            s.resize(width, 24);
            let frame = if i == 3 {
                format!("{width} columns#2")
            } else {
                format!("{width} columns")
            };
            s.snap(snap).frame(&frame).at(0, 0).assert();
        }
    }
}

// ORACLE status_indicator_widget.rs:352 static_bidi_headers_only_schedule_clock_ticks_without_progress kind=ui owner=ui-pane
#[test]
fn static_bidi_headers_only_schedule_clock_ticks_without_progress() {
    for (entry, animates) in [
        ("working_row_bidi_hebrew_no_progress", false),
        ("working_row_bidi_arabic_no_progress", false),
        ("working_row_effects_shimmer", true),
        ("working_row_bidi_hebrew_progress", true),
    ] {
        let mut s = Screen::build(Owner::UiPane)
            .size(80, 2)
            .terminal_colors(0xf0_f0_f0, 0x10_10_10)
            .entry("chat", entry)
            .first_frame()
            .open();
        let sub_second = s.builds_during(|s| {
            s.wait(500);
        });
        if animates {
            kit::assert_differs(sub_second, 0, entry);
        } else {
            kit::assert_same(sub_second, 0, entry);
            s.wait(600);
            s.assert_contains("(1s •");
        }
    }
}

// ORACLE status_indicator_widget.rs:562 details_overflow_adds_ellipsis kind=snap owner=ui-pane
#[test]
fn details_overflow_adds_ellipsis() {
    let ascii = Screen::build(Owner::UiPane)
        .size(6, 4)
        .entry("chat", "working_row_details_overflow_ascii")
        .first_frame()
        .open();
    let rows = ascii.rows();
    kit::assert_same(rows.len(), 4, "header plus three details rows");
    kit::assert_same(rows[3].ends_with('…'), true, "last details row ends with ellipsis");

    let cjk = Screen::build(Owner::UiPane)
        .size(10, 4)
        .entry("chat", "working_row_details_overflow_cjk")
        .first_frame()
        .open();
    cjk.assert_row(1, "  └ 界界界");
    cjk.assert_row(2, "    界界界");
    cjk.assert_row(3, "    界界…");
}

// ---- oracle: status_indicator_widget/effects_tests.rs (1 screen-level tests here; 0 state tests left to ui-pane)
// ORACLE status_indicator_widget/effects_tests.rs:9 shimmer_and_progress_are_independent_and_obey_master_switch kind=snap owner=ui-pane snap=codex_tui__status_indicator_widget__effects_tests__shimmer_and_progress_are_independent_and_obey_master_switch
#[test]
fn shimmer_and_progress_are_independent_and_obey_master_switch() {
    fn open(entry: &'static str) -> Screen {
        Screen::build(Owner::UiPane)
            .size(80, 2)
            // the oracle's `with_test_default_colors`
            .terminal_colors(0xf0_f0_f0, 0x10_10_10)
            .entry("chat", entry)
            .first_frame()
            .open()
    }
    // (true, false, false): the plain label, "esc" bold, the rest dim.
    let s = open("working_row_effects_plain");
    s.assert_has_row("Working (0s • esc to interrupt)");
    s.assert_text_style("esc", "fg=Rgb(240, 240, 240) bold !dim");
    // (without the blanks at the edges: G46, the presenter drops DIM on a blank cell)
    s.assert_text_style("(0s •", "dim");
    s.assert_text_style("to interrupt)", "dim");
    // (true, false, true): the same label behind the progress bullet.
    open("working_row_effects_progress").assert_has_row("• Working (0s • esc to interrupt)");
    // (true, true, false): each label letter is one shimmer step, the first grey Rgb(128, 128, 128).
    let s = open("working_row_effects_shimmer");
    s.assert_has_row("Working (0s • esc to interrupt)");
    s.assert_text_style("W", "fg=Rgb(128, 128, 128)");
    // (false, true, true): the master switch is off: the plain row, no bullet, no shimmer.
    let s = open("working_row_effects_master_off");
    s.assert_has_row("Working (0s • esc to interrupt)");
    s.assert_absent("• Working");
}

// ---- oracle: chatwidget/statusline_reader_tests.rs (1 screen-level tests here; 0 state tests left to ui-pane)
// ORACLE chatwidget/statusline_reader_tests.rs:27 statusline_resource_requires_one_matching_json_text_item kind=snap owner=ui-pane
#[test]
fn statusline_resource_requires_one_matching_json_text_item() {
    use crate::kit::statusline_resource::{ReadIssue, UiTree, decode_tree};
    use codex_app_server_protocol::McpResourceContent;
    use serde_json::json;

    let uri = "ui://provider/footer";
    let content = |value| serde_json::from_value::<McpResourceContent>(value).expect("valid item");
    let text = |mime: &str, body: &str| content(json!({"uri": uri, "mimeType": mime, "text": body}));
    let item = text("APPLICATION/JSON; charset=utf-8", "null");
    kit::assert_same(
        decode_tree(uri, std::slice::from_ref(&item)),
        Ok(UiTree(None)),
        "matching JSON text item with charset parameter decodes",
    );
    let wrong_uri =
        content(json!({"uri": "ui://wrong", "mimeType": "application/json", "text": "null"}));
    let blob = content(json!({"uri": uri, "mimeType": "application/json", "blob": "bnVsbA=="}));
    for (contents, expected) in [
        (vec![], ReadIssue::Envelope),
        (vec![item.clone(), item], ReadIssue::Envelope),
        (vec![wrong_uri], ReadIssue::Uri),
        (
            vec![content(json!({"uri": uri, "text": "null"}))],
            ReadIssue::Mime,
        ),
        (vec![blob], ReadIssue::Envelope),
        (vec![text("text/plain", "null")], ReadIssue::Mime),
        (vec![text("application/json", "{")], ReadIssue::Tree),
    ] {
        kit::assert_same(
            decode_tree(uri, &contents),
            Err(expected),
            "invalid statusline resource rejected with expected issue",
        );
    }
}
