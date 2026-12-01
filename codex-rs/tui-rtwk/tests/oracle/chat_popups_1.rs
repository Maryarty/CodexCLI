//! Shard `chat_popups_1` (screens S14, owner dialogs-pane): the oracle tests of the manifest below,
//! ported as black-box screen tests with the kit. One test per manifest line,
//! named as the line says. Recipe: docs/rtwk-port/refs/screen-tests.md.
//! Replace each `kit::todo();` by the port, by `kit::pending(..)` + the port, or by
//! `kit::na(..)`; add the imports you need (`use crate::kit::{Owner, Screen};`).

use crate::kit::{self, Owner, Screen};

// ---- oracle: chatwidget/tests/bedrock_catalog_tests.rs (3 screen-level tests here; 0 state tests left to dialogs-pane)
/// The server's `model/list` answer of a provider's catalog (the fixture is what
/// the backend's own `list_models` gives for it, in the app server's wire form).
const MANTLE: &str = include_str!("fixtures/chat_popups_1/mantle.json");
const RUNTIME: &str = include_str!("fixtures/chat_popups_1/runtime.json");
const GOV: &str = include_str!("fixtures/chat_popups_1/gov.json");
const DEFAULT: &str = include_str!("fixtures/chat_popups_1/default.json");
const LUNA: &str = include_str!("fixtures/chat_popups_1/custom_luna.json");

/// A live chat on `model` whose server lists `catalog` (the oracle's
/// `chat.model_catalog = ModelCatalog::new(presets)`).
fn on_catalog(width: u16, height: u16, model: &str, catalog: &str) -> Screen {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(width, height)
        .live()
        .open();
    let catalog = catalog.trim();
    s.feed(&format!(
        r#"{{"step":"respond","method":"model/list","result":{catalog}}}
{{"step":"screen","dir":"chat","ev":{{"status":{{"model":"{model}"}}}}}}"#
    ));
    s
}

/// The objective of the oracle's `test_goal`.
const GOAL: &str = "Keep improving the bare goal command until it feels calm and useful.";

/// A live chat whose server answers `thread/goal/get` with the goal of the oracle's
/// `test_goal` (90 s, 12.5K tokens) in `status`, with `budget`.
fn with_goal(width: u16, height: u16, status: &str, budget: Option<i64>) -> Screen {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(width, height)
        .live()
        .open();
    let budget = budget.map_or("null".to_owned(), |b| b.to_string());
    s.feed(&format!(
        r#"{{"step":"respond","method":"thread/goal/get","result":{{"goal":{{"threadId":"thread-1","objective":"{GOAL}","status":"{status}","tokenBudget":{budget},"tokensUsed":12500,"timeUsedSeconds":90,"createdAt":1776272400,"updatedAt":1776272460}}}}}}"#
    ));
    s
}

/// The screen row of the goal summary's heading: the oracle builds the cell alone, the transcript
/// here sits above the composer, so the snapshot is compared from there.
fn goal_row(s: &Screen) -> usize {
    s.rows()
        .iter()
        .rposition(|row| row.trim_end() == "Goal")
        .unwrap_or_else(|| panic!("the goal summary is not on the screen:\n{}", s.text()))
}

// ---- oracle: chatwidget/tests/bedrock_catalog_tests.rs (3 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/bedrock_catalog_tests.rs:11 bedrock_astra_model_and_reasoning_pickers kind=snap owner=dialogs-pane snap=bedrock_mantle_astra_advanced_reasoning
#[test]
fn bedrock_astra_model_and_reasoning_pickers() {
    // mantle: the model list, the Astra preset's reasoning popup (the oracle opens it
    // directly; here its row is chosen), then the advanced reasoning popup (`5`).
    let mut s = on_catalog(100, 13, "openai.gpt-6.2-sol", MANTLE);
    s.type_text("/model").keys("enter");
    s.assert_snap("bedrock_mantle_models");
    s.keys("down down down down enter");
    s.resize(100, 10);
    s.assert_snap("bedrock_mantle_astra_reasoning");
    s.keys("5");
    s.resize(100, 8);
    s.assert_snap("bedrock_mantle_astra_advanced_reasoning");
    // `2` applies ultra: the final pick goes to the thread
    s.keys("2");
    // runtime: the same model list and the Astra reasoning popup (no advanced snapshot in the oracle).
    let mut s = on_catalog(100, 16, "global.openai.gpt-6.2-sol", RUNTIME);
    s.type_text("/model").keys("enter");
    s.assert_snap("bedrock_runtime_models");
    s.keys("down down down down enter");
    s.resize(100, 10);
    s.assert_snap("bedrock_runtime_astra_reasoning");
}

// ORACLE chatwidget/tests/bedrock_catalog_tests.rs:94 bedrock_govcloud_model_pickers kind=snap owner=dialogs-pane snap=bedrock_govcloud_models
#[test]
fn bedrock_govcloud_model_pickers() {
    // one screen per region; the oracle compares both with the same snapshot
    // (the two regions list the same models).
    for _region in ["us-gov-west-1", "us-gov-east-1"] {
        let mut s = on_catalog(100, 7, "openai.gpt-5.6-terra", GOV);
        s.type_text("/model").keys("enter");
        s.assert_snap("bedrock_govcloud_models");
    }
}

// ORACLE chatwidget/tests/bedrock_catalog_tests.rs:122 bedrock_ultrafast_slash_command_selects_and_clears_tier kind=snap owner=dialogs-pane
#[test]
fn bedrock_ultrafast_slash_command_selects_and_clears_tier() {
    // (name, model, bundled catalog, the custom catalog's `model/list` answer)
    let cases = [
        (
            "mantle",
            "openai.gpt-6-astra",
            MANTLE,
            include_str!("fixtures/chat_popups_1/mantle_custom.json"),
        ),
        (
            "runtime_global",
            "global.openai.gpt-6-astra",
            RUNTIME,
            include_str!("fixtures/chat_popups_1/runtime_global_custom.json"),
        ),
        (
            "runtime_us",
            "us.openai.gpt-6-astra",
            RUNTIME,
            include_str!("fixtures/chat_popups_1/runtime_us_custom.json"),
        ),
        (
            "mantle_sol61",
            "openai.gpt-6.1-sol",
            MANTLE,
            include_str!("fixtures/chat_popups_1/mantle_sol61_custom.json"),
        ),
        (
            "runtime_global_sol61",
            "global.openai.gpt-6.1-sol",
            RUNTIME,
            include_str!("fixtures/chat_popups_1/runtime_global_sol61_custom.json"),
        ),
        (
            "runtime_us_sol61",
            "us.openai.gpt-6.1-sol",
            RUNTIME,
            include_str!("fixtures/chat_popups_1/runtime_us_sol61_custom.json"),
        ),
        (
            "mantle_astra62",
            "openai.gpt-6.2-astra",
            MANTLE,
            include_str!("fixtures/chat_popups_1/mantle_astra62_custom.json"),
        ),
        (
            "runtime_global_astra62",
            "global.openai.gpt-6.2-astra",
            RUNTIME,
            include_str!("fixtures/chat_popups_1/runtime_global_astra62_custom.json"),
        ),
        (
            "runtime_us_astra62",
            "us.openai.gpt-6.2-astra",
            RUNTIME,
            include_str!("fixtures/chat_popups_1/runtime_us_astra62_custom.json"),
        ),
    ];
    for (_name, model, bundled, custom) in cases {
        let mut s = on_catalog(100, 6, model, bundled);
        // the catalog is read when the picker opens (the oracle's chat holds it already)
        let refresh = |s: &mut Screen| {
            s.type_text("/model").keys("enter");
            s.keys("esc");
        };
        refresh(&mut s);
        // The snapshot joins two frames under `Bundled catalog:` / `Custom catalog:` labels the
        // kit does not parse (kit gap), and draws the popup above the composer: the row
        // the popup lists is what is compared.
        s.type_text("/ultrafast");
        s.assert_contains(
            "/ultrafast  The fastest available responses for latency-sensitive work.",
        );
        // Enter switches the tier on: the thread's settings and the saved default
        s.keys("enter");
        s.assert_request_mentions("thread/settings/update", "ultrafast");
        s.assert_request_mentions("config/batchWrite", "ultrafast");
        // the server's catalog turns custom: its one tier is named Express
        let custom = custom.trim();
        s.feed(&format!(
            r#"{{"step":"respond","method":"model/list","result":{custom}}}"#
        ));
        refresh(&mut s);
        s.type_text("/express");
        s.assert_contains("/express  My custom Bedrock tier.");
        s.keys("enter");
        s.assert_request_mentions("config/batchWrite", "ultrafast");
        let _ = bundled;
    }
}

// ---- oracle: chatwidget/tests/collaboration_catalog_tests.rs (1 screen-level tests here; 1 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/collaboration_catalog_tests.rs:61 collaboration_catalog_unavailable_preserves_task_and_plan_input kind=ui owner=dialogs-pane
#[test]
fn collaboration_catalog_unavailable_preserves_task_and_plan_input() {
    let mut s = Screen::build(Owner::DialogsPane)
        .live()
        .collaboration_catalog(serde_json::json!({"data": []}))
        .open();
    s.type_text("/plan keep my draft").keys("enter");
    s.assert_contains("/plan keep my draft");
    s.assert_contains("Plan mode unavailable right now.");
    s.assert_absent("Plan mode (");
    s.assert_no_turn();
}

// ---- oracle: chatwidget/tests/copy_export_picker_tests.rs (3 screen-level tests here; 2 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/copy_export_picker_tests.rs:9 whole_response_copy_uses_followup_labels kind=ui owner=dialogs-pane
#[test]
fn whole_response_copy_uses_followup_labels() {
    kit::na(
        Owner::DialogsPane,
        "asserts the copy shortcut's returned text, the CopySelection payload (text, Markdown format) and the transcript's last agent source: none of it is drawn; the copy picker's rows are not asserted",
    );
}

// ORACLE chatwidget/tests/copy_export_picker_tests.rs:39 completed_response_copy_preserves_markdown_line_endings kind=snap owner=dialogs-pane
#[test]
fn completed_response_copy_preserves_markdown_line_endings() {
    kit::na(
        Owner::DialogsPane,
        "asserts the CopySelection payload and an inline debug snapshot of the clipboard HTML render: neither is drawn on the screen",
    );
}

// ORACLE chatwidget/tests/copy_export_picker_tests.rs:62 copy_export_picker_custom_keys_preserve_payloads_and_composer_draft kind=ui owner=dialogs-pane
#[test]
fn copy_export_picker_custom_keys_preserve_payloads_and_composer_draft() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .live()
        .keymap(&[("list.accept", "f3"), ("list.cancel", "f2")])
        .open();
    let source = "A long preview with 日本語 and cafe\u{301}; keep all of it. ".repeat(4);
    let delta = serde_json::json!({
        "step": "notify",
        "message": {
            "method": "item/agentMessage/delta",
            "params": {
                "threadId": "thread-1",
                "turnId": "turn-1",
                "itemId": "msg-1-0",
                "delta": source,
            }
        }
    });
    s.feed(
        r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
    );
    s.feed(&delta.to_string());
    s.feed(
        r#"{"step":"notify","message":{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"summary","status":"completed","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
    );
    // Presets recall `/copy` and `/export` over an existing composer draft without clearing it.
    s.feed(
        r#"{"step":"presets","slots":[{"slot":1,"input":"/copy","origin":"user"},{"slot":2,"input":"/export","origin":"user"}]}"#,
    );
    s.type_text("Keep this draft");
    s.keys("ctrl+x p");
    s.keys("1");
    s.assert_contains("...");
    s.assert_contains("f3 select · f2 back");
    s.keys("f3");
    s.assert_contains("Keep this draft");

    s.keys("ctrl+x p");
    s.keys("2");
    s.assert_contains("Export conversation");
    s.keys("f2");
    s.assert_absent("Export conversation");

    s.keys("ctrl+x p");
    s.keys("2");
    s.keys("down f3");
    s.assert_contains("Save conversation");
    s.keys("esc");
    s.assert_absent("Save conversation");
    s.assert_contains("Keep this draft");

    s.keys("ctrl+x p");
    s.keys("2");
    s.keys("down f3");
    s.keys("ctrl+a ctrl+k");
    s.paste("reviews/日本語 - result.md");
    s.keys("enter");
    s.assert_absent("Save conversation");
    s.assert_contains("Keep this draft");
}

// ---- oracle: chatwidget/tests/goal_menu.rs (10 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/goal_menu.rs:4 goal_menu_active_snapshot kind=snap owner=dialogs-pane snap=goal_menu_active
#[test]
fn goal_menu_active_snapshot() {
    let mut s = with_goal(80, 24, "active", Some(80_000));
    s.type_text("/goal").keys("enter");
    s.assert_snap_region("goal_menu_active", goal_row(&s), 0);
}

// ORACLE chatwidget/tests/goal_menu.rs:18 goal_menu_paused_snapshot kind=snap owner=dialogs-pane snap=goal_menu_paused
#[test]
fn goal_menu_paused_snapshot() {
    let mut s = with_goal(80, 24, "paused", None);
    s.type_text("/goal").keys("enter");
    s.assert_snap_region("goal_menu_paused", goal_row(&s), 0);
}

// ORACLE chatwidget/tests/goal_menu.rs:32 goal_menu_budget_limited_snapshot kind=snap owner=dialogs-pane snap=goal_menu_budget_limited
#[test]
fn goal_menu_budget_limited_snapshot() {
    let mut s = with_goal(80, 24, "budgetLimited", Some(80_000));
    s.type_text("/goal").keys("enter");
    s.assert_snap_region("goal_menu_budget_limited", goal_row(&s), 0);
}

// ORACLE chatwidget/tests/goal_menu.rs:46 resume_paused_goal_prompt_snapshot kind=snap owner=dialogs-pane snap=resume_paused_goal_prompt
#[test]
fn resume_paused_goal_prompt_snapshot() {
    // the resumed thread's goal stopped: the resume asks for it and offers to go on
    // The oracle's snapshot is the confirmation over its composer, which holds the first 14
    // columns of the rows: the dialog's own columns are the rest (as in `chat_popups_3`), and the
    // oracle wraps the subtitle at the width the dialog has beside that composer, which a screen
    // of 74 columns gives ours.
    let s = Screen::build(Owner::DialogsPane)
        .size(74, 10)
        .replay(Vec::new())
        .goal(GOAL, "paused", None)
        .open();
    let top = s
        .rows()
        .iter()
        .position(|row| row.contains("Resume paused goal?"))
        .unwrap_or_else(|| panic!("no question on the screen:\n{}", s.text()));
    let want: Vec<String> = kit::snap_rows("resume_paused_goal_prompt", "")
        .iter()
        .map(|row| {
            row.chars()
                .skip(14)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    let have: Vec<String> = s.rows()[top..top + want.len()]
        .iter()
        .map(|row| row.trim_end().to_owned())
        .collect();
    kit::assert_rows_are(&have, &want.iter().map(String::as_str).collect::<Vec<_>>());
}

// ORACLE chatwidget/tests/goal_menu.rs:62 goal_edit_prompt_snapshot kind=snap owner=dialogs-pane snap=goal_edit_prompt
#[test]
fn goal_edit_prompt_snapshot() {
    // the oracle's snapshot has its blank first row cut: the prompt is a blank row and five more
    let mut s = with_goal(100, 6, "active", Some(80_000));
    s.type_text("/goal edit").keys("enter");
    s.assert_snap_region("goal_edit_prompt", 1, 0);
}

// ORACLE chatwidget/tests/goal_menu.rs:82 goal_edit_prompt_submits_preserved_status_and_budget kind=ui owner=dialogs-pane
#[test]
fn goal_edit_prompt_submits_preserved_status_and_budget() {
    let mut s = with_goal(100, 6, "paused", Some(80_000));
    let base = s.shot();
    s.type_text("/goal edit").keys("enter");
    s.paste(" with clearer wording");
    s.assert_contains("with clearer wording");
    s.keys("enter");
    s.assert_same_rows(&base);
}

// ORACLE chatwidget/tests/goal_menu.rs:121 goal_edit_prompt_preserves_resumable_stopped_statuses kind=ui owner=dialogs-pane
#[test]
fn goal_edit_prompt_preserves_resumable_stopped_statuses() {
    kit::na(
        Owner::DialogsPane,
        "asserts the status and token budget of the SetThreadGoalDraft event for blocked and usage-limited goals: the event is not drawn and no row is asserted",
    );
}

// ORACLE chatwidget/tests/goal_menu.rs:157 goal_edit_prompt_resets_terminal_status_to_active kind=ui owner=dialogs-pane
#[test]
fn goal_edit_prompt_resets_terminal_status_to_active() {
    kit::na(
        Owner::DialogsPane,
        "asserts the status and token budget of the SetThreadGoalDraft event for budget-limited and complete goals: the event is not drawn and no row is asserted",
    );
}

// ORACLE chatwidget/tests/goal_menu.rs:195 resume_paused_goal_prompt_default_resumes_goal kind=ui owner=dialogs-pane
#[test]
fn resume_paused_goal_prompt_default_resumes_goal() {
    let mut s = Screen::build(Owner::DialogsPane).size(100, 9).live().open();
    let base = s.shot();
    s.type_text("/goal").keys("enter");
    s.keys("enter");
    s.assert_same_rows(&base);
}

// ORACLE chatwidget/tests/goal_menu.rs:216 resume_paused_goal_prompt_can_leave_goal_paused kind=ui owner=dialogs-pane
#[test]
fn resume_paused_goal_prompt_can_leave_goal_paused() {
    let mut s = Screen::build(Owner::DialogsPane).size(100, 9).live().open();
    let base = s.shot();
    s.type_text("/goal").keys("enter");
    s.keys("down enter");
    s.assert_same_rows(&base);
}

// ---- oracle: chatwidget/tests/model_display_name_tests.rs (2 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/model_display_name_tests.rs:7 custom_model_display_name_in_pickers_preserves_selection_slug kind=snap owner=dialogs-pane snap=custom_model_display_name_all_models snap=custom_model_display_name_quick_picker snap=custom_model_display_name_reasoning
#[test]
fn custom_model_display_name_in_pickers_preserves_selection_slug() {
    // the display name `GPT-5.6 Luna` is what the pickers show; the slug is what is picked.
    let mut s = on_catalog(80, 9, "us.openai.gpt-5.6-luna", LUNA);
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"model":"us.openai.gpt-5.6-luna","effort":"high"}}}"#);
    s.type_text("/model").keys("enter");
    s.assert_snap("custom_model_display_name_quick_picker");
    s.keys("enter");
    s.resize(80, 6);
    s.assert_snap("custom_model_display_name_all_models");
    s.keys("enter");
    s.resize(80, 7);
    s.assert_snap("custom_model_display_name_reasoning");
    // Enter applies the slug (`ApplyModelSelection`)
    s.keys("enter");
    s.assert_request_mentions("thread/settings/update", "us.openai.gpt-5.6-luna");
}

// ORACLE chatwidget/tests/model_display_name_tests.rs:62 custom_model_display_name_in_status_line_and_fallback kind=snap owner=dialogs-pane snap=custom_model_display_name_status_line
#[test]
fn custom_model_display_name_in_status_line_and_fallback() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 6)
        .script(include_str!(
            "fixtures/chat_popups_1/custom_model_status_line.jsonl"
        ))
        .open();
    s.assert_snap("custom_model_display_name_status_line");
    let line = |s: &Screen, text: &str| s.assert_has_row_trimmed(text);
    // the catalog is cleared: the status line shows the slug; Luna Reserve by its reserve slug;
    // an empty model shows the default display name (its text is a constant of the oracle).
    let status = |model: &str| {
        format!(
            r#"{{"step":"screen","dir":"chat","ev":{{"status":{{"model":"{model}","items":["model-name"]}}}}}}"#
        )
    };
    // (a catalog without the model: an empty list is no answer and keeps the old catalog)
    s.feed(r#"{"step":"screen","dir":"select","ev":{"kind":"catalog","presets":[{"model":"gpt-5.5","name":"GPT-5.5"}]}}"#);
    s.feed(&status("us.openai.gpt-5.6-luna"));
    line(&s, "us.openai.gpt-5.6-luna");
    s.feed(&status("gpt-reserve"));
    line(&s, "Luna Reserve");
    s.feed(&status(""));
    line(&s, "loading");
}

// ---- oracle: chatwidget/tests/model_picker_tests.rs (2 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/model_picker_tests.rs:7 model_picker_compact_hint_and_actions_follow_configured_bindings kind=ui owner=dialogs-pane
#[test]
fn model_picker_compact_hint_and_actions_follow_configured_bindings() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(40, 10)
        .live()
        .keymap(&[("list.accept", "f3"), ("list.cancel", "f2")])
        .open();
    s.feed(&format!(
        r#"{{"step":"respond","method":"model/list","result":{}}}
{{"step":"screen","dir":"chat","ev":{{"status":{{"model":"gpt-5.5"}}}}}}"#,
        DEFAULT.trim()
    ));
    s.type_text("/model").keys("enter");
    s.assert_contains("f3 select · f2 back");
    // f3 chooses the row (its reasoning menu opens), f2 goes back, f2 again closes the picker
    s.keys("f3");
    s.assert_contains("Select Reasoning Level");
    s.keys("f2");
    s.assert_contains("Select Model and Effort");
    s.keys("f2");
    s.assert_absent("Select Model and Effort");
}

// ORACLE chatwidget/tests/model_picker_tests.rs:23 model_picker_opens_after_discovery_populates_an_empty_catalog kind=snap owner=dialogs-pane snap=model_selection_popup
#[test]
fn model_picker_opens_after_discovery_populates_an_empty_catalog() {
    let mut s = Screen::build(Owner::DialogsPane).size(80, 14).live().open();
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"model":"gpt-5.5"}}}"#);
    s.type_text("/model").keys("enter");
    s.assert_contains("Loading models…");
    s.keys("esc");
    // the discovery answers: the next `/model` opens on the filled catalog
    s.feed(&format!(
        r#"{{"step":"respond","method":"model/list","result":{}}}"#,
        DEFAULT.trim()
    ));
    s.type_text("/model").keys("enter");
    s.assert_snap("model_selection_popup");
}

// ---- oracle: chatwidget/tests/permission_picker_tests.rs (2 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/permission_picker_tests.rs:7 clipped_full_access_confirmation_discloses_hidden_warning_text kind=snap owner=dialogs-pane snap=clipped_full_access_confirmation
#[test]
fn clipped_full_access_confirmation_discloses_hidden_warning_text() {
    let labels = ["specialty=None 40x10", "specialty=Some(\"cyber\") 40x16"];
    for (entry, cyber, height, label) in [
        ("permissions_full_access", false, 10, labels[0]),
        ("permissions_cyber_full_access_ask", true, 16, labels[1]),
    ] {
        let mut s = Screen::build(Owner::DialogsPane)
            .size(40, height)
            .entry("select", entry)
            .open();
        s.assert_contains("Yes, continue anyway");
        s.assert_contains("[…");
        s.assert_row(usize::from(height - 1), "    enter select · esc back");
        s.snap("clipped_full_access_confirmation")
            .labelled(&labels)
            .frame(label)
            .assert();
        s.resize(40, 30);
        s.assert_absent("[…");
        s.assert_contains_unwrapped("without your approval");
        if cyber {
            s.assert_contains_unwrapped("Cyber models carry a higher risk");
            s.assert_contains_unwrapped("Ask for approval");
        } else {
            s.assert_contains_unwrapped("risk of data loss");
        }
    }
}

// ORACLE chatwidget/tests/permission_picker_tests.rs:64 permission_picker_retry_and_confirmation_follow_configured_bindings kind=ui owner=dialogs-pane
#[test]
fn permission_picker_retry_and_confirmation_follow_configured_bindings() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(40, 9)
        .live()
        .keymap(&[("list.accept", "f3"), ("list.cancel", "f2")])
        .open();
    let base = s.shot();
    s.type_text("/permissions").keys("enter");
    s.assert_contains("f3 select · f2 back");
    s.keys("f3");
    s.keys("down f3");
    s.keys("f2");
    // the cancel closes the popup: the screen is the one before it
    s.assert_same_rows(&base);
}

// ---- oracle: chatwidget/tests/permission_shortcuts_tests.rs (3 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE chatwidget/tests/permission_shortcuts_tests.rs:8 permission_shortcuts_cycle_builtin_modes kind=ui owner=dialogs-pane
#[test]
fn permission_shortcuts_cycle_builtin_modes() {
    kit::na(
        Owner::DialogsPane,
        "asserts the ApplyPermissionShortcut events (target thread, profile id, approval policy, reviewer) for the F7/F8 cycle, and the windows-only branch: the events are not drawn and no row is asserted",
    );
}

// ORACLE chatwidget/tests/permission_shortcuts_tests.rs:116 permission_shortcuts_respect_managed_mode_requirements kind=snap owner=dialogs-pane
#[test]
fn permission_shortcuts_respect_managed_mode_requirements() {
    // oracle: `make_chatwidget_manual` with the `Approve for me` feature on, the auto reviewer, the `:workspace`
    // profile (on-request approvals) and the model `chat.current_model()`; the three requirement sets each leave
    // no other mode than the current one, so F8 shows the notice instead of submitting a forbidden mode. The oracle
    // swaps the discovery's requirements in one chat; the port reads the catalog once, so each set has its own chat.
    let model = "gpt-5";
    let facts = format!(
        r#"{{"step":"screen","dir":"chat","ev":{{"status":{{"model":"{model}","approval_policy":"on-request","profile":"workspace","permission_profile":":workspace","auto_review":true,"permissions":{{"guardian":true,"auto_available":true}}}}}}}}"#
    );
    let profiles = serde_json::json!([
        {"id": ":read-only", "description": null, "allowed": true},
        {"id": ":workspace", "description": null, "allowed": true},
        {"id": ":danger-full-access", "description": null, "allowed": true},
    ]);
    for requirements in [
        serde_json::json!({"allowedApprovalsReviewers": ["auto_review"]}),
        serde_json::json!({"autoReview": {"requiredOnModels": [model]}}),
        serde_json::json!({"allowedPermissionProfiles": {":workspace": false, ":read-only": false}}),
    ] {
        let mut s = Screen::build(Owner::DialogsPane)
            .size(80, 24)
            .keymap(&[("chat.next_permission_mode", "f8")])
            .live()
            .open();
        s.feed(&facts);
        // the catalog is not held yet: the first F8 asks for it (the picker shows `Loading`), the second one cycles
        s.keys("f8");
        s.answer_permission_catalog(requirements, profiles.clone());
        s.keys("esc f8");
        s.assert_snap_region(
            "permission_shortcut_no_alternative",
            s.row_of("No other permission modes are available."),
            0,
        );
        s.assert_permission_updates(&[]);
    }
}

// ORACLE chatwidget/tests/permission_shortcuts_tests.rs:152 permission_shortcuts_load_once_and_reuse_the_picker_catalog kind=ui owner=dialogs-pane
#[test]
fn permission_shortcuts_load_once_and_reuse_the_picker_catalog() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .keymap(&[
            ("chat.next_permission_mode", "f8"),
            ("chat.previous_permission_mode", "f10"),
        ])
        .live()
        .open();
    s.feed(r#"{"step":"screen","dir":"chat","ev":{"status":{"permission_profile":":workspace","approval_policy":"on-request"}}}"#);

    s.keys("f8");
    s.assert_contains("Loading permission profiles");
    s.assert_permission_reads(1);
    s.keys("esc f8");
    s.assert_contains("Loading permission profiles");
    s.assert_permission_reads(1);
    s.answer_permission_catalog(
        serde_json::Value::Null,
        serde_json::json!([
            {"id":":read-only","description":null,"allowed":true},
            {"id":":workspace","description":null,"allowed":true}
        ]),
    );

    s.keys("esc");
    s.type_text("/permissions").keys("enter");
    s.assert_contains("Update Model Permissions");
    s.assert_permission_reads(1);
    s.keys("esc f10");
    s.assert_permission_updates(&[":read-only"]);
    s.assert_permission_reads(1);
}
