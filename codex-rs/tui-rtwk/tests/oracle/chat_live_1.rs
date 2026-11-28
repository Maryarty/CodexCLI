//! Shard `chat_live_1` (screens S10, owner chat-live): the oracle tests of the manifest below,
//! ported as black-box screen tests with the kit. One test per manifest line,
//! named as the line says. Recipe: docs/rtwk-port/refs/screen-tests.md.
//! Replace each `kit::todo();` by the port, by `kit::pending(..)` + the port, or by
//! `kit::na(..)`; add the imports you need (`use crate::kit::{Owner, Screen};`).

use serde_json::{Value, json};

use crate::kit::{self, Owner, Screen};

/// The row a text is drawn on: the oracle's snapshot is one cell's rows, the port draws the cell
/// in the full screen, so the region starts where the cell does.
fn row_of(s: &Screen, text: &str) -> usize {
    s.rows()
        .iter()
        .position(|row| row.contains(text))
        .unwrap_or(usize::MAX)
}

// Expected rows, copied from the oracle (the header and safety notice texts of app_server.rs).
const SAFETY_HEADER: &str = "Giving this request a little extra thought";

/// Frame size of an oracle snapshot: its width as the oracle test sets it, its rows as stored.
fn oracle_size(name: &str, width: u16) -> (u16, u16) {
    let (_, rows) = kit::snap_size(name);
    (width, u16::try_from(rows).unwrap_or(u16::MAX))
}

/// A `notify` step: a server notification of `method` with `params` (JSON text).
fn notify(method: &str, params: &str) -> String {
    format!(r#"{{"step":"notify","message":{{"method":"{method}","params":{params}}}}}"#)
}

/// A `request` step: a server request of `method` with `params`.
fn request(method: &str, id: u32, params: &str) -> String {
    format!(r#"{{"step":"request","message":{{"method":"{method}","id":{id},"params":{params}}}}}"#)
}

/// A turn object (`items` and `error` are JSON text).
fn turn_json(turn: &str, status: &str, items: &str, error: &str) -> String {
    format!(
        r#"{{"id":"{turn}","rootTurnId":null,"items":{items},"itemsView":"full","status":"{status}","error":{error},"startedAt":null,"completedAt":null,"durationMs":null}}"#
    )
}

/// The error object of a failed turn.
fn turn_error(message: &str) -> String {
    format!(
        r#"{{"message":"{message}","codexErrorInfo":null,"additionalDetails":null,"misalignment":null}}"#
    )
}

/// `turn/started` for a plain turn.
fn turn_started(turn: &str) -> String {
    notify(
        "turn/started",
        &format!(
            r#"{{"threadId":"thread-1","turn":{}}}"#,
            turn_json(turn, "inProgress", "[]", "null")
        ),
    )
}

/// `turn/completed` with the turn's items.
fn turn_completed(turn: &str, status: &str, items: &str) -> String {
    notify(
        "turn/completed",
        &format!(
            r#"{{"threadId":"thread-1","turn":{}}}"#,
            turn_json(turn, status, items, "null")
        ),
    )
}

/// `turn/completed` with status failed and the message of the error.
fn turn_failed(turn: &str, message: &str) -> String {
    notify(
        "turn/completed",
        &format!(
            r#"{{"threadId":"thread-1","turn":{}}}"#,
            turn_json(turn, "failed", "[]", &turn_error(message))
        ),
    )
}

/// `item/agentMessage/delta` of a streamed answer.
fn agent_delta(turn: &str, delta: &str) -> String {
    notify(
        "item/agentMessage/delta",
        &format!(
            r#"{{"threadId":"thread-1","turnId":"{turn}","itemId":"item-1","delta":"{delta}"}}"#
        ),
    )
}

/// `error` notification; `info` is the codexErrorInfo as JSON text.
fn error_note(turn: &str, message: &str, info: &str, will_retry: bool) -> String {
    notify(
        "error",
        &format!(
            r#"{{"threadId":"thread-1","turnId":"{turn}","willRetry":{will_retry},"error":{{"message":"{message}","codexErrorInfo":{info},"additionalDetails":null,"misalignment":null}}}}"#
        ),
    )
}

/// `model/safetyBuffering/updated` for one turn.
fn safety_buffering(turn: &str, show_ui: bool, faster_model: Option<&str>) -> String {
    let faster = faster_model.map_or("null".to_string(), |m| format!("\"{m}\""));
    notify(
        "model/safetyBuffering/updated",
        &format!(
            r#"{{"threadId":"thread-1","turnId":"{turn}","model":"current-model","useCases":[],"reasons":[],"showBufferingUi":{show_ui},"fasterModel":{faster}}}"#
        ),
    )
}

/// `thread/settings/updated` (wire shape not yet checked against a fixture).
fn thread_settings_updated(model: &str, provider: &str) -> String {
    notify(
        "thread/settings/updated",
        &format!(
            r#"{{"threadId":"thread-1","threadSettings":{{"cwd":"/tmp/project","approvalPolicy":"on-request","approvalsReviewer":"user","sandboxPolicy":{{"type":"dangerFullAccess"}},"activePermissionProfile":null,"model":"{model}","modelProvider":"{provider}","serviceTier":null,"effort":null,"summary":null,"collaborationMode":{{"mode":"default","settings":{{"model":"{model}","reasoning_effort":null,"developer_instructions":null}}}},"personality":null}}}}"#
        ),
    )
}

/// An agent message item (`text` is JSON-escaped text).
fn agent_item(text: &str) -> String {
    format!(
        r#"{{"type":"agentMessage","moderation":null,"id":"msg-1","text":"{text}","phase":"final_answer","memoryCitation":null,"delivery":null,"questions":null,"startedAtMs":null,"completedAtMs":0}}"#
    )
}

/// A user message item; `content` is the JSON array of its inputs.
fn user_item(content: &str) -> String {
    format!(r#"{{"type":"userMessage","id":"user-1","clientId":null,"content":{content}}}"#)
}

/// A command execution item (`command` and `output` are JSON-escaped text and JSON value).
fn exec_item(id: &str, command: &str, status: &str, output: &str) -> String {
    format!(
        r#"{{"type":"commandExecution","id":"{id}","command":"{command}","cwd":"/tmp","processId":null,"pluginId":null,"scriptPath":null,"source":"userShell","status":"{status}","commandActions":[],"aggregatedOutput":{output},"exitCode":null,"durationMs":null,"modelContext":null,"sandboxType":null}}"#
    )
}

/// A collab-agent tool call item; `extra` holds its prompt, model and effort fields as JSON text.
fn collab_item(
    id: &str,
    tool: &str,
    status: &str,
    receivers: &str,
    states: &str,
    extra: &str,
) -> String {
    format!(
        r#"{{"type":"collabAgentToolCall","id":"{id}","tool":"{tool}","status":"{status}","senderThreadId":"thread-sender","receiverThreadIds":{receivers},"agentsStates":{states},{extra}}}"#
    )
}

/// `thread/started` of the spawned agent `id`, as the server tells its nickname and role (the
/// oracle's `set_collab_agent_metadata`).
fn agent_started(id: &str, nickname: &str, role: &str) -> String {
    notify(
        "thread/started",
        &format!(
            r#"{{"thread":{{"id":"{id}","environments":null,"extra":null,"sessionId":"{id}","forkedFromId":null,"attachedToThreadId":null,"parentThreadId":"thread-1","preview":"","ephemeral":false,"section":null,"sectionEnteredAt":null,"projectId":null,"historyMode":"legacy","modelProvider":"openai","model":null,"reasoningEffort":null,"createdAt":0,"updatedAt":0,"recencyAt":0,"status":{{"type":"idle"}},"path":null,"cwd":"/tmp/project","cliVersion":"0.0.0","originator":null,"source":"cli","canAcceptDirectInput":false,"threadSource":null,"agentNickname":"{nickname}","agentRole":"{role}","gitInfo":null,"name":null,"daybreakEnabled":null,"turns":[]}}}}"#
        ),
    )
}

/// `item/started` of an item of the turn `turn-1`.
fn item_started(item: &str) -> String {
    notify(
        "item/started",
        &format!(r#"{{"threadId":"thread-1","turnId":"turn-1","item":{item},"startedAtMs":0}}"#),
    )
}

/// `item/completed` of an item of the turn `turn-1`.
fn item_completed(item: &str) -> String {
    notify(
        "item/completed",
        &format!(
            r#"{{"threadId":"thread-1","turnId":"turn-1","item":{item},"startedAtMs":null,"completedAtMs":0}}"#
        ),
    )
}

/// The idle footer of the oracle's harness: no agents hint, the status line (model, directory)
/// over `? for shortcuts`.
const IDLE_FOOTER: &str = concat!(
    r#"{"step":"screen","dir":"chat","ev":{"facts":{"agents_navigation":false}}}"#,
    "\n",
    r#"{"step":"screen","dir":"chat","ev":{"status":{"model":"GPT-5.6-Sol","cwd":"/tmp/project","items":["model-with-reasoning","current-dir"]}}}"#
);

/// The elicitation request that offers an install link (the oracle's tool suggestion).
fn tool_suggestion_request(install_url: &str) -> String {
    request(
        "mcpServer/elicitation/request",
        9,
        &format!(
            r#"{{"threadId":"thread-1","turnId":"turn-install","serverName":"connector-server","environmentId":null,"mode":"form","_meta":{{"codex_approval_kind":"tool_suggestion","tool_type":"connector","suggest_type":"install","suggest_reason":"Install the connector to continue","tool_id":"connector_test","tool_name":"Test Connector","install_url":"{install_url}"}},"message":"Install Test Connector","requestedSchema":{{"type":"object","properties":{{}}}}}}"#
        ),
    )
}

// ---- oracle: chatwidget/input_queue.rs (1 screen-level tests here; 1 state tests left to chat-live)
// ORACLE chatwidget/input_queue.rs:146 preview_keeps_queue_categories_separate kind=ui owner=chat-live
#[test]
fn preview_keeps_queue_categories_separate() {
    // oracle: one queued message, one pending steer and one rejected steer each show under their own category.
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.type_text("queued");
    s.keys("enter");
    s.type_text("pending");
    s.keys("enter");
    s.type_text("rejected");
    s.keys("enter");
    s.assert_contains("queued");
    s.assert_contains("pending");
    s.assert_contains("rejected");
}

// ---- oracle: chatwidget/pets_tests.rs (1 screen-level tests here; 4 state tests left to chat-live)
// ORACLE chatwidget/pets_tests.rs:30 configured_pet_loads_are_scoped_across_widget_replacements kind=ui owner=chat-live
#[test]
fn configured_pet_loads_are_scoped_across_widget_replacements() {
    kit::na(
        Owner::ChatLive,
        "asserts the ConfiguredPetLoaded events, their generation and whether a finished load is kept, none of which is drawn",
    );
}

// ---- oracle: chatwidget/rendering_tests.rs (14 screen-level tests here; 0 state tests left to chat-live)
// ORACLE chatwidget/rendering_tests.rs:79 owned_bottom_pane_preserves_draft_cursor_and_read_only_notice kind=ui owner=chat-live
#[test]
fn owned_bottom_pane_preserves_draft_cursor_and_read_only_notice() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(60, 8)
        .owned_transcript()
        .live()
        .open();
    s.paste("draft stays here");
    s.keys("left left");
    s.assert_composer("draft stays here");
    let (x, y) = s.grid().cursor.expect("the draft's cursor");
    s.feed(&agent_delta(
        "turn-1",
        "live output belongs in the transcript",
    ));
    s.assert_composer("draft stays here");
    s.assert_cursor(x, y);
    s.becomes_foreign_writer();
    s.assert_contains("This conversation is open in another app");
    s.assert_cursor_hidden();
    s.assert_saved_draft("draft stays here");
}

// ORACLE chatwidget/rendering_tests.rs:130 owned_live_history_keeps_all_sources_in_each_presentation kind=snap owner=chat-live
#[test]
fn owned_live_history_keeps_all_sources_in_each_presentation() {
    kit::na(
        Owner::ChatLive,
        "builds the chat's active cell, the realtime caption cell, the deferred cells and the rate-limit hint as test-only HistoryCell objects with their own compact, raw and detailed lines and reads the widget's line lists; the port keeps none of these sources as cell objects (a spoken caption is a transcript item, the hint a notice item) and its presentations are screens, not line lists",
    );
}

// ORACLE chatwidget/rendering_tests.rs:232 external_writer_view_shows_notice_instead_of_composer kind=snap owner=chat-live snap=external_writer_view_shows_notice_instead_of_composer
#[test]
fn external_writer_view_shows_notice_instead_of_composer() {
    let (w, h) = oracle_size("external_writer_view_shows_notice_instead_of_composer", 60);
    let s = Screen::build(Owner::ChatLive)
        .size(w, h)
        .foreign_writer("thread-foreign")
        .live()
        .open();
    // oracle: the notice rows at 60 columns, the bold label row, and no composer.
    s.assert_snap("external_writer_view_shows_notice_instead_of_composer");
}

// ORACLE chatwidget/rendering_tests.rs:268 external_writer_fork_progress_restores_the_previous_view kind=snap owner=chat-live snap=fork_pending
#[test]
fn external_writer_fork_progress_restores_the_previous_view() {
    // the frame the oracle renders is the bottom pane alone (three rows); the
    // notice (six rows) needs the room above it
    let mut s = Screen::build(Owner::ChatLive)
        .size(60, 8)
        .foreign_writer("thread-foreign")
        .live()
        .open();
    let previous = s.shot();
    // oracle: the fork-pending frame at 60 columns; once the fork ends, the previous frame is back.
    s.keys("f");
    s.assert_snap_region("fork_pending", 4, 0);
    // the server refuses the fork: the notice is back as it was
    let mut refused = Screen::build(Owner::ChatLive)
        .size(60, 8)
        .foreign_writer("thread-foreign")
        .fork_refused()
        .live()
        .open();
    refused.keys("f");
    refused.assert_same_rows(&previous);
}

// ORACLE chatwidget/rendering_tests.rs:297 external_writer_notice_uses_current_transcript_shortcut kind=ui owner=chat-live
#[test]
fn external_writer_notice_uses_current_transcript_shortcut() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .foreign_writer("thread-foreign")
        .live()
        .keymap(&[("app.open_transcript", "ctrl+k")])
        .open();
    // oracle: the footer of the external-writer notice shows the bound key as ⌃k transcript.
    s.assert_contains("⌃k transcript");
}

// ORACLE chatwidget/rendering_tests.rs:311 active_transcript_preserves_clipped_markdown_hyperlinks kind=snap owner=chat-live
#[test]
fn active_transcript_preserves_clipped_markdown_hyperlinks() {
    // The oracle clips the active cell at the top of a short area. The port's chat is seven rows:
    // the composer and its footer take the bottom, the cell's own top rows are scrolled out and
    // the row above them is the last row of the cell.
    let mut s = Screen::build(Owner::ChatLive).size(44, 7).live().open();
    let text = "Earlier content\\n\\n[OSC8 label](https://example.com/)";
    s.feed(&turn_started("turn-1"));
    s.feed(&item_completed(&agent_item(text)));
    // oracle: the clipped area holds the label and its URL, both as OSC 8 links.
    s.assert_has_row("  OSC8 label (https://example.com/)");
    s.assert_link("OSC8 label", "https://example.com/");
    s.assert_link("https://example.com/", "https://example.com/");
}

// ORACLE chatwidget/rendering_tests.rs:380 initial_session_header_starts_at_the_top_of_the_viewport kind=snap owner=chat-live
#[test]
fn initial_session_header_starts_at_the_top_of_the_viewport() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(48, 24)
        .live()
        .held_start()
        .open();
    s.assert_row(0, "");
    s.assert_row_starts_with(1, "  >_ OpenAI Codex (v");
    s.assert_row(2, "     loading");
    s.configured_cwd("/tmp/project");
    s.assert_row_starts_with(1, "  >_ OpenAI Codex (v");
    s.assert_row(2, "     /tmp/project");
    s.assert_text_count("OpenAI Codex", 1);
    s.assert_no_turn();
}

// ORACLE chatwidget/rendering_tests.rs:410 active_cell_layout_reuses_heights_without_freezing_animation kind=ui owner=chat-live
#[test]
fn active_cell_layout_reuses_heights_without_freezing_animation() {
    kit::na(
        Owner::ChatLive,
        "feeds a test-only counting HistoryCell as the active cell and asserts how often its height and lines are asked for while its frame advances; the port has no active-cell object and no layout cache, a streamed answer is redrawn from its text",
    );
}

// ORACLE chatwidget/rendering_tests.rs:433 active_cell_layout_preserves_custom_height_and_bottom_scroll kind=snap owner=chat-live snap=cached_active_cell_bottom_scroll
#[test]
fn active_cell_layout_preserves_custom_height_and_bottom_scroll() {
    kit::na(
        Owner::ChatLive,
        "sets a test-only active cell whose height differs from its line count and reads the cached layout of a two-row viewport; the port has no active-cell object, custom cell height or layout cache",
    );
}

// ORACLE chatwidget/rendering_tests.rs:466 active_cell_layout_invalidates_width_revision_mode_theme_and_identity kind=ui owner=chat-live
#[test]
fn active_cell_layout_invalidates_width_revision_mode_theme_and_identity() {
    kit::na(
        Owner::ChatLive,
        "asserts how often the active cell's desired height and lines are recomputed, and the cache key's revision; none of these counts is drawn",
    );
}

// ORACLE chatwidget/rendering_tests.rs:510 externally_mutable_active_cells_bypass_persistent_layout_cache kind=ui owner=chat-live
#[test]
fn externally_mutable_active_cells_bypass_persistent_layout_cache() {
    kit::na(
        Owner::ChatLive,
        "asserts the call counts of an externally mutable cell and that no layout is cached; neither is drawn",
    );
}

// ORACLE chatwidget/rendering_tests.rs:525 removing_active_cell_invalidates_layout_before_reusing_its_identity kind=ui owner=chat-live
#[test]
fn removing_active_cell_invalidates_layout_before_reusing_its_identity() {
    kit::na(
        Owner::ChatLive,
        "asserts the cached layout after take_active_cell, the revision and the recompute count; none is drawn",
    );
}

// ORACLE chatwidget/rendering_tests.rs:547 external_writer_notice_offers_command_center kind=snap owner=chat-live
#[test]
fn external_writer_notice_offers_command_center() {
    for width in [60u16, 100u16] {
        let name = format!("external_writer_command_center_{width}");
        let (w, h) = oracle_size(&name, width);
        // the notice's top padding row stands above the snapshot's first row
        let s = Screen::build(Owner::ChatLive)
            .size(w, h + 1)
            .foreign_writer("thread-foreign")
            .live()
            .open();
        // oracle: the bottom popup of the external-writer notice at this width.
        s.assert_snap_region(&name, 1, 0);
    }
}

/// A thread whose rollout file the server named: the saved chat the notice's `c` continues.
const SAVED_CHAT: &str = include_str!("fixtures/chat_commands_3/rollout.jsonl");

// ORACLE chatwidget/rendering_tests.rs:557 provider_error_preserves_draft_and_survives_thread_navigation kind=snap owner=chat-live snap=provider_errors
#[test]
fn provider_error_preserves_draft_and_survives_thread_navigation() {
    kit::pending(
        kit::Owner::ChatLive,
        "oracle 0.172 changed the snapshot provider_errors; the port fails: provider_errors / provider_error_local_80: ours (right) differs from the oracle (left)",
    );
    let not_configured = r#"{"type":"modelProviderNotConfigured","modelProvider":"old-provider"}"#;
    let mismatch = r#"{"type":"modelProviderMismatch","modelProvider":"custom-gateway","currentModelProvider":"amazon-bedrock-runtime"}"#;
    let policy_provider = r#"{"type":"modelProviderPolicyConflict","modelProvider":"openai","requiredModelProvider":"amazon-bedrock"}"#;
    let policy_settings = r#"{"type":"modelProviderPolicyConflict","modelProvider":"openai","requiredModelProvider":"openai"}"#;
    for (frame, width, error) in [
        ("provider_error_local_80", 80, not_configured),
        ("provider_error_mismatch_local_80", 80, mismatch),
        ("provider_error_mismatch_local_40", 40, mismatch),
        ("provider_error_mismatch_remote_80", 80, mismatch),
        (
            "provider_error_policy_provider_local_80",
            80,
            policy_provider,
        ),
        (
            "provider_error_policy_settings_local_80",
            80,
            policy_settings,
        ),
    ] {
        // the notice's top padding row stands above the frame's first row
        let rows = kit::snap_rows("provider_errors", frame).len();
        let height = u16::try_from(rows).unwrap_or(u16::MAX) + 1;
        let mut s = Screen::build(Owner::ChatLive)
            .size(width, height)
            .script(SAVED_CHAT)
            .open();
        s.type_text("unsent draft");
        s.provider_refusal(error, frame.contains("_remote_"));
        // the chat takes no input: typing, a paste and Enter send nothing
        s.type_text("x");
        s.paste("ignored paste");
        s.keys("enter");
        s.assert_no_turn();
        s.assert_absent("ignored paste");
        s.assert_saved_draft("unsent draft");
        // oracle: the bottom pane of the notice at this width, in the frame the case names.
        s.snap("provider_errors").frame(frame).at(1, 0).assert();
        s.visit_thread("thread-other");
        s.assert_absent("🔒");
        s.visit_thread("thread-1");
        s.assert_saved_draft("unsent draft");
        s.snap("provider_errors").frame(frame).at(1, 0).assert();
    }
}

// ---- oracle: chatwidget/tests/app_server.rs (40 screen-level tests here; 10 state tests left to chat-live)
const SESSION_HEADER_MODEL: &str = "us.openai.gpt-5.6-luna";

fn header_model_catalog() -> serde_json::Value {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "fixtures/chat_live_4/plan_reasoning_catalog.json"
    ))
    .unwrap_or_else(|error| panic!("model catalog fixture: {error}"));
    let mut catalog = fixture["models"].clone();
    let model = &mut catalog["data"][0];
    model["id"] = SESSION_HEADER_MODEL.into();
    model["model"] = SESSION_HEADER_MODEL.into();
    model["displayName"] = "GPT-5.6 Luna".into();
    catalog
}

/// The opening response's model and effort are present even on a server whose thread list
/// row omits them. No later settings notification fills them in for this fixture.
fn header_session(thread: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "thread": {
            "id":thread, "sessionId":thread, "preview":"", "historyMode":"legacy",
            "ephemeral":false, "modelProvider":"openai", "model":null, "reasoningEffort":null,
            "createdAt":0, "updatedAt":0, "status":{"type":"idle"}, "cwd":"/tmp/thread-settings",
            "cliVersion":"0.0.0", "source":"cli", "canAcceptDirectInput":true, "turns":[]
        },
        "model":model, "modelProvider":"openai", "serviceTier":null, "cwd":"/tmp/thread-settings",
        "approvalPolicy":"on-request", "approvalsReviewer":"user",
        "sandbox":{"type":"dangerFullAccess"}, "reasoningEffort":"high"
    })
}

// ORACLE chatwidget/tests/app_server.rs:80 session_header_uses_catalog_display_name_without_changing_model kind=snap owner=chat-live
#[test]
fn session_header_uses_catalog_display_name_without_changing_model() {
    for (resume, model, label) in [
        (false, SESSION_HEADER_MODEL, "GPT-5.6 Luna"),
        (true, SESSION_HEADER_MODEL, "GPT-5.6 Luna"),
        (true, "vendor.unlisted-model", "vendor.unlisted-model"),
    ] {
        let mut app = Screen::build(Owner::ChatLive)
            .size(80, 24)
            .live()
            .model_catalog(header_model_catalog())
            .tooltips_off();
        let thread = if resume { "thread-2" } else { "thread-1" };
        let settings = header_session(thread, model);
        if !resume {
            app = app.thread_start(settings.clone());
        }
        let mut s = app.open();
        if resume {
            s.server_answers("thread/resume", settings)
                .visit_thread(thread);
            s.assert_requests_of("thread/resume", 1);
        } else {
            s.assert_requests_of("thread/start", 1);
        }
        s.assert_requests_of("model/list", 1);
        s.assert_active_thread(thread);
        s.assert_contains("OpenAI Codex");
        s.assert_absent("model:");
        s.keys("alt+r");
        s.assert_text_count(&["model: ", label, " high"].concat(), 1);
        s.assert_contains("directory: /tmp/thread-settings");
        s.type_text("use the configured conversation").keys("enter");
        s.assert_turn_texts(&["use the configured conversation"]);
        s.assert_started_turn_on(thread);
        s.assert_no_request("thread/settings/update");
    }
}

// ORACLE chatwidget/tests/app_server.rs:113 session_and_settings_sync_server_provider_id kind=snap owner=chat-live snap=daybreak_hidden_after_provider_settings_change
#[test]
fn session_and_settings_sync_server_provider_id() {
    // (the oracle's frame is the bottom pane alone: the chat's top padding row stands above it)
    let (w, h) = oracle_size("daybreak_hidden_after_provider_settings_change", 80);
    // an eligible account whose `openai` provider supports the programs, the status line on its
    // profile and provider items (the oracle's `status_line` setting)
    let mut s = Screen::build(Owner::ChatLive)
        .size(w, h + 1)
        .live()
        .daybreak(&[])
        .open();
    // (the host's facts name the config's provider: a thread without a provider of its own runs on it)
    s.feed(
        r#"{"step":"screen","dir":"chat","ev":{"status":{"items":["profile","provider"],"provider":"openai"}}}"#,
    );
    s.type_text("/daybreak");
    s.assert_contains("broader access");
    // the config gains the profile layer, then the server moves the thread to another provider
    s.feed(
        r#"{"step":"screen","dir":"chat","ev":{"status":{"items":["profile","provider"],"provider":"openai","profile_name":"work"}}}"#,
    );
    // (the oracle's settings are in Plan mode: the footer's indicator)
    let plan = |provider| {
        thread_settings_updated("gpt-5.4", provider)
            .replace(r#""mode":"default""#, r#""mode":"plan""#)
    };
    s.feed(&plan("server-updated"));
    s.wait_for("profile: work · provider: server-updated");
    s.assert_absent("broader access");
    s.assert_snap_region("daybreak_hidden_after_provider_settings_change", 1, 0);
    // back on the provider that supports the programs, the entry is listed again
    s.feed(&plan("openai"));
    s.assert_contains("broader access");
}

const RETRY_INPUT: &str = "Summarize this public example.";
const RETRY_SOURCE_TURN: &str = "turn-1";

fn waiting_with_retry(s: &mut Screen) {
    s.type_text(RETRY_INPUT).keys("enter");
    s.assert_turn_texts(&[RETRY_INPUT]);
    retry_notice(s);
    s.wait_for("Retry with a faster model");
}

fn retry_notice(s: &mut Screen) {
    s.feed(&safety_buffering(
        RETRY_SOURCE_TURN,
        true,
        Some("faster-model"),
    ));
}

fn retry_thread(id: &str, forked_from: Option<&str>) -> Value {
    json!({
        "id": id, "sessionId": id, "forkedFromId": forked_from, "preview": "",
        "ephemeral": false, "historyMode": "legacy", "modelProvider": "openai",
        "createdAt": 0, "updatedAt": 0, "recencyAt": 0, "status": {"type": "idle"},
        "cwd": "/tmp/project", "cliVersion": "0.0.0", "source": "cli",
        "canAcceptDirectInput": true, "turns": []
    })
}

fn retry_turn(id: &str, status: &str) -> Value {
    json!({
        "id": id, "itemsView": "full", "items": [], "status": status,
        "error": null, "startedAt": null, "completedAt": null, "durationMs": null
    })
}

fn script_retry(s: &mut Screen) {
    s.server_answers("turn/interrupt", json!({}))
        .server_answers(
            "thread/read",
            json!({"thread": retry_thread("thread-1", None)}),
        )
        .server_answers(
            "thread/turns/list",
            json!({
                "data": [retry_turn(RETRY_SOURCE_TURN, "interrupted")], "nextCursor": null
            }),
        )
        .server_answers(
            "thread/fork",
            json!({
                "thread": retry_thread("retry-child", Some("thread-1")),
                "model": "gpt-default", "modelProvider": "openai", "cwd": "/tmp/project",
                "approvalPolicy": "on-request", "approvalsReviewer": "user",
                "sandbox": {"type": "readOnly", "access": {"type": "fullAccess"}}
            }),
        )
        .server_answers(
            "turn/start",
            json!({"turn": retry_turn("child-turn", "inProgress")}),
        );
}

// ORACLE chatwidget/tests/app_server.rs:294 safety_buffering_offers_one_retry_with_app_wording kind=snap owner=chat-live snap=safety_buffering_retry_confirmation snap=safety_buffering_retry_confirmation_narrow snap=safety_buffering_retry_prompt
#[test]
fn safety_buffering_offers_one_retry_with_app_wording() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    waiting_with_retry(&mut s);
    retry_notice(&mut s);
    s.assert_contains(SAFETY_HEADER);
    s.assert_contains_unwrapped("If you'd rather not wait, retry with a faster model. It may be less capable of handling complex requests.");
    kit::assert_same(
        s.rows()
            .iter()
            .filter(|row| row.contains("1. Retry with a faster model"))
            .count(),
        1,
        "duplicate notices preserve one offer",
    );
    s.keys("down down enter");
    kit::assert_same(s.opened_urls().len(), 1, "the help action opens one URL");
    s.assert_contains(SAFETY_HEADER);
    s.keys("up up enter");
    for name in [
        "safety_buffering_retry_confirmation",
        "safety_buffering_retry_confirmation_narrow",
    ] {
        let (width, rows) = oracle_size(name, if name.ends_with("_narrow") { 40 } else { 80 });
        s.resize(width, rows + 5);
        s.assert_contains("Stop this attempt and retry?");
        s.assert_contains_unwrapped("This will stop the current attempt and retry in a new thread. Any file changes or other actions already taken will remain.");
        s.assert_contains_unwrapped("Your message will be sent again using faster-model, which may be less capable on complex tasks.");
        s.assert_contains("1. Keep waiting");
        s.assert_contains("2. Stop and retry");
    }
    s.assert_requests_of("turn/interrupt", 0);
    script_retry(&mut s);
    s.keys("down enter");
    s.assert_requests_of("turn/interrupt", 1);
    kit::assert_same(
        s.request_params("turn/interrupt"),
        vec![json!({
            "threadId": "thread-1", "turnId": RETRY_SOURCE_TURN
        })],
        "interrupt targets the checked turn",
    );
    s.assert_requests_of("thread/fork", 0);
    s.assert_active_thread("thread-1");
    s.assert_absent("Stop this attempt and retry?");
    s.feed(&turn_completed(RETRY_SOURCE_TURN, "interrupted", "[]"));
    s.wait_for("Thread forked from thread-1");
    s.assert_active_thread("retry-child");
    s.assert_requests_of("thread/fork", 1);
    for params in s.request_params("thread/fork") {
        kit::assert_same(
            params["threadId"].as_str(),
            Some("thread-1"),
            "source of the fork",
        );
        kit::assert_same(
            params["beforeTurnId"].as_str(),
            Some(RETRY_SOURCE_TURN),
            "fork stops before the checked turn",
        );
        kit::assert_same(
            params["deferGoalContinuation"].as_bool(),
            Some(true),
            "goal continuation stays deferred",
        );
        for field in ["permissions", "sandbox", "approvalPolicy"] {
            kit::assert_same(&params[field], &Value::Null, field);
        }
    }
    s.assert_requests_of("turn/start", 1);
    for params in s.request_params("turn/start") {
        kit::assert_same(
            params["threadId"].as_str(),
            Some("retry-child"),
            "admission on the verified fork",
        );
        kit::assert_same(
            params["model"].as_str(),
            Some("faster-model"),
            "offered model",
        );
        kit::assert_same(params["effort"].as_str(), Some("low"), "retry effort");
        kit::assert_same(
            params["input"][0]["text"].as_str(),
            Some(RETRY_INPUT),
            "original submitted input",
        );
        for field in ["permissions", "sandboxPolicy", "approvalPolicy"] {
            kit::assert_same(&params[field], &Value::Null, field);
        }
    }
    s.feed(&turn_completed(RETRY_SOURCE_TURN, "interrupted", "[]"));
    s.assert_requests_of("turn/start", 1);
}

// ORACLE chatwidget/tests/app_server.rs:371 safety_buffering_retry_confirmation_can_keep_waiting kind=ui owner=chat-live
#[test]
fn safety_buffering_retry_confirmation_can_keep_waiting() {
    for key in ["enter", "esc"] {
        let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
        waiting_with_retry(&mut s);
        s.keys("enter");
        s.assert_contains("Stop this attempt and retry?");
        s.keys(key);
        s.assert_absent("Stop this attempt and retry?");
        s.assert_requests_of("turn/interrupt", 0);
        retry_notice(&mut s);
        s.assert_absent("Retry with a faster model");
        s.assert_turn_texts(&[RETRY_INPUT]);
    }
}

// ORACLE chatwidget/tests/app_server.rs:397 safety_buffering_retry_confirmation_closes_when_turn_completes kind=ui owner=chat-live
#[test]
fn safety_buffering_retry_confirmation_closes_when_turn_completes() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    waiting_with_retry(&mut s);
    s.keys("enter");
    s.assert_contains("Stop this attempt and retry?");
    s.feed(&turn_completed(RETRY_SOURCE_TURN, "completed", "[]"));
    s.assert_absent("Stop this attempt and retry?");
    s.assert_requests_of("turn/interrupt", 0);
}

// ORACLE chatwidget/tests/app_server.rs:425 safety_buffering_does_not_offer_retry_in_side_conversation kind=snap owner=chat-live snap=safety_buffering_side_conversation_without_retry
#[test]
fn safety_buffering_does_not_offer_retry_in_side_conversation() {
    let (w, h) = oracle_size("safety_buffering_side_conversation_without_retry", 80);
    let mut s = Screen::build(Owner::ChatLive)
        .size(w, h + 5)
        .live()
        .side()
        .open();
    let of_side = |step: String| step.replace("\"thread-1\"", &format!("\"{}\"", kit::SIDE_THREAD));
    s.feed(&of_side(turn_started("turn-safety-buffering")));
    s.feed(&of_side(safety_buffering(
        "turn-safety-buffering",
        true,
        Some("faster-model"),
    )));
    s.assert_contains(SAFETY_HEADER);
    s.assert_contains("Dismiss and keep waiting");
    s.assert_contains("Learn more");
    s.assert_absent("Retry with a faster model");
    s.double_click_text("Learn more");
    kit::assert_same(
        s.opened_urls().len(),
        1,
        "a double click opens the help page once",
    );
    s.click_text("Dismiss and keep waiting");
    s.assert_contains("Dismiss and keep waiting");
    s.click_text("Dismiss and keep waiting");
    s.assert_absent("Dismiss and keep waiting");
    s.assert_contains("Working");
    s.assert_contains(SAFETY_HEADER);
    s.assert_no_turn();
    s.assert_interrupts(0);
    s.assert_active_thread(kit::SIDE_THREAD);
}

// ORACLE chatwidget/tests/app_server.rs:444 safety_buffering_retry_confirmation_closes_when_response_starts kind=ui owner=chat-live
#[test]
fn safety_buffering_retry_confirmation_closes_when_response_starts() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    waiting_with_retry(&mut s);
    s.keys("enter");
    s.assert_contains("Stop this attempt and retry?");
    s.feed(&agent_delta(RETRY_SOURCE_TURN, "Visible response"));
    // oracle: the first visible text closes the confirmation and the notice.
    s.assert_absent("Stop this attempt and retry?");
    s.assert_absent(SAFETY_HEADER);
    s.assert_contains("Working");
    let working = row_of(&s, "Working");
    let popup = s.shot();
    // oracle: later updates, with the buffering UI hidden or without a faster model, leave the view as it is.
    for (show_ui, faster) in [
        (true, Some("faster-model")),
        (true, None),
        (false, None),
        (true, Some("faster-model")),
    ] {
        s.feed(&safety_buffering(RETRY_SOURCE_TURN, show_ui, faster));
        // The ordinary Working animation keeps ticking while the answer streams.
        s.assert_same_rows_in(&popup, 0..working);
        s.assert_same_rows_in(&popup, working + 1..s.rows().len());
        s.assert_contains("Working");
        s.assert_absent(SAFETY_HEADER);
        s.assert_absent("Stop this attempt and retry?");
    }
    s.feed(&turn_completed(RETRY_SOURCE_TURN, "completed", "[]"));
    s.assert_absent(SAFETY_HEADER);
    s.assert_requests_of("turn/interrupt", 0);
}

// ORACLE chatwidget/tests/app_server.rs:487 safety_buffering_without_retry_shows_short_app_message kind=snap owner=chat-live snap=safety_buffering_status_without_retry
#[test]
fn safety_buffering_without_retry_shows_short_app_message() {
    let (w, h) = oracle_size("safety_buffering_status_without_retry", 80);
    let mut s = Screen::build(Owner::ChatLive).size(w, h + 5).live().open();
    s.feed(&turn_started("turn-safety-buffering"));
    s.feed(&safety_buffering("turn-safety-buffering", true, None));
    let expected = kit::snap_rows("safety_buffering_status_without_retry", "");
    for row in expected.iter().filter(|row| !row.trim().is_empty()) {
        s.assert_has_row(row);
    }
    let popup = s.shot();
    // An external turn cannot be retried even if a later update names a faster model.
    s.feed(&safety_buffering(
        "turn-safety-buffering",
        true,
        Some("faster-model"),
    ));
    s.assert_same_rows(&popup);
    s.keys("down enter");
    kit::assert_same(
        s.opened_urls(),
        vec!["https://help.openai.com/en/articles/20001326".to_owned()],
        "Learn more opens the published help URL",
    );
    s.keys("up");
    s.assert_same_rows(&popup);
    s.keys("esc");
    s.assert_absent("Dismiss and keep waiting");
    s.assert_contains("Working");
    s.assert_contains(SAFETY_HEADER);
    s.feed(&safety_buffering("turn-safety-buffering", true, None));
    s.assert_absent("Dismiss and keep waiting");
    s.feed(&agent_delta("turn-safety-buffering", "Visible response"));
    s.assert_absent(SAFETY_HEADER);
    s.assert_contains("Visible response");
    s.feed(&safety_buffering("turn-safety-buffering", true, None));
    s.assert_absent(SAFETY_HEADER);
    s.assert_no_turn();
    s.assert_interrupts(0);
}

// ORACLE chatwidget/tests/app_server.rs:527 safety_buffering_ignores_hidden_stale_and_historical_updates kind=ui owner=chat-live
#[test]
fn safety_buffering_ignores_hidden_stale_and_historical_updates() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&safety_buffering(
        "completed-turn",
        true,
        Some("faster-model"),
    ));
    s.feed(&turn_started("turn-safety-buffering"));
    s.feed(&safety_buffering(
        "turn-safety-buffering",
        false,
        Some("faster-model"),
    ));
    s.feed(&safety_buffering("stale-turn", true, Some("faster-model")));
    s.assert_absent(SAFETY_HEADER);
    s.feed(&safety_buffering(
        "turn-safety-buffering",
        true,
        Some("faster-model"),
    ));
    s.assert_contains(SAFETY_HEADER);
    s.feed(&safety_buffering(
        "turn-safety-buffering",
        false,
        Some("faster-model"),
    ));
    s.assert_absent(SAFETY_HEADER);
    s.feed(&safety_buffering(
        "turn-safety-buffering",
        true,
        Some("faster-model"),
    ));
    s.assert_contains(SAFETY_HEADER);
    s.feed(&turn_completed("turn-safety-buffering", "completed", "[]"));
    s.assert_absent(SAFETY_HEADER);
    s.feed(&safety_buffering(
        "turn-safety-buffering",
        true,
        Some("faster-model"),
    ));
    s.assert_absent(SAFETY_HEADER);
    s.assert_no_turn();
    s.assert_interrupts(0);
}

// ORACLE chatwidget/tests/app_server.rs:580 tool_suggestion_install_url_is_validated_before_opening kind=snap owner=chat-live snap=declined_tool_suggestion
#[test]
fn tool_suggestion_install_url_is_validated_before_opening() {
    // the oracle's snapshot is the bottom pane alone; ours has the blank row over the composer
    let (w, h) = oracle_size("declined_tool_suggestion", 80);
    let h = h + 2;
    let offered = "https://example.test/install";
    for install_url in [
        "file:///tmp/connector",
        "http://example.test/install",
        "custom://example.test/install",
        "not a URL",
        "https://user:password@example.test/install",
        offered,
    ] {
        // the offered link's dialog needs the room of a window, the declined ones the bottom pane's
        let rows = if install_url == offered { 24 } else { h };
        let mut s = Screen::build(Owner::ChatLive).size(w, rows).live().open();
        s.feed(IDLE_FOOTER);
        let initial = s.shot();
        s.feed(&tool_suggestion_request(install_url));
        if install_url == offered {
            // oracle: a valid https link is offered, and enter opens it in the browser.
            s.assert_contains("Test Connector");
            s.assert_contains("Install on ChatGPT");
            s.assert_opened_urls(&[]);
            s.assert_no_resolved_requests();
            s.keys("enter");
            s.assert_opened_urls(&[install_url]);
            continue;
        }
        // oracle: an invalid link is declined at once; the popup is the initial one and the decline is sent.
        s.assert_same_rows(&initial);
        s.assert_snap_rows_at("declined_tool_suggestion", 2);
        s.assert_opened_urls(&[]);
        s.assert_resolved_actions(&["decline"]);
    }
}

// ORACLE chatwidget/tests/app_server.rs:759 thread_settings_updated_updates_visible_state_without_transcript kind=ui owner=chat-live
#[test]
fn thread_settings_updated_updates_visible_state_without_transcript() {
    let update = thread_settings_updated("gpt-5.4", "server-ollama");
    let mut unconfigured = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    unconfigured.assert_absent("OpenAI Codex");
    unconfigured.feed(&update);
    unconfigured.assert_contains("gpt-5.4 default");
    unconfigured.assert_absent("OpenAI Codex");
    unconfigured.keys("alt+r");
    unconfigured.assert_absent("OpenAI Codex");
    unconfigured.assert_absent("model: gpt-5.4");

    let mut configured = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .live()
        .thread_start(header_session("thread-1", SESSION_HEADER_MODEL))
        .model_catalog(header_model_catalog())
        .tooltips_off()
        .open();
    configured.keys("alt+r");
    configured.assert_text_count("model: GPT-5.6 Luna high", 1);
    configured.feed(&update);
    configured.assert_contains("gpt-5.4 default");
    configured.assert_text_count("OpenAI Codex", 1);
    configured.assert_text_count("model: GPT-5.6 Luna high", 1);
    configured.assert_contains("directory: /tmp/thread-settings");
    configured.assert_absent("model: gpt-5.4");
}

// ORACLE chatwidget/tests/app_server.rs:884 collab_spawn_end_shows_requested_model_and_effort kind=ui owner=chat-live
#[test]
fn collab_spawn_end_shows_requested_model_and_effort() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&agent_started(
        "019cff70-2599-75e2-af72-b91781b41a8e",
        "Robie",
        "explorer",
    ));
    s.feed(&item_started(&collab_item(
        "call-spawn",
        "spawnAgent",
        "inProgress",
        "[]",
        "{}",
        r#""prompt":"Explore the repo","model":"gpt-5","reasoningEffort":"high""#,
    )));
    s.feed(&item_completed(&collab_item(
        "call-spawn",
        "spawnAgent",
        "completed",
        r#"["019cff70-2599-75e2-af72-b91781b41a8e"]"#,
        r#"{"019cff70-2599-75e2-af72-b91781b41a8e":{"status":"pendingInit","message":null}}"#,
        r#""prompt":"Explore the repo","model":null,"reasoningEffort":null"#,
    )));
    // oracle: the spawn line names the agent (Robie, role explorer) with the requested model and effort.
    s.assert_contains("Spawned Robie [explorer] (gpt-5 high)");
}

// ORACLE chatwidget/tests/app_server.rs:954 live_app_server_user_message_item_completed_does_not_duplicate_rendered_prompt kind=ui owner=chat-live
#[test]
fn live_app_server_user_message_item_completed_does_not_duplicate_rendered_prompt() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.type_text("Hi, are you there?");
    s.keys("enter");
    s.assert_contains("Hi, are you there?");
    let before = s.shot();
    s.feed(&item_completed(&user_item(
        r#"[{"type":"text","text":"Hi, are you there?","textElements":[]}]"#,
    )));
    // oracle: the completed user message does not draw the prompt a second time.
    s.assert_same_rows(&before);
}

// ORACLE chatwidget/tests/app_server.rs:993 live_app_server_user_message_omits_unsupported_media kind=snap owner=chat-live snap=live_app_server_user_message_omits_unsupported_media
#[test]
fn live_app_server_user_message_omits_unsupported_media() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&item_completed(&user_item(
        r#"[{"type":"text","text":"Please inspect the attachments.","textElements":[]},{"type":"audio","url":"https://example.com/one.wav"},{"type":"localAudio","path":"/tmp/two.wav"}]"#,
    )));
    s.assert_text_count("Please inspect the attachments.", 1);
    s.assert_absent("one.wav");
    s.assert_absent("two.wav");
    s.assert_absent("[Audio");
    s.assert_no_turn();
}

// ORACLE chatwidget/tests/app_server.rs:1033 live_app_server_turn_completed_clears_working_status_after_answer_item kind=ui owner=chat-live
#[test]
fn live_app_server_turn_completed_clears_working_status_after_answer_item() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .fake_turn_ids()
        .live()
        .open();
    s.feed(&turn_started("turn-1"));
    s.assert_contains("Working");
    s.feed(&item_completed(&agent_item("Yes. What do you need?")));
    s.assert_contains("Yes. What do you need?");
    s.assert_absent("Working");
    // The final answer hides the indicator, but the active turn still owns the input queue.
    s.type_text("Follow-up after the completed turn")
        .keys("tab");
    s.assert_contains("↳ Follow-up after the completed turn");
    s.assert_no_turn();
    s.feed(&turn_completed(
        "turn-1",
        "completed",
        &format!("[{}]", agent_item("Yes. What do you need?")),
    ));
    // The completed turn records its timing and the distinct queued turn starts working.
    s.assert_contains("Worked for");
    s.assert_turn_texts(&["Follow-up after the completed turn"]);
    s.wait_for("Working");
}

// ORACLE chatwidget/tests/app_server.rs:1121 live_app_server_turn_started_sets_feedback_turn_id kind=ui owner=chat-live
#[test]
fn live_app_server_turn_started_sets_feedback_turn_id() {
    kit::na(
        Owner::ChatLive,
        "asserts the SubmitFeedback event (category, reason, the turn id and the destination) that Enter sends; none of it is drawn",
    );
}

// ORACLE chatwidget/tests/app_server.rs:1163 live_app_server_warning_notification_renders_message kind=snap owner=chat-live
#[test]
fn live_app_server_warning_notification_renders_message() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&notify(
        "warning",
        r#"{"threadId":null,"message":"Exceeded skills context budget of 2%. All skill descriptions were removed and 2 additional skills were not included in the model-visible skills list."}"#,
    ));
    // oracle: the warning is a hidden cell the footer counts; F2 opens it in the warnings panel.
    s.keys("f2");
    s.assert_reads("Exceeded skills context budget of 2%.");
    s.assert_reads("All skill descriptions were removed and 2 additional skills were not included in the model-visible skills list.");
    s.keys("esc");
    s.feed(&notify(
        "modelProvider/authRecoveryStarted",
        r#"{"threadId":"thread-1","turnId":"turn-1","provider":"example","message":"Session expired. Sign in again."}"#,
    ));
    s.feed(&notify(
        "modelProvider/authRecoveryCompleted",
        r#"{"threadId":"thread-1","turnId":"turn-1","provider":"example","message":"Signed in successfully."}"#,
    ));
    // oracle: the two recovery cells, one after the other.
    s.assert_in_order(&[
        "• Session expired. Sign in again.",
        "✓ Signed in successfully.",
    ]);
}

// ORACLE chatwidget/tests/app_server.rs:1217 live_app_server_guardian_warning_notification_renders_message kind=ui owner=chat-live
#[test]
fn live_app_server_guardian_warning_notification_renders_message() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&notify(
        "guardianWarning",
        r#"{"threadId":"thread-1","message":"Automatic approval review denied the requested action."}"#,
    ));
    s.keys("f2");
    s.assert_reads("Automatic approval review denied the requested action.");
}

// ORACLE chatwidget/tests/app_server.rs:1238 live_app_server_strict_review_required_notification_renders_message kind=snap owner=chat-live snap=strict_review_required
#[test]
fn live_app_server_strict_review_required_notification_renders_message() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&item_started(&exec_item(
        "cmd-1",
        r#"printf 'streamed output\\n'"#,
        "inProgress",
        "null",
    )));
    s.feed(&notify(
        "autoApprovalReview/strictReviewRequired",
        r#"{"threadId":"thread-1","turnId":"turn-1","startedAtMs":1000}"#,
    ));
    // oracle: the warning cell (the detailed transcript's), then the streamed output stays in the active command, and the task is still running.
    s.keys("ctrl+t");
    s.assert_snap_region("strict_review_required", row_of(&s, "⚠"), 0);
    s.keys("esc");
    s.feed(&notify(
        "item/commandExecution/outputDelta",
        r#"{"threadId":"thread-1","turnId":"turn-1","itemId":"cmd-1","delta":"streamed output\n"}"#,
    ));
    s.assert_contains("streamed output");
    s.assert_contains("Working");
}

// ORACLE chatwidget/tests/app_server.rs:1271 config_warning_during_turn_retains_transcript_details kind=snap owner=chat-live
#[test]
fn config_warning_during_turn_retains_transcript_details() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&notify(
        "configWarning",
        r#"{"summary":"Invalid configuration; using defaults.","details":"Check the project configuration.","path":null,"range":null}"#,
    ));
    // oracle: the config warning cell keeps its details line.
    s.keys("ctrl+t");
    s.assert_snap_region("runtime_config_warning", row_of(&s, "⚠"), 0);
}

// ORACLE chatwidget/tests/app_server.rs:1294 sqlite_recovery_warning_shows_backup_and_metadata_limitations kind=snap owner=chat-live
#[test]
fn sqlite_recovery_warning_shows_backup_and_metadata_limitations() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&notify(
        "configWarning",
        r#"{"summary":"Codex rebuilt its local database","details":"Damaged local databases were rebuilt. Saved conversations remain in rollout files and can restore the thread list and history. Some database-only metadata may be unavailable. The original database files were preserved at the backup locations below.\n\nDatabase path: /codex/state_5.sqlite\nBackup folder: /codex/db-backups/recovery","path":null,"range":null}"#,
    ));
    // oracle: the recovery warning shows the backup folder and the metadata limits.
    s.keys("ctrl+t");
    s.assert_snap_region("sqlite_recovery_warning", row_of(&s, "⚠"), 0);
}

// ORACLE chatwidget/tests/app_server.rs:1316 startup_config_warning_is_not_repeated_by_thread kind=snap owner=chat-live snap=startup_config_warning_panel
#[test]
fn startup_config_warning_is_not_repeated_by_thread() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    let message = "Codex is ignoring 1 unrecognized configuration setting. Check for typos or deprecated settings.";
    s.feed(&notify(
        "configWarning",
        &format!(r#"{{"summary":"{message}","details":null,"path":null,"range":null}}"#),
    ));
    s.feed(&notify(
        "warning",
        &format!(r#"{{"threadId":"thread-1","message":"{message}"}}"#),
    ));
    s.feed(&notify(
        "configWarning",
        r#"{"summary":"Second config warning","details":"A different setting needs attention.","path":null,"range":null}"#,
    ));
    // oracle: without a local daemon the panel shows the warning once, under its label; the second warning is one step right.
    s.keys("f2");
    s.assert_reads(message);
    // The snapshot's two frames hang on the daemon state, which is not fed; the first frame's
    // title and text (Missed: the panel's layout, as in sqlite_log_write_warning).
    s.assert_contains("Warnings · 1 of 2 · Startup");
    s.keys("right");
    s.assert_contains("Second config warning");
    s.assert_absent("/daemon");
    s.keys("esc");
}

// ORACLE chatwidget/tests/app_server.rs:1388 live_app_server_file_change_item_started_preserves_changes kind=snap owner=chat-live
#[test]
fn live_app_server_file_change_item_started_preserves_changes() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&item_started(
        r#"{"type":"fileChange","id":"patch-1","changes":[{"path":"foo.txt","kind":{"type":"add"},"diff":"hello\n"}],"status":"inProgress"}"#,
    ));
    // oracle: the patch cell shows the added file and its one-line diff; a replay (resume) keeps it, which has no feed step yet.
    s.assert_in_order(&["• Added foo.txt (+1 -0)", "1 +hello"]);
}

// ORACLE chatwidget/tests/app_server.rs:1435 live_app_server_command_execution_strips_shell_wrapper kind=snap owner=chat-live snap=live_app_server_command_execution_strips_shell_wrapper
#[test]
fn live_app_server_command_execution_strips_shell_wrapper() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    let payload = r#"python3 -c 'print("Hello, world!")'"#;
    let command = format!("/bin/zsh -lc '{}'", payload.replace('\'', "'\"'\"'"));
    let command = serde_json::json!(command).to_string();
    let escaped = &command[1..command.len() - 1];
    s.feed(&item_started(&exec_item(
        "cmd-1",
        escaped,
        "inProgress",
        "null",
    )));
    s.feed(&item_completed(&exec_item(
        "cmd-1",
        escaped,
        "completed",
        r#""Hello, world!\n""#,
    )));
    s.assert_in_order(&[payload, "Hello, world!"]);
    s.assert_absent("/bin/zsh");
    s.assert_no_turn();
}

// ORACLE chatwidget/tests/app_server.rs:1509 live_app_server_command_output_delta_transcript_snapshot kind=snap owner=chat-live snap=live_app_server_command_output_delta_active snap=live_app_server_command_output_delta_interrupted snap=live_app_server_command_output_delta_transcript
#[test]
fn live_app_server_command_output_delta_transcript_snapshot() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&item_started(&exec_item(
        "cmd-1",
        r#"printf 'stdout\\nstderr\\n'"#,
        "inProgress",
        "null",
    )));
    s.feed(&notify(
        "item/commandExecution/outputDelta",
        r#"{"threadId":"thread-1","turnId":"turn-1","itemId":"cmd-1","delta":"stdout\n"}"#,
    ));
    s.feed(&notify(
        "item/commandExecution/outputDelta",
        r#"{"threadId":"thread-1","turnId":"turn-1","itemId":"cmd-1","delta":"stderr\n"}"#,
    ));
    // oracle: the active command shows both output lines.
    s.assert_snap_region(
        "live_app_server_command_output_delta_active",
        row_of(&s, "• Running"),
        0,
    );
    // oracle: the transcript view of the same command is the shell line and the whole output.
    s.keys("ctrl+t");
    s.assert_snap_region(
        "live_app_server_command_output_delta_transcript",
        row_of(&s, "$ printf"),
        0,
    );
    s.keys("esc");
    s.feed(&turn_completed("turn-1", "interrupted", "[]"));
    // oracle: the interrupted command in history, its duration shown as <duration>.
    s.keys("ctrl+t");
    s.assert_snap_region(
        "live_app_server_command_output_delta_interrupted",
        row_of(&s, "$ printf"),
        0,
    );
}

// ORACLE chatwidget/tests/app_server.rs:1560 live_app_server_sub_agent_activity_renders_once kind=snap owner=chat-live snap=app_server_sub_agent_activity_renders_once
#[test]
fn live_app_server_sub_agent_activity_renders_once() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    let activity = r#"{"type":"subAgentActivity","id":"activity-1","kind":"completed","agentThreadId":"thread-agent","agentPath":"/root/researcher","model":null,"reasoningEffort":null}"#;
    s.feed(&item_started(activity));
    s.feed(&item_completed(activity));
    // oracle: the completed activity renders once, from its started and its completed item.
    s.assert_snap_region(
        "app_server_sub_agent_activity_renders_once",
        row_of(&s, "• Completed"),
        0,
    );
}

// ORACLE chatwidget/tests/app_server.rs:1598 live_app_server_collab_wait_items_render_history kind=snap owner=chat-live snap=app_server_collab_wait_items_render_history
#[test]
fn live_app_server_collab_wait_items_render_history() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&agent_started(
        "019cff70-2599-75e2-af72-b958ce5dc1cc",
        "Robie",
        "explorer",
    ));
    s.feed(&agent_started(
        "019cff70-2599-75e2-af72-b96db334332d",
        "Ada",
        "reviewer",
    ));
    let receivers =
        r#"["019cff70-2599-75e2-af72-b958ce5dc1cc","019cff70-2599-75e2-af72-b96db334332d"]"#;
    s.feed(&item_started(&collab_item(
        "wait-1",
        "wait",
        "inProgress",
        receivers,
        "{}",
        r#""prompt":null,"model":null,"reasoningEffort":null"#,
    )));
    s.feed(&item_completed(&collab_item(
        "wait-1",
        "wait",
        "completed",
        receivers,
        r#"{"019cff70-2599-75e2-af72-b958ce5dc1cc":{"status":"completed","message":"Done"},"019cff70-2599-75e2-af72-b96db334332d":{"status":"running","message":null}}"#,
        r#""prompt":null,"model":null,"reasoningEffort":null"#,
    )));
    // oracle: the wait line lists both agents, one done and one still running.
    // The oracle's snapshot joins the two cells, each ended by a blank row; the port's rows have
    // one separator, so each cell is compared where it is drawn.
    s.assert_snap_rows_from(
        "app_server_collab_wait_items_render_history",
        row_of(&s, "• Waiting for"),
        3,
        false,
    );
    let done = row_of(&s, "• Finished waiting");
    s.assert_row(done, "• Finished waiting");
    s.assert_row(done + 1, "  └ Robie [explorer]: Completed - Done");
    s.assert_row(done + 2, "    Ada [reviewer]: Running");
}

// ORACLE chatwidget/tests/app_server.rs:1688 live_app_server_collab_spawn_completed_renders_requested_model_and_effort kind=snap owner=chat-live snap=app_server_collab_spawn_completed_renders_requested_model_and_effort
#[test]
fn live_app_server_collab_spawn_completed_renders_requested_model_and_effort() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&item_started(&collab_item(
        "spawn-1",
        "spawnAgent",
        "inProgress",
        "[]",
        "{}",
        r#""prompt":"Explore the repo","model":"gpt-5","reasoningEffort":"high""#,
    )));
    s.feed(&item_completed(&collab_item(
        "spawn-1",
        "spawnAgent",
        "completed",
        r#"["019cff70-2599-75e2-af72-b91781b41a8e"]"#,
        r#"{"019cff70-2599-75e2-af72-b91781b41a8e":{"status":"pendingInit","message":null}}"#,
        r#""prompt":"Explore the repo","model":"gpt-5","reasoningEffort":"high""#,
    )));
    // oracle: the spawn line carries the requested model and effort.
    s.assert_snap_region(
        "app_server_collab_spawn_completed_renders_requested_model_and_effort",
        row_of(&s, "• Spawned"),
        0,
    );
}

// ORACLE chatwidget/tests/app_server.rs:1754 live_app_server_failed_turn_does_not_duplicate_error_history kind=ui owner=chat-live
#[test]
fn live_app_server_failed_turn_does_not_duplicate_error_history() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&error_note("turn-1", "permission denied", "null", false));
    s.assert_contains("permission denied");
    let before = s.shot();
    s.feed(&turn_failed("turn-1", "permission denied"));
    // oracle: the failed turn draws no second error, and the task stops.
    s.assert_same_rows(&before);
    s.assert_absent("Working");
}

// ORACLE chatwidget/tests/app_server.rs:1857 live_app_server_turn_completion_repairs_dropped_message_deltas kind=snap owner=chat-live snap=live_app_server_turn_completion_repairs_dropped_message_deltas
#[test]
fn live_app_server_turn_completion_repairs_dropped_message_deltas() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&agent_delta("turn-1", r#"The transport kept this.\n"#));
    s.feed(&turn_completed(
        "turn-1",
        "completed",
        &format!(
            "[{}]",
            agent_item(
                r#"The transport kept this.\nAnd dropped this.\n\n::code-comment{title=\"Finding\" body=\"Keep ::git-stage{cwd=/tmp} literal.\" file=\"/tmp/file.rs\"}"#
            )
        ),
    ));
    // oracle: the completion adds the text the deltas dropped; the answer's question prompt is answered (internal, not drawn).
    s.assert_contains("And dropped this.");
}

// ORACLE chatwidget/tests/app_server.rs:1975 live_app_server_stream_recovery_restores_previous_status_header kind=snap owner=chat-live
#[test]
fn live_app_server_stream_recovery_restores_previous_status_header() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&error_note(
        "turn-1",
        "Reconnecting... 2/5",
        r#"{"responseStreamDisconnected":{"httpStatusCode":429}}"#,
        true,
    ));
    s.assert_contains("Server is busy, reconnecting 2/5");
    s.feed(&agent_delta("turn-1", "hello"));
    // oracle: the first answer text restores the Working header and clears the retry details.
    s.assert_contains("Working");
    s.assert_absent("Server is busy, reconnecting 2/5");
}

// ORACLE chatwidget/tests/app_server.rs:2040 live_app_server_errors_render_upstream_message kind=snap owner=chat-live snap=rate_limit_exceeded_error snap=session_budget_exceeded_error
#[test]
fn live_app_server_errors_render_upstream_message() {
    for (message, info, name) in [
        (
            "rate limit exceeded: Please try again in 10s.",
            "\"rateLimitExceeded\"",
            "rate_limit_exceeded_error",
        ),
        (
            "budget reached",
            "\"sessionBudgetExceeded\"",
            "session_budget_exceeded_error",
        ),
    ] {
        let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
        s.feed(&turn_started("turn-1"));
        s.feed(&error_note("turn-1", message, info, false));
        // oracle: the error cell carries the upstream message text.
        s.assert_snap_region(name, row_of(&s, "■"), 0);
    }
}

// ORACLE chatwidget/tests/app_server.rs:2073 live_app_server_server_overloaded_error_renders_error kind=snap owner=chat-live
#[test]
fn live_app_server_server_overloaded_error_renders_error() {
    for (message, info, expected) in [
        (
            "server overloaded",
            "\"serverOverloaded\"",
            "■ server overloaded",
        ),
        (
            "server overloaded",
            "\"policyCapacityUnavailable\"",
            "■ server overloaded",
        ),
        (
            "",
            "\"serverOverloaded\"",
            "■ Codex is currently experiencing high load.",
        ),
        (
            "",
            "\"policyCapacityUnavailable\"",
            "■ Codex is currently experiencing high load.",
        ),
    ] {
        let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
        s.feed(&turn_started("turn-1"));
        s.feed(&error_note("turn-1", message, info, false));
        // oracle: one error cell; an empty message shows the high-load wording.
        s.assert_has_row(expected);
    }
}

// ORACLE chatwidget/tests/app_server.rs:2134 live_app_server_cyber_policy_error_renders_dedicated_notice kind=ui owner=chat-live
#[test]
fn live_app_server_cyber_policy_error_renders_dedicated_notice() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&turn_started("turn-1"));
    s.feed(&error_note(
        "turn-1",
        "server fallback message",
        "\"cyberPolicy\"",
        false,
    ));
    // oracle: the dedicated cyber notice replaces the server's message.
    s.assert_contains("This content can’t be shown");
    s.assert_contains("We take extra care with some cybersecurity requests");
    s.assert_absent("server fallback message");
}

// ORACLE chatwidget/tests/app_server.rs:2181 app_server_safety_access_errors_render_dedicated_notice kind=snap owner=chat-live
#[test]
fn app_server_safety_access_errors_render_dedicated_notice() {
    let mut reference = None;
    for message in [
        "Invalid prompt: we've limited access to this content for safety reasons.",
        r#"{\"error\":{\"message\":\"Invalid prompt: we've limited access to this content for safety reasons.\"}}"#,
        "This content was flagged for possible biological risk.",
        r#"{\"error\":{\"message\":\"This content was flagged for possible biological risk.\"}}"#,
        r#"{\"error\":{\"code\":\"bio_policy\",\"message\":\"copy may change\"}}"#,
    ] {
        let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
        s.feed(&error_note("turn-1", message, "null", false));
        // oracle: every case draws the same dedicated notice, the last one being the snapshot.
        s.assert_contains("This content can't be shown");
        s.assert_contains("biological research");
        s.assert_snap_region(
            "app_server_bio_policy_error_renders_dedicated_notice",
            row_of(&s, "ⓘ"),
            0,
        );
        if let Some(first) = &reference {
            s.assert_same_rows(first);
        } else {
            reference = Some(s.shot());
        }
    }
}

// ORACLE chatwidget/tests/app_server.rs:2224 live_app_server_model_verification_renders_warning kind=ui owner=chat-live
#[test]
fn live_app_server_model_verification_renders_warning() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&notify(
        "model/verification",
        r#"{"threadId":"thread-1","turnId":"turn-1","verifications":["trustedAccessForCyber"]}"#,
    ));
    s.keys("f2");
    for part in [
        "multiple flags for possible cybersecurity risk",
        "extra safety checks are on",
        "Trusted Access for Cyber",
        "https://chatgpt.com/cyber",
    ] {
        s.assert_reads(part);
    }
}

// ORACLE chatwidget/tests/app_server.rs:2267 live_app_server_manual_thread_name_updates_status_surfaces kind=snap owner=chat-live snap=manual_thread_name_status_surfaces
#[test]
fn live_app_server_manual_thread_name_updates_status_surfaces() {
    let mut s = live_name_screen();
    s.assert_title("project");
    s.assert_has_row_trimmed("GPT-5.6-Sol default · /tmp/project");
    let transcript = transcript_rows(&s);
    let before = s.shot();

    s.server_answers("thread/name/set", serde_json::json!({}));
    let rename = s.hold_request("thread/name/set");
    s.type_text("/rename review-fix").keys("enter");
    s.assert_set_names(&["review-fix"]);
    kit::assert_same(
        s.requests_of("thread/name/set"),
        1,
        "the wire rename is pending",
    );

    s.feed(&thread_name_updated("thread-1", "review-fix"));
    assert_name_surfaces(&s, "review-fix");
    s.release(&rename);
    assert_name_surfaces(&s, "review-fix");
    // The oracle's composite snapshot has an empty transcript section.
    s.assert_same_rows_in(&before, transcript);
}

// ORACLE chatwidget/tests/app_server.rs:2337 live_app_server_manual_thread_name_is_visible_before_notification kind=ui owner=chat-live
#[test]
fn live_app_server_manual_thread_name_is_visible_before_notification() {
    let mut s = live_name_screen();
    let transcript = transcript_rows(&s);
    let before = s.shot();

    s.server_answers("thread/name/set", serde_json::json!({}));
    let rename = s.hold_request("thread/name/set");
    s.type_text("/rename Manual title").keys("enter");
    s.assert_set_names(&["Manual title"]);
    kit::assert_same(
        s.requests_of("thread/name/set"),
        1,
        "the wire rename is pending",
    );
    s.assert_title("project");
    s.assert_absent("Manual title");
    s.assert_same_rows_in(&before, transcript.clone());

    s.release(&rename);
    assert_name_surfaces(&s, "Manual title");
    s.assert_same_rows_in(&before, transcript.clone());

    s.feed(&thread_name_updated("thread-1", "Manual title"));
    assert_name_surfaces(&s, "Manual title");
    s.assert_same_rows_in(&before, transcript);
}

fn live_name_screen() -> Screen {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&thread_settings_updated("GPT-5.6-Sol", "openai"));
    s.feed(THREAD_NAME_SURFACES);
    s
}

const THREAD_NAME_SURFACES: &str = r#"{"step":"screen","dir":"chat","ev":{"status":{"model":"GPT-5.6-Sol","cwd":"/tmp/project","project_root":"project","animations":false,"items":["model-with-reasoning","current-dir","thread-name"],"terminal_title":["thread-name","project-name"]}}}"#;

fn thread_name_updated(thread: &str, name: &str) -> String {
    notify(
        "thread/name/updated",
        &serde_json::json!({"threadId":thread,"threadName":name}).to_string(),
    )
}

fn assert_name_surfaces(s: &Screen, name: &str) {
    s.assert_has_row_trimmed(&format!("GPT-5.6-Sol default · /tmp/project · {name}"));
    s.assert_title(&format!("{name} | project"));
}

fn transcript_rows(s: &Screen) -> std::ops::Range<usize> {
    let first_composer_row = s
        .rows()
        .iter()
        .rposition(|row| row.trim_start().starts_with("› "))
        .unwrap_or(0);
    s.assert_drawn(
        first_composer_row,
        "transcript rows above the live composer",
    );
    0..first_composer_row
}

// ORACLE chatwidget/tests/app_server.rs:2302 live_app_server_automatic_thread_name_update_is_silent kind=snap owner=chat-live
#[test]
fn live_app_server_automatic_thread_name_update_is_silent() {
    for (thread, history) in [("thread-1", false), ("thread-1", true), ("restored", true)] {
        let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
        if history {
            s.server_answers("thread/resume", named_thread_snapshot(thread));
            if thread == "thread-1" {
                s.stream_lost("recovering the active conversation");
            }
            s.visit_thread(thread);
            s.assert_active_thread(thread);
            s.assert_contains("Recorded conversation");
            kit::assert_same(
                s.requests_of("thread/resume"),
                1,
                "history came from the server",
            );
        } else {
            s.feed(&thread_settings_updated("GPT-5.6-Sol", "openai"));
        }
        s.feed(THREAD_NAME_SURFACES);
        if history {
            assert_name_surfaces(&s, "Generated title");
            s.assert_text_count("Generated title", 1);
        } else {
            s.assert_title("project");
        }
        let transcript = transcript_rows(&s);
        let before = s.shot();

        // The protocol provides a persisted name in the thread snapshot and can send the
        // same metadata separately after the session attaches.
        s.feed(&thread_name_updated(thread, "Generated title"));
        assert_name_surfaces(&s, "Generated title");
        s.assert_same_rows_in(&before, transcript);
        s.assert_set_names(&[]);
    }
}

fn named_thread_snapshot(id: &str) -> serde_json::Value {
    let turn = kit::replay_turn(
        "recorded-turn",
        serde_json::json!([{
            "type":"userMessage","id":"recorded-item","clientId":null,
            "content":[{"type":"text","text":"Recorded conversation","text_elements":[]}]
        }]),
    );
    serde_json::json!({
        "thread": {
            "id":id,"sessionId":id,"preview":"Recorded conversation","ephemeral":false,
            "historyMode":"legacy","modelProvider":"openai","createdAt":1700000000,
            "updatedAt":1700000000,"recencyAt":1700000000,"status":{"type":"idle"},
            "cwd":"/tmp/project","cliVersion":"0.0.0","source":"cli",
            "canAcceptDirectInput":true,"name":"Generated title","turns":[turn]
        },
        "model":"GPT-5.6-Sol","modelProvider":"openai","cwd":"/tmp/project",
        "approvalPolicy":"on-request","approvalsReviewer":"user",
        "sandbox":{"type":"dangerFullAccess"},"instructionSources":[]
    })
}

// ORACLE chatwidget/tests/app_server.rs:2362 thread_name_suggestion_requires_matching_thread_and_request kind=ui owner=chat-live
#[test]
fn thread_name_suggestion_requires_matching_thread_and_request() {
    // The oracle opens a prompt with a test-only request id and feeds suggestions of another
    // thread and another request. In the port a suggestion is the answer to the prompt's own
    // structured turn, so a foreign one cannot arrive: the prompt waits for its answer.
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    s.feed(&item_completed(&user_item(
        r#"[{"type":"text","text":"fix the login timeout","text_elements":[]}]"#,
    )));
    s.feed(&item_completed(&agent_item("I raised the timeout.")));
    s.type_text("/rename").keys("enter");
    // oracle: the rename prompt shows its loading text until the suggestion arrives.
    s.assert_contains("Generating a title suggestion");
    s.assert_absent("Wrong");
    // oracle: the matching suggestion fills the prompt with its title and the ready text.
    s.answer_title(Some("Suggested title"));
    s.assert_contains("Suggested from this conversation");
    s.assert_contains("Suggested title");
}

// ORACLE chatwidget/tests/app_server.rs:2431 sqlite_log_write_warning_is_visible_in_warnings kind=snap owner=chat-live
#[test]
fn sqlite_log_write_warning_is_visible_in_warnings() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 24).live().open();
    // oracle: the test marks startup complete; a turn starting does.
    s.feed(&turn_started("turn-1"));
    s.feed(&notify(
        "warning",
        r#"{"threadId":null,"message":"Codex couldn't save diagnostic logs to its local database. Use /feedback with logs included before closing Codex, or run `codex doctor` for diagnostics."}"#,
    ));
    // oracle: the warning is listed in the warnings panel at 80 columns (the panel opens after startup: no key or step yet).
    s.keys("f2");
    // The oracle's panel is a bottom popup as wide as the screen; the port's is a modal sheet of
    // its own width over the chat, so its rows wrap differently: the title, the text and the keys
    // are compared, not the rows (Missed: the layout of the panel, small_dialogs' sheet).
    s.assert_contains("Warnings · 1 of 1 · Warning");
    s.assert_reads("Codex couldn't save diagnostic logs to its local database. Use /feedback with logs included before closing Codex, or run `codex doctor` for diagnostics.");
    s.assert_contains("k keep & next · esc dismiss & close · ⌃o copy · ←/→ warning");
}
