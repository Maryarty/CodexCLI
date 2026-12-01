//! Shard `pager` (S16): the static pager (`pager_overlay.rs`, `StaticOverlay`) is a
//! full-screen sheet of the session transcript's directory
//! (`src/pages/session/transcript/pager.rs`, chunk transcript); the transcript
//! overlay's tests run on the transcript alone (`view_only`: the page shows the details in place,
//! it has no overlay with a title row, a status row and hints); the ones that are about that chrome
//! are n/a with the reason.

use crate::kit::{self, Owner, Screen};

// ---- oracle: pager_overlay.rs (3 screen-level tests here; 1 state tests left to routes-lists)
// ORACLE pager_overlay.rs:578 static_overlay_snapshot_basic kind=snap owner=chat-live snap=static_overlay_snapshot_basic
#[test]
fn static_overlay_snapshot_basic() {
    let s = Screen::build(Owner::ChatLive)
        .size(40, 10)
        .entry("transcript", "pager_basic")
        .open();
    s.assert_snap("static_overlay_snapshot_basic");
}

// ORACLE pager_overlay.rs:591 static_overlay_wraps_long_lines kind=snap owner=chat-live snap=static_overlay_wraps_long_lines
#[test]
fn static_overlay_wraps_long_lines() {
    let s = Screen::build(Owner::ChatLive)
        .size(24, 8)
        .entry("transcript", "pager_wraps_long_lines")
        .open();
    s.assert_snap("static_overlay_wraps_long_lines");
}

// ORACLE pager_overlay.rs:603 pager_view_content_height_counts_renderables kind=ui owner=chat-live
#[test]
fn pager_view_content_height_counts_renderables() {
    kit::na(
        Owner::ChatLive,
        "the sum of the desired heights of ratatui renderables; the pager's text is one rtwk Column, whose height rtwk measures (the 100% and the ~ rows of the snapshots show it)",
    );
}

// ---- oracle: pager_overlay/scrolling_tests.rs (2 screen-level tests here; 0 state tests left to routes-lists)
// ORACLE pager_overlay/scrolling_tests.rs:18 scrolled_static_renderables_match_clipped_buffer_slices kind=ui owner=chat-live
#[test]
fn scrolled_static_renderables_match_clipped_buffer_slices() {
    kit::na(
        Owner::ChatLive,
        "ratatui buffer slicing of scrolled renderables (render_offset_content); rtwk's scroll view clips its child, renderer replaced (ADR-004)",
    );
}

// ORACLE pager_overlay/scrolling_tests.rs:72 fallback_handles_offsets_near_maximum_height kind=ui owner=chat-live
#[test]
fn fallback_handles_offsets_near_maximum_height() {
    kit::na(
        Owner::ChatLive,
        "a ratatui renderable of u16::MAX rows drawn from an offset near it (render_offset_content); rtwk's offsets are i64 and its scroll view lays out what is visible",
    );
}

// ---- oracle: pager_overlay/transcript_tests.rs (19 screen-level tests here; 4 state tests left to routes-lists)
// ORACLE pager_overlay/transcript_tests.rs:32 empty_pending_select_mode_closes_instead_of_retaining_overlay_focus kind=ui owner=chat-live
#[test]
fn empty_pending_select_mode_closes_instead_of_retaining_overlay_focus() {
    // the oracle begins select mode on an overlay of no cells and the next render closes it; here
    // the select chord asks for it on a sheet over a thread with no entries
    let mut s = Screen::build(Owner::ChatLive)
        .size(40, 8)
        .sheet_fixture("sheet_empty")
        .open();
    s.assert_contains("T R A N S C R I P T");
    s.keys("leader [");
    s.assert_absent("T R A N S C R I P T");
    s.assert_contains("debug screens");
}

// ORACLE pager_overlay/transcript_tests.rs:45 select_enter_closes_and_remapped_action_marks_in_the_inline_overlay kind=ui owner=chat-live
#[test]
fn select_enter_closes_and_remapped_action_marks_in_the_inline_overlay() {
    fn reader(keymap: &'static [(&'static str, &'static str)]) -> Screen {
        Screen::build(Owner::ChatLive)
            .size(40, 8)
            .keymap(keymap)
            .fixture("sheet_copy_me")
            .view_only()
            .open()
    }
    // `find_transcript` remapped to `v`: select mode, begun, keeps `v` for its mark (the `c` of `copy me`)
    let mut s = reader(&[("global.find_transcript", "v")]);
    s.keys("leader [");
    s.keys("v");
    s.assert_style_in("copy me", 0, "reversed");
    s.assert_style_in("copy me", 1, "!reversed");
    // the same key outside select mode begins Find: the next `v` is its query, and no select mode begins
    let mut s = reader(&[("global.find_transcript", "v")]);
    s.keys("v");
    s.assert_contains("Find:");
    s.keys("v");
    s.assert_contains("Find: v");
    s.assert_absent("v mark");
    // the oracle's last two cases close the overlay (Enter with nothing marked under the pager's own
    // find key remapped to Enter, and Enter on a copied answer): the port has no overlay to close
}

// ORACLE pager_overlay/transcript_tests.rs:113 scrolling_prepend_and_resize_preserve_reading_content kind=ui owner=chat-live
#[test]
fn scrolling_prepend_and_resize_preserve_reading_content() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(40, 12)
        .replay(Vec::new())
        .view_only()
        .open();
    s.history_page(kit::turns_of("line", 0..30), Some("cursor-1"));
    s.keys("home");
    // The reader moves away from the pending jump to the beginning while the page is in flight.
    for _ in 0..30 {
        if s.text().contains("line 12") {
            break;
        }
        s.keys("pageup");
    }
    s.assert_contains("line 12");
    let before = s.shot();
    s.history_page(kit::turns_of("older", 0..1), None);
    s.assert_same_rows_in(&before, 0..8);
    s.resize(24, 9);
    s.assert_contains("line 12");
    s.assert_absent("line 29");
}

// ORACLE pager_overlay/transcript_tests.rs:168 activity_hint_uses_the_configured_pager_jump_binding kind=snap owner=chat-live
#[test]
fn activity_hint_uses_the_configured_pager_jump_binding() {
    for (bindings, hint, key) in [
        (&[][..], Some("end latest"), "end"),
        (&[("pager.jump_bottom", "f8")][..], Some("f8 latest"), "f8"),
        (&[("pager.jump_bottom", "")][..], None, "end"),
    ] {
        let mut s = Screen::build(Owner::ChatLive)
            .size(64, 12)
            .keymap(bindings)
            .script(include_str!("fixtures/transcript_view_5/rows40.jsonl"))
            .view_overlay()
            .open();
        s.keys("pageup pageup");
        s.live_tail("new output");
        s.assert_contains("New activity");
        s.assert_absent("new output");
        if let Some(hint) = hint {
            s.assert_contains(&format!("New activity · {hint}"));
            s.keys(key);
            s.assert_contains("new output");
            s.assert_absent("New activity");
        } else {
            s.assert_absent("latest");
            s.keys(key);
            s.assert_contains("New activity");
            s.assert_absent("new output");
        }
    }
}

// ORACLE pager_overlay/transcript_tests.rs:215 pager_bindings_use_rendered_page_height_and_keep_control_f_navigation kind=ui owner=chat-live
#[test]
fn pager_bindings_use_rendered_page_height_and_keep_control_f_navigation() {
    // 40x11 over forty rows: Ctrl+F is a page forward, PageUp a page back by
    // the same rendered page height, so the pair restores the screen
    let mut s = Screen::build(Owner::ChatLive)
        .size(40, 11)
        .fixture("sheet_basic")
        .view_only()
        .open();
    s.keys("home pagedown");
    let initial = s.shot();
    s.keys("ctrl+f");
    s.assert_rows_differ(&initial);
    s.keys("pageup");
    s.assert_same_rows(&initial);
}

// ORACLE pager_overlay/transcript_tests.rs:248 focus_loss_stops_edge_drag_and_preserves_selection_after_focus_returns kind=snap owner=chat-live
#[test]
fn focus_loss_stops_edge_drag_and_preserves_selection_after_focus_returns() {
    kit::pending(
        Owner::ChatLive,
        "Needs: G-new-sel-edge-zone / G-new-sel-focus: the inset bottom row leaves the timer inactive here. A native probe past that edge confirms CSI O leaves a running selection drag active",
    );
    let mut s = Screen::build(Owner::ChatLive)
        .size(40, 12)
        .script(include_str!("fixtures/transcript_view_5/rows40.jsonl"))
        .view_only()
        .open();
    s.keys("ctrl+home");
    let from = u16::try_from(s.row_of("row 01")).unwrap();
    s.mouse_down(2, from);
    s.mouse_drag(7, 7);
    s.wait(50);
    // The oracle ticks on the last viewport row and selects row 07 before blur.
    s.assert_text_style("row 01", "reversed");
    s.assert_text_style("row 07", "reversed");
    let selected = s.shot();
    s.focus_out();
    s.wait(500);
    s.focus_in();
    s.wait(500);
    s.assert_same_rows(&selected);
    s.assert_text_style("row 01", "reversed");
    s.assert_text_style("row 07", "reversed");
}

// ORACLE pager_overlay/transcript_tests.rs:354 opening_find_retains_the_selected_mutable_revision kind=ui owner=chat-live
#[test]
fn opening_find_retains_the_selected_mutable_revision() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(60, 12)
        .live()
        .view_only()
        .open();
    s.feed(r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"t","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}
{"step":"notify","message":{"method":"item/started","params":{"threadId":"thread-1","turnId":"t","startedAtMs":0,"item":{"type":"dynamicToolCall","id":"tool","namespace":null,"tool":"inspect","arguments":{},"status":"inProgress","contentItems":null,"success":null,"durationMs":null}}}}
"#);
    s.assert_contains("Calling inspect");
    s.keys("leader [");
    s.assert_contains("v mark");
    let before = s.shot();
    s.feed(r#"{"step":"notify","message":{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"t","rootTurnId":null,"items":[],"itemsView":"summary","status":"interrupted","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#);
    s.keys("f3");
    s.assert_contains("Find:");
    s.assert_find_query("");
    s.keys("esc");
    s.assert_same_rows_in(&before, 0..9);
    s.assert_contains("Calling inspect");
}

// ORACLE pager_overlay/transcript_tests.rs:438 jump_top_holds_the_visible_page_until_all_history_arrives kind=snap owner=chat-live
#[test]
fn jump_top_holds_the_visible_page_until_all_history_arrives() {
    // the oracle's one cell of eight lines is eight one-row turns here: the sheet's rows are the
    // transcript's, so the rows of the first page say what the sheet holds
    let mut s = Screen::build(Owner::ChatLive)
        .size(27, 8)
        .replay(Vec::new())
        .view_status()
        .open();
    s.history_page(kit::turns_of("line", 0..8), Some("cursor-1"));
    let initial = s.shot();
    // Home asks for the older page and holds the rows in view
    s.keys("home");
    s.assert_contains("↑ Loading…");
    s.assert_same_rows_in(&initial, 0..4);
    // the earlier page arrives; Home asks for the next and the rows are still the first page's
    s.history_page(kit::turns_of("earlier", 0..3), Some("cursor-2"));
    s.keys("home");
    s.assert_contains("↑ Loading…");
    s.assert_same_rows_in(&initial, 0..4);
    // the oldest page is the last: the beginning is the first entry of the thread (the session's
    // heading, where the oracle's cells have none) and nothing is loading
    s.history_page(kit::turns_of("oldest", 0..3), None);
    s.assert_contains(">_ OpenAI Codex");
    s.assert_absent("Loading");
    s.assert_contains("end latest");
    let complete = s.shot();
    s.keys("end home");
    s.assert_same_rows(&complete);
}

// ORACLE pager_overlay/transcript_tests.rs:505 highlighting_reveals_prompt_body_when_only_padding_is_visible kind=ui owner=chat-live
#[test]
fn highlighting_reveals_prompt_body_when_only_padding_is_visible() {
    // 120x10: the chat keeps four rows for the transcript, which at its end
    // shows the answer and only the prompt's bottom padding
    let mut s = Screen::build(Owner::ChatLive)
        .size(120, 10)
        .fixture("sheet_reveal")
        .open();
    s.assert_absent("first prompt");
    // the second Esc marks a prompt (the oracle's `set_highlight_cell(Some(0))`)
    s.keys("esc esc");
    s.assert_contains("first prompt");
    // exactly the body is reversed: not the `›` before it, no other cell
    let rows = s.rows();
    let (row, column) = rows
        .iter()
        .enumerate()
        .find_map(|(row, text)| text.find("first prompt").map(|at| (row, at)))
        .expect("the prompt is on the screen");
    let column = rows[row][..column].chars().count();
    for (y, text) in rows.iter().enumerate() {
        for x in 0..text.chars().count() {
            let body = y == row && (column..column + "first prompt".len()).contains(&x);
            s.assert_style(x, y, if body { "reversed" } else { "!reversed" });
        }
    }
}

// ORACLE pager_overlay/transcript_tests.rs:540 transcript_overlay_snapshots_paginated_history_states kind=snap owner=chat-live snap=codex_tui__pager_overlay__transcript_tests__transcript_overlay_paginated_history_states
#[test]
fn transcript_overlay_snapshots_paginated_history_states() {
    // the oracle's one cell `recent transcript` is row 1; the thread's own rows (a separator and
    // answers) stand in rows 1 to 5 and are not compared: the chrome around them is
    let snap =
        "codex_tui__pager_overlay__transcript_tests__transcript_overlay_paginated_history_states";
    let rows = [1, 2, 3, 4, 5];
    let mut s = Screen::build(Owner::ChatLive)
        .size(72, 10)
        .replay(Vec::new())
        .view_overlay()
        .open();
    s.wait_for("T R A N S C R I P T");
    s.history_page(kit::turns_of("recent", 0..8), Some("cursor-1"));
    s.assert_snap_frame_except(snap, "partial", &rows);
    // Home asks for the page and the reader goes back to the end: the page is on its way
    s.keys("home end");
    s.assert_snap_frame_except(snap, "loading", &rows);
    s.history_failed("the server is gone");
    s.assert_snap_frame_except(snap, "failed", &rows);
    s.keys("home end");
    s.history_page(kit::turns_of("older", 0..1), None);
    s.assert_snap_frame_except(snap, "complete", &rows);
}

// ORACLE pager_overlay/transcript_tests.rs:565 transcript_overlay_preserves_semantic_web_links kind=ui owner=chat-live
#[test]
fn transcript_overlay_preserves_semantic_web_links() {
    let s = Screen::build(Owner::ChatLive)
        .size(24, 10)
        .fixture("sheet_link")
        .view_only()
        .open();
    // the link wraps over rows: every cell of the first piece links to the whole target
    s.assert_link(
        "https://example.com/",
        "https://example.com/a/very/long/path",
    );
}

// ORACLE pager_overlay/transcript_tests.rs:586 transcript_overlay_preserves_live_tail_when_prepending_history kind=ui owner=chat-live
#[test]
fn transcript_overlay_preserves_live_tail_when_prepending_history() {
    kit::na(
        Owner::ChatLive,
        "the overlay keeps its own copy of the cells and syncs the active cell into it (`sync_live_tail`, `prepend`); the sheet reads the thread's one transcript (ADR-003), so there is no copy and no tail to keep in step",
    );
}

// ORACLE pager_overlay/transcript_tests.rs:616 transcript_overlay_absorbs_older_tail_into_live_without_duplicate_cells kind=ui owner=chat-live
#[test]
fn transcript_overlay_absorbs_older_tail_into_live_without_duplicate_cells() {
    kit::na(
        Owner::ChatLive,
        "`absorb_tail_into_live` repairs the overlay's own cell copy after a hydrated revision; the sheet reads the thread's one transcript (ADR-003), so no cell can be there twice",
    );
}

// ORACLE pager_overlay/transcript_tests.rs:659 transcript_overlay_live_tail_preserves_semantic_web_links kind=ui owner=chat-live
#[test]
fn transcript_overlay_live_tail_preserves_semantic_web_links() {
    kit::na(
        Owner::ChatLive,
        "the live tail is a synced copy of the active cell (`sync_live_tail`); the sheet renders the same item in place, and the link of a streamed or finished answer is the one test transcript_overlay_preserves_semantic_web_links",
    );
}

// ORACLE pager_overlay/transcript_tests.rs:715 transcript_overlay_history_rebuild_preserves_only_the_live_tail kind=snap owner=chat-live snap=codex_tui__pager_overlay__transcript_tests__transcript_overlay_completed_stream
#[test]
fn transcript_overlay_history_rebuild_preserves_only_the_live_tail() {
    kit::na(
        Owner::ChatLive,
        "`replace_cells`/`consolidate_cells` rebuild the overlay's own cell copy and must keep only the live tail; the sheet reads the thread's one transcript (ADR-003), a rebuild is the model's `apply`",
    );
}

// ORACLE pager_overlay/transcript_tests.rs:796 transcript_overlay_consolidation_remaps_highlight_after_range kind=ui owner=chat-live
#[test]
fn transcript_overlay_consolidation_remaps_highlight_after_range() {
    kit::na(
        Owner::ChatLive,
        "the oracle's highlight is a cell index that regrouping shifts; the sheet marks the nth prompt of the thread's transcript (`nth_user`), which consolidation of cells cannot move",
    );
}

// ORACLE pager_overlay/transcript_tests.rs:838 completing_agent_and_plan_streams_preserves_reading_in_later_fragments kind=ui owner=chat-live
#[test]
fn completing_agent_and_plan_streams_preserves_reading_in_later_fragments() {
    for (kind, method) in [
        ("agentMessage", "item/agentMessage/delta"),
        ("plan", "item/plan/delta"),
    ] {
        let mut s = Screen::build(Owner::ChatLive)
            .size(40, 9)
            .live()
            .view_only()
            .open();
        s.feed(r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"t","items":[],"itemsView":"full","status":"inProgress"}}}}"#);
        let mut source = String::new();
        for index in 0..12 {
            let delta = format!(
                "Passage {index:02} alpha   beta   gamma   delta   epsilon   zeta   theta.\n\n"
            );
            s.feed(
                &serde_json::json!({"step": "notify", "message": {"method": method, "params": {
                    "threadId": "thread-1", "turnId": "t", "itemId": "prose", "delta": delta,
                }}})
                .to_string(),
            );
            source.push_str(&delta);
        }
        s.keys("pageup pageup");
        s.assert_contains("Passage");
        s.assert_absent("Passage 11");
        let before = s.shot();
        s.feed(&serde_json::json!({"step": "notify", "message": {"method": "item/completed", "params": {
            "threadId": "thread-1", "turnId": "t", "completedAtMs": 0,
            "item": {"type": kind, "id": "prose", "text": source,
                "phase": null, "memoryCitation": null, "moderation": null,
                "delivery": null, "questions": null},
        }}}).to_string());
        s.assert_same_rows_in(&before, 0..5);
    }
}

// ORACLE pager_overlay/transcript_tests.rs:928 navigation_supersedes_home_before_and_after_the_first_draw kind=ui owner=chat-live
#[test]
fn navigation_supersedes_home_before_and_after_the_first_draw() {
    // a reader who pressed Home and then a navigation key, once the page arrived, sees what a
    // reader who pressed only the navigation key sees (the oracle's `expected` and `actual`)
    for key in [
        "up", "down", "pageup", "pagedown", "ctrl+u", "ctrl+d", "end",
    ] {
        let open = |home: bool| {
            let mut s = Screen::build(Owner::ChatLive)
                .size(40, 10)
                .replay(Vec::new())
                .view_only()
                .open();
            s.history_page(kit::turns_of("line", 0..30), Some("cursor-1"));
            if home {
                s.keys("home");
            }
            s.keys(key);
            s
        };
        let expected = open(false);
        let mut actual = open(true);
        // Home asked for the page; the later key won
        actual.history_page(kit::turns_of("received older history", 0..1), None);
        actual.assert_same_rows_in(&expected.shot(), 0..6);
    }
}

// ORACLE pager_overlay/transcript_tests.rs:995 thread_links_return_navigation_to_the_overlay_owner kind=ui owner=routes-lists
#[test]
fn thread_links_return_navigation_to_the_overlay_owner() {
    const TARGET: &str = "11111111-2222-3333-4444-555555555555";
    const SCRIPT: &str = concat!(
        r#"{"step":"seed","seed":"session","thread":"thread-1"}"#,
        "\n",
        r#"{"step":"entry","kind":"agent","text":"[other thread](codex://threads/11111111-2222-3333-4444-555555555555)"}"#,
    );
    let mut s = Screen::build(Owner::ChatLive)
        .size(90, 12)
        .script(SCRIPT)
        .view_only()
        .open();
    let row = u16::try_from(s.row_of("other thread")).expect("thread link row");
    let line = &s.rows()[usize::from(row)];
    let byte = line.find("other thread").expect("thread link col");
    let col = u16::try_from(line[..byte].chars().count()).expect("thread link col u16");
    s.show_task_list(&[TARGET]);
    s.server_resumes(TARGET);
    s.click(col + 1, row);
    s.assert_active_thread(TARGET);
    s.assert_opened_urls(&[]);
}
