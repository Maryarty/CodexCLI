//! Shard `cells_4` (screens S11, owner chat-live): the oracle tests of the manifest below,
//! ported as black-box screen tests with the kit. One test per manifest line,
//! named as the line says. Recipe: docs/rtwk-port/refs/screen-tests.md.
//! Replace each `kit::todo();` by the port, by `kit::pending(..)` + the port, or by
//! `kit::na(..)`; add the imports you need (`use crate::kit::{Owner, Screen};`).

use crate::kit::{self, Owner, Screen};

/// The screen row of the `/mcp` cell's first line: the oracle's snapshot is the bare cell, the chat
/// draws the transcript around it.
fn mcp_row(s: &Screen) -> usize {
    s.rows()
        .iter()
        .rposition(|row| row.trim_end() == "/mcp")
        .unwrap_or_else(|| panic!("the /mcp cell is not on the screen:\n{}", s.text()))
}

const URL_LIKE: &str =
    "example.test/api/v1/projects/alpha-team/releases/2026-02-17/builds/1234567890";

// ---- oracle: history_cell/tests.rs (39 screen-level tests here; 3 state tests left to chat-live)
// ORACLE history_cell/tests.rs:1174 mcp_tools_output_from_statuses_renders_status_only_servers kind=snap owner=chat-live snap=mcp_tools_output_from_statuses_renders_status_only_servers
#[test]
fn mcp_tools_output_from_statuses_renders_status_only_servers() {
    // oracle: one server with a tool and no runtime status (an older app server): its auth status words it.
    let mut s = Screen::build(Owner::ChatLive)
        .size(120, 24)
        .live()
        .script(include_str!(
            "fixtures/cells_4/mcp_tools_output_from_statuses_renders_status_only_servers.jsonl"
        ))
        .open();
    s.type_text("/mcp");
    s.keys("enter");
    s.assert_snap_region(
        "mcp_tools_output_from_statuses_renders_status_only_servers",
        mcp_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1211 mcp_tools_output_from_statuses_renders_verbose_inventory kind=snap owner=chat-live snap=mcp_tools_output_from_statuses_renders_verbose_inventory
#[test]
fn mcp_tools_output_from_statuses_renders_verbose_inventory() {
    // oracle: the full inventory of one server: its auth, tool, resource and resource template.
    let mut s = Screen::build(Owner::ChatLive)
        .size(120, 24)
        .live()
        .script(include_str!(
            "fixtures/cells_4/mcp_tools_output_from_statuses_renders_verbose_inventory.jsonl"
        ))
        .open();
    s.type_text("/mcp verbose");
    s.keys("enter");
    s.assert_snap_region(
        "mcp_tools_output_from_statuses_renders_verbose_inventory",
        mcp_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1270 prefixed_wrapped_history_cell_indents_wrapped_lines kind=ui owner=chat-live
#[test]
fn prefixed_wrapped_history_cell_indents_wrapped_lines() {
    // the decision cell of an approved command is the oracle's `PrefixedWrappedHistoryCell`
    let mut s = Screen::build(Owner::ChatLive)
        .size(24, 12)
        .script(include_str!("fixtures/cells_4/approved_wrapped.jsonl"))
        .open();
    s.keys("y");
    s.assert_in_order(&[
        "✔ You approved codex to",
        "  run echo something",
        "  really long to ensure",
        "  wrapping happens this",
        "  time",
    ]);
}

// ORACLE history_cell/tests.rs:1293 prefixed_wrapped_history_cell_does_not_split_url_like_token kind=ui owner=chat-live
#[test]
fn prefixed_wrapped_history_cell_does_not_split_url_like_token() {
    kit::pending(
        Owner::ChatLive,
        "G72: the decision cell wraps the command with `TextWrap::Word`, which breaks the URL-like token after its hyphens (`alpha-` / `team/...`); the oracle's URL-aware wrap keeps the token whole on one row",
    );
    // The oracle renders at width 24 and counts logical lines; the token is 77 columns,
    // so the screen shows it whole on one row only at a width that holds it with the indent.
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 12)
        .script(include_str!("fixtures/cells_4/approved_url.jsonl"))
        .open();
    s.keys("y");
    s.assert_has_row(&format!("  {URL_LIKE}"));
}

// ORACLE history_cell/tests.rs:1309 unified_exec_interaction_details_do_not_split_url_like_stdin_token kind=ui owner=chat-live
#[test]
fn unified_exec_interaction_details_do_not_split_url_like_stdin_token() {
    kit::pending(
        Owner::ChatLive,
        "G-urltoken: the row `  └ <77-char token>` is 81 columns and wraps at a hyphen or a slash (TextWrap::Word); the oracle keeps a URL-like token whole (adaptive_wrap_hyperlink_lines); tests/pages/cells.rs a_url_like_stdin_token_stays_whole is the ignored twin",
    );
    let s = Screen::build(Owner::ChatLive).size(80, 8).live().open();
    s.assert_contains(URL_LIKE);
}

// ORACLE history_cell/tests.rs:1325 prefixed_wrapped_history_cell_height_matches_wrapped_rendering kind=ui owner=chat-live
#[test]
fn prefixed_wrapped_history_cell_height_matches_wrapped_rendering() {
    // The oracle asserts the wrapped height exceeds the logical lines and the first row keeps
    // the prefix; on the screen the command wraps over the rows below the prefix.
    let mut s = Screen::build(Owner::ChatLive)
        .size(24, 12)
        .script(include_str!("fixtures/cells_4/approved_url.jsonl"))
        .open();
    s.keys("y");
    let rows = s.rows();
    let first = rows
        .iter()
        .position(|row| row.starts_with("✔"))
        .unwrap_or_else(|| panic!("no decision cell:\n{}", s.text()));
    // one logical line, wrapped over more rows than that (the decision cell cuts a long command
    // itself, so the oracle's own token is not on the screen)
    let height = rows[first..]
        .iter()
        .take_while(|row| !row.trim().is_empty())
        .count();
    kit::assert_same(
        height > 1,
        true,
        &format!("the wrapped height exceeds the logical line:\n{}", s.text()),
    );
}

// ORACLE history_cell/tests.rs:1362 unified_exec_interaction_details_wrap_long_input kind=ui owner=chat-live
#[test]
fn unified_exec_interaction_details_wrap_long_input() {
    // oracle: the input wraps under its branch and the first row keeps the header (the wrapped
    // height is a value, not drawn; the wrapped rows are tests/pages/cells.rs
    // a_long_stdin_line_wraps_under_its_branch).
    let mut s = Screen::build(Owner::ChatLive)
        .size(24, 24)
        .script(include_str!(
            "fixtures/cells_4/unified_exec_interaction_details_wrap_long_input.jsonl"
        ))
        .open();
    s.keys("ctrl+t");
    s.assert_contains("Interacted with");
}

// ORACLE history_cell/tests.rs:1400 web_search_history_cell_snapshot kind=snap owner=chat-live snap=web_search_history_cell_snapshot
#[test]
fn web_search_history_cell_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(64, 18)
        .script(include_str!(
            "fixtures/cells_4/web_search_history_cell_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region("web_search_history_cell_snapshot", first_cell_row(&s), 0);
}

// ORACLE history_cell/tests.rs:1416 standalone_unix_update_available_history_cell_snapshot kind=snap owner=chat-live snap=standalone_unix_update_available_history_cell_snapshot
#[test]
fn standalone_unix_update_available_history_cell_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(110, 22)
        .live()
        .update_available("9.9.9", Some(kit::Install::StandaloneUnix))
        .open();
    s.assert_snap_region(
        "standalone_unix_update_available_history_cell_snapshot",
        box_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1425 standalone_windows_update_available_history_cell_snapshot kind=snap owner=chat-live snap=standalone_windows_update_available_history_cell_snapshot
#[test]
fn standalone_windows_update_available_history_cell_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(110, 22)
        .live()
        .update_available("9.9.9", Some(kit::Install::StandaloneWindows))
        .open();
    s.assert_snap_region(
        "standalone_windows_update_available_history_cell_snapshot",
        box_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1434 pnpm_update_available_history_cell_snapshot kind=snap owner=chat-live snap=pnpm_update_available_history_cell_snapshot
#[test]
fn pnpm_update_available_history_cell_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(110, 22)
        .live()
        .update_available("9.9.9", Some(kit::Install::Pnpm))
        .open();
    s.assert_snap_region(
        "pnpm_update_available_history_cell_snapshot",
        box_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1443 web_search_history_cell_without_detail_snapshot kind=snap owner=chat-live snap=web_search_history_cell_without_detail_snapshot
#[test]
fn web_search_history_cell_without_detail_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(64, 18)
        .script(include_str!(
            "fixtures/cells_4/web_search_history_cell_without_detail_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "web_search_history_cell_without_detail_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1451 web_search_history_cell_truncates kind=ui owner=chat-live
#[test]
fn web_search_history_cell_truncates() {
    let s = Screen::build(Owner::ChatLive)
        .size(64, 18)
        .script(include_str!(
            "fixtures/cells_4/web_search_history_cell_truncates.jsonl"
        ))
        .open();
    s.assert_has_row("• Searched the web for example search query with several generi…");
}

// ORACLE history_cell/tests.rs:1470 web_search_history_cell_short_query_does_not_wrap kind=ui owner=chat-live
#[test]
fn web_search_history_cell_short_query_does_not_wrap() {
    let s = Screen::build(Owner::ChatLive)
        .size(64, 18)
        .script(include_str!(
            "fixtures/cells_4/web_search_history_cell_short_query_does_not_wrap.jsonl"
        ))
        .open();
    s.assert_has_row("• Searched the web for short query");
}

// ORACLE history_cell/tests.rs:1489 web_search_history_cell_transcript_snapshot kind=snap owner=chat-live snap=web_search_history_cell_transcript_snapshot
#[test]
fn web_search_history_cell_transcript_snapshot() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(64, 22)
        .script(include_str!(
            "fixtures/cells_4/web_search_history_cell_transcript_snapshot.jsonl"
        ))
        .open();
    s.keys("ctrl+t");
    s.assert_snap_region(
        "web_search_history_cell_transcript_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1505 active_mcp_tool_call_snapshot kind=snap owner=chat-live snap=active_mcp_tool_call_snapshot
#[test]
fn active_mcp_tool_call_snapshot() {
    kit::pending(
        kit::Owner::ChatLive,
        "oracle 0.172 changed the test body and the snapshot active_mcp_tool_call_snapshot; the port fails: active_mcp_tool_call_snapshot: ours (right) differs from the oracle (left)",
    );
    let s = Screen::build(Owner::ChatLive)
        .size(80, 18)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/active_mcp_tool_call_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region("active_mcp_tool_call_snapshot", first_cell_row(&s), 0);
}

// ORACLE history_cell/tests.rs:1527 code_mode_tool_call_uses_title_and_preserves_full_transcript kind=snap owner=chat-live
#[test]
fn code_mode_tool_call_uses_title_and_preserves_full_transcript() {
    kit::pending(
        Owner::ChatLive,
        "G-new-wrap-hyphen-indent: the history half (40 columns, the display form) equals the oracle's; the transcript half wraps the long result line with textwrap's four-cell continuation indent and a break after `chunk-` before a digit (`{\"chunk_id\":\"chunk-` / `    1\",\"output\":...`), which rtwk's Text cannot (no hanging indent; UAX 14 allows no break between a hyphen and a digit)",
    );
    // Inline snapshot of the oracle: history at 40 columns, then the transcript at 180.
    // The long output rows are asserted by their fragments.
    let mut s = Screen::build(Owner::ChatLive)
        .size(40, 22)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/code_mode_tool_call_uses_title_and_preserves_full_transcript.jsonl"
        ))
        .open();
    s.assert_has_row("• Inspect Spotify workspace");
    s.assert_has_row("  └ 012345678901234567890123456789012345");
    s.assert_has_row("    678901234567890123456789012345678901");
    s.assert_has_row("    234567890123456789012345678901234567");
    s.assert_has_row("    +1 line (⌃t to view transcript)");
    s.resize(180, 24);
    s.keys("ctrl+t");
    s.assert_has_row("• Called node_repl.js({\"title\":\"Inspect Spotify workspace\",\"code\":\"await tools.exec_command({ cmd: 'git status' })\"})");
    s.assert_has_row("  └ Script completed");
    s.assert_has_row("    Wall time 0.1 seconds");
    s.assert_has_row("    Output:");
    s.assert_has_row("    {\"chunk_id\":\"chunk-");
    s.assert_contains("transcript tail\",\"exit_code\":0}");
}

// ORACLE history_cell/tests.rs:1579 code_mode_tool_call_preserves_failure_details kind=snap owner=chat-live
#[test]
fn code_mode_tool_call_preserves_failure_details() {
    // Inline snapshot of the oracle: history at 80 columns, then the transcript at 120.
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 18)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/code_mode_tool_call_preserves_failure_details.jsonl"
        ))
        .open();
    s.assert_has_row("• Inspect workspace");
    s.assert_has_row("  └ Script failed");
    s.assert_has_row("    Output:");
    s.assert_has_row("    permission denied");
    s.resize(120, 12);
    s.keys("ctrl+t");
    s.assert_has_row("• Called node_repl.js({\"title\":\"Inspect workspace\",\"code\":\"throw Error('denied')\"})");
    s.assert_has_row("  └ Script failed");
    s.assert_has_row("    Output:");
    s.assert_has_row("    permission denied");
}

// ORACLE history_cell/tests.rs:1618 mcp_inventory_loading_snapshot kind=snap owner=chat-live snap=mcp_inventory_loading_snapshot
#[test]
fn mcp_inventory_loading_snapshot() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 6).live().open();
    // the inventory ask stays out: the loading cell is what the transcript shows meanwhile
    let _inventory = s.hold_request("mcpServerStatus/list");
    s.type_text("/mcp");
    s.keys("enter");
    s.assert_snap_region("mcp_inventory_loading_snapshot", first_cell_row(&s), 0);
}

// ORACLE history_cell/tests.rs:1626 mcp_inventory_loading_without_animations_is_stable kind=ui owner=chat-live
#[test]
fn mcp_inventory_loading_without_animations_is_stable() {
    let mut s = Screen::build(Owner::ChatLive).size(80, 6).live().open();
    let _inventory = s.hold_request("mcpServerStatus/list");
    s.type_text("/mcp");
    s.keys("enter");
    s.assert_has_row("• Loading MCP inventory…");
    let first = s.shot();
    s.wait(500);
    s.assert_same_rows(&first);
}

// ORACLE history_cell/tests.rs:1636 thread_recap_loading_without_animations_snapshot kind=snap owner=chat-live
#[test]
fn thread_recap_loading_without_animations_snapshot() {
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 6)
        .script(include_str!("fixtures/cells_4/recap_generating.jsonl"))
        .open();
    s.type_text("/recap");
    s.keys("enter");
    s.assert_has_row("• Generating conversation recap…");
}

// ORACLE history_cell/tests.rs:1644 completed_mcp_tool_call_success_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_success_snapshot
#[test]
fn completed_mcp_tool_call_success_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 18)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_success_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_success_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1675 completed_mcp_tool_call_image_after_text_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_image_after_text_snapshot
#[test]
fn completed_mcp_tool_call_image_after_text_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 20)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_image_after_text_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_image_after_text_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1707 completed_mcp_tool_call_accepts_data_url_image_blocks kind=snap owner=chat-live snap=completed_mcp_tool_call_accepts_data_url_image_blocks
#[test]
fn completed_mcp_tool_call_accepts_data_url_image_blocks() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 20)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_accepts_data_url_image_blocks.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_accepts_data_url_image_blocks",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1737 completed_mcp_tool_call_multiple_image_blocks_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_multiple_image_blocks_snapshot
#[test]
fn completed_mcp_tool_call_multiple_image_blocks_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 20)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_multiple_image_blocks_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_multiple_image_blocks_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1766 completed_mcp_tool_call_error_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_error_snapshot
#[test]
fn completed_mcp_tool_call_error_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 18)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_error_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_error_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1790 completed_mcp_tool_call_multiple_outputs_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_multiple_outputs_snapshot
#[test]
fn completed_mcp_tool_call_multiple_outputs_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(48, 22)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_multiple_outputs_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_multiple_outputs_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1831 completed_mcp_tool_call_wrapped_outputs_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_wrapped_outputs_snapshot
#[test]
fn completed_mcp_tool_call_wrapped_outputs_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(40, 26)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_wrapped_outputs_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_wrapped_outputs_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1864 completed_mcp_tool_call_multiple_outputs_inline_snapshot kind=snap owner=chat-live snap=completed_mcp_tool_call_multiple_outputs_inline_snapshot
#[test]
fn completed_mcp_tool_call_multiple_outputs_inline_snapshot() {
    let s = Screen::build(Owner::ChatLive)
        .size(120, 20)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/completed_mcp_tool_call_multiple_outputs_inline_snapshot.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "completed_mcp_tool_call_multiple_outputs_inline_snapshot",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:1898 session_header_clamps_to_narrow_width kind=snap owner=chat-live snap=session_header_clamps_to_narrow_width
#[test]
fn session_header_clamps_to_narrow_width() {
    let s = Screen::build(Owner::ChatLive)
        .size(44, 12)
        .script(include_str!(
            "fixtures/cells_4/session_header_clamps_to_narrow_width.jsonl"
        ))
        .open();
    s.assert_snap_region("session_header_clamps_to_narrow_width", 0, 0);
}

// ORACLE history_cell/tests.rs:1920 session_header_indicates_yolo_mode kind=snap owner=chat-live snap=session_header_indicates_yolo_mode
#[test]
fn session_header_indicates_yolo_mode() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 12)
        .script(include_str!(
            "fixtures/cells_4/session_header_indicates_yolo_mode.jsonl"
        ))
        .open();
    s.assert_snap_region("session_header_indicates_yolo_mode", 0, 0);
}

// ORACLE history_cell/tests.rs:1934 session_header_truncates_halfwidth_directory kind=snap owner=chat-live snap=session_header_halfwidth_directory
#[test]
fn session_header_truncates_halfwidth_directory() {
    let s = Screen::build(Owner::ChatLive)
        .size(42, 24)
        .legacy_text()
        .script(include_str!(
            "fixtures/cells_4/session_header_truncates_halfwidth_directory.jsonl"
        ))
        .open();
    // The oracle dumps the buffer of an unprobed terminal (every colour Reset); the rows are its
    // own, the heading's title stays bold.
    s.assert_snap_rows_at("session_header_halfwidth_directory", 0);
    s.assert_text_style("OpenAI Codex", "bold");
}

// ORACLE history_cell/tests.rs:2001 coalesces_sequential_reads_within_one_call kind=snap owner=chat-live snap=coalesces_sequential_reads_within_one_call
#[test]
fn coalesces_sequential_reads_within_one_call() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 15)
        .script(include_str!(
            "fixtures/cells_4/coalesces_sequential_reads_within_one_call.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "coalesces_sequential_reads_within_one_call",
        explored_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:2042 coalesces_reads_across_multiple_calls kind=snap owner=chat-live snap=coalesces_reads_across_multiple_calls
#[test]
fn coalesces_reads_across_multiple_calls() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 15)
        .script(include_str!(
            "fixtures/cells_4/coalesces_reads_across_multiple_calls.jsonl"
        ))
        .open();
    s.assert_snap_region("coalesces_reads_across_multiple_calls", explored_row(&s), 0);
}

// ORACLE history_cell/tests.rs:2095 coalesced_reads_dedupe_names kind=snap owner=chat-live snap=coalesced_reads_dedupe_names
#[test]
fn coalesced_reads_dedupe_names() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 15)
        .script(include_str!(
            "fixtures/cells_4/coalesced_reads_dedupe_names.jsonl"
        ))
        .open();
    s.assert_snap_region("coalesced_reads_dedupe_names", explored_row(&s), 0);
}

/// The row of the update card's box: the oracle's snapshot is the bare cell, the chat draws a
/// bottom pane under the transcript.
fn box_row(screen: &Screen) -> usize {
    screen
        .rows()
        .iter()
        .position(|row| row.starts_with('╭'))
        .unwrap_or_else(|| panic!("no box on the screen:\n{}", screen.text()))
}

/// The row of the transcript's first cell: the oracle's snapshot is the bare cell, the chat
/// draws its bottom pane under the transcript, so the cell is looked up by its bullet.
fn first_cell_row(screen: &Screen) -> usize {
    screen
        .rows()
        .iter()
        .position(|row| row.starts_with("• ") && !row.starts_with("• Working"))
        .unwrap_or_else(|| panic!("missing cell row:\n{}", screen.text()))
}

fn explored_row(screen: &Screen) -> usize {
    screen
        .rows()
        .iter()
        .position(|row| row.contains("• Explored"))
        .unwrap_or_else(|| panic!("missing exploration row:\n{}", screen.text()))
}

// ORACLE history_cell/tests.rs:2132 multiline_command_wraps_with_extra_indent_on_subsequent_lines kind=snap owner=chat-live snap=multiline_command_wraps_with_extra_indent_on_subsequent_lines
#[test]
fn multiline_command_wraps_with_extra_indent_on_subsequent_lines() {
    let s = Screen::build(Owner::ChatLive)
        .size(28, 20)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/multiline_command_wraps_with_extra_indent_on_subsequent_lines.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "multiline_command_wraps_with_extra_indent_on_subsequent_lines",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:2160 single_line_command_compact_when_fits kind=snap owner=chat-live snap=single_line_command_compact_when_fits
#[test]
fn single_line_command_compact_when_fits() {
    let s = Screen::build(Owner::ChatLive)
        .size(80, 16)
        .script(include_str!(
            "fixtures/cells_4/single_line_command_compact_when_fits.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "single_line_command_compact_when_fits",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:2183 single_line_command_wraps_with_four_space_continuation kind=snap owner=chat-live snap=single_line_command_wraps_with_four_space_continuation
#[test]
fn single_line_command_wraps_with_four_space_continuation() {
    let s = Screen::build(Owner::ChatLive)
        .size(24, 20)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/single_line_command_wraps_with_four_space_continuation.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "single_line_command_wraps_with_four_space_continuation",
        first_cell_row(&s),
        0,
    );
}

// ORACLE history_cell/tests.rs:2206 single_line_command_over_highlight_limit_uses_plain_text_fallback kind=snap owner=chat-live snap=single_line_command_over_highlight_limit_uses_plain_text_fallback
#[test]
fn single_line_command_over_highlight_limit_uses_plain_text_fallback() {
    let s = Screen::build(Owner::ChatLive)
        .size(24, 22)
        .inline(&[])
        .script(include_str!(
            "fixtures/cells_4/single_line_command_over_highlight_limit_uses_plain_text_fallback.jsonl"
        ))
        .open();
    s.assert_snap_region(
        "single_line_command_over_highlight_limit_uses_plain_text_fallback",
        first_cell_row(&s),
        0,
    );
}
