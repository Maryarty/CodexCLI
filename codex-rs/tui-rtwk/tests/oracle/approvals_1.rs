//! Shard `approvals_1` (screens S13, owner dialogs-pane): the oracle tests of the manifest below,
//! ported as black-box screen tests with the kit. One test per manifest line,
//! named as the line says. Recipe: docs/rtwk-port/refs/screen-tests.md.
//! Replace each `kit::todo();` by the port, by `kit::pending(..)` + the port, or by
//! `kit::na(..)`; add the imports you need (`use crate::kit::{Owner, Screen};`).

use crate::kit::{self, Owner, Screen};

/// The first screen row that holds `text`: where a sheet's rows start when it
/// is drawn over the debug menu.
fn row_of(s: &Screen, text: &str) -> usize {
    s.rows()
        .iter()
        .position(|r| r.contains(text))
        .unwrap_or(usize::MAX)
}

// ---- oracle: bottom_pane/approval_overlay.rs (28 screen-level tests here; 9 state tests left to dialogs-pane)
// ORACLE bottom_pane/approval_overlay.rs:1363 configured_list_cancel_aborts_exec_approval kind=ui owner=dialogs-pane
#[test]
fn configured_list_cancel_aborts_exec_approval() {
    let mut s = Screen::build(Owner::DialogsPane)
        .entry("approvals", "exec_request")
        .keymap(&[("list.cancel", "q")])
        .open();
    s.keys("q");
    // The oracle's SubmitThreadOp(Cancel) is an event, not drawn; the visible half is the closed prompt.
    s.assert_absent("Would you like to run the following command?");
}

// ORACLE bottom_pane/approval_overlay.rs:1394 configured_list_cancel_cancels_mcp_elicitation kind=ui owner=dialogs-pane
#[test]
fn configured_list_cancel_cancels_mcp_elicitation() {
    let mut s = Screen::build(Owner::DialogsPane)
        .script(include_str!("fixtures/kit/mcp_elicitation.jsonl"))
        .keymap(&[("list.cancel", "q")])
        .open();
    s.assert_contains("Need more information");
    s.keys("q");
    // The oracle's ResolveElicitation(Cancel) is an event, not drawn; the visible half is the closed form.
    s.assert_absent("Need more information");
}

// ORACLE bottom_pane/approval_overlay.rs:1425 shortcut_triggers_selection kind=ui owner=dialogs-pane
#[test]
fn shortcut_triggers_selection() {
    kit::na(
        Owner::DialogsPane,
        "asserts that y emits a SubmitThreadOp approval op (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1443 deny_shortcut_submits_denied_exec_decision kind=ui owner=dialogs-pane
#[test]
fn deny_shortcut_submits_denied_exec_decision() {
    kit::na(
        Owner::DialogsPane,
        "asserts the Decline op that d emits (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1484 approval_headers_preserve_wrapped_url_destinations kind=snap owner=dialogs-pane snap=approval_header_wrapped_url
#[test]
fn approval_headers_preserve_wrapped_url_destinations() {
    kit::pending(
        Owner::DialogsPane,
        "G72: the wrapped URL is plain text, so no cell carries its OSC 8 link (rtwk Text links only a Span::link; the rows equal the oracle's snapshot, pinned in tests/sheets/approvals.rs)",
    );
    // The oracle draws the header alone at 32 columns; the sheet draws it two
    // cells in, so 36 columns, and the header's rows are the region.
    let s = Screen::build(Owner::DialogsPane)
        .size(36, 16)
        .entry("approvals", "exec_url_reason")
        .open();
    s.assert_snap_region("approval_header_wrapped_url", row_of(&s, "Reason:"), 2);
    // The URL is one OSC 8 link over its two wrapped rows.
    s.assert_link(
        "https://github.com/openai/codex/",
        "https://github.com/openai/codex/pull/12345?diff=split",
    );
    s.assert_link(
        "pull/12345?diff=split",
        "https://github.com/openai/codex/pull/12345?diff=split",
    );
    // The oracle also loops the permission, elicitation and patch headers for their links; those are not in the snapshot and are not written here yet.
}

// ORACLE bottom_pane/approval_overlay.rs:1538 network_deny_shortcut_submits_policy_deny_decision kind=ui owner=dialogs-pane
#[test]
fn network_deny_shortcut_submits_policy_deny_decision() {
    kit::na(
        Owner::DialogsPane,
        "asserts the network policy deny op that d emits (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1627 o_opens_source_thread_for_cross_thread_approval kind=ui owner=dialogs-pane
#[test]
fn o_opens_source_thread_for_cross_thread_approval() {
    kit::na(
        Owner::DialogsPane,
        "asserts the SelectAgentThread app event that o emits, nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1661 configured_open_thread_shortcut_opens_source_thread kind=ui owner=dialogs-pane
#[test]
fn configured_open_thread_shortcut_opens_source_thread() {
    kit::na(
        Owner::DialogsPane,
        "asserts the SelectAgentThread app event after the configured key, nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1704 cross_thread_footer_hint_mentions_o_shortcut kind=snap owner=dialogs-pane snap=approval_overlay_cross_thread_prompt
#[test]
fn cross_thread_footer_hint_mentions_o_shortcut() {
    Screen::build(Owner::DialogsPane)
        .size(80, 12)
        .entry("approvals", "exec_cross_thread")
        .open()
        .assert_snap("approval_overlay_cross_thread_prompt");
}

// ORACLE bottom_pane/approval_overlay.rs:1734 exec_prefix_option_emits_execpolicy_amendment kind=ui owner=dialogs-pane
#[test]
fn exec_prefix_option_emits_execpolicy_amendment() {
    kit::na(
        Owner::DialogsPane,
        "asserts the AcceptWithExecpolicyAmendment op that p emits (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1788 network_deny_forever_shortcut_is_not_bound kind=ui owner=dialogs-pane
#[test]
fn network_deny_forever_shortcut_is_not_bound() {
    kit::na(
        Owner::DialogsPane,
        "asserts that no approval event is emitted for d, an app event, nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:1829 header_includes_command_snippet kind=ui owner=dialogs-pane
#[test]
fn header_includes_command_snippet() {
    let s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .entry("approvals", "exec_snippet")
        .open();
    s.assert_contains("echo hello world");
}

// ORACLE bottom_pane/approval_overlay.rs:2042 permissions_session_shortcut_submits_session_scope kind=ui owner=dialogs-pane
#[test]
fn permissions_session_shortcut_submits_session_scope() {
    kit::na(
        Owner::DialogsPane,
        "asserts the RequestPermissionsResponse op with session scope (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:2068 permissions_deny_shortcut_uses_deny_keymap kind=ui owner=dialogs-pane
#[test]
fn permissions_deny_shortcut_uses_deny_keymap() {
    kit::na(
        Owner::DialogsPane,
        "asserts the empty RequestPermissionsResponse op (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:2105 permissions_strict_auto_review_shortcut_submits_turn_scope_with_strict_review kind=ui owner=dialogs-pane
#[test]
fn permissions_strict_auto_review_shortcut_submits_turn_scope_with_strict_review() {
    kit::na(
        Owner::DialogsPane,
        "asserts the strict auto review RequestPermissionsResponse op (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:2132 additional_permissions_prompt_shows_permission_rule_line kind=ui owner=dialogs-pane
#[test]
fn additional_permissions_prompt_shows_permission_rule_line() {
    let s = Screen::build(Owner::DialogsPane)
        .size(100, 24)
        .entry("approvals", "exec_additional_permissions")
        .open();
    s.assert_contains("Permission rule:");
    s.assert_contains("network;");
}

// ORACLE bottom_pane/approval_overlay.rs:2190 additional_permissions_prompt_snapshot kind=snap owner=dialogs-pane snap=approval_overlay_additional_permissions_prompt
#[test]
fn additional_permissions_prompt_snapshot() {
    // The sheet is bottom-aligned: 14 rows tall, the oracle's buffer.
    Screen::build(Owner::DialogsPane)
        .size(120, 14)
        .entry("approvals", "exec_additional_permissions")
        .open()
        .assert_snap("approval_overlay_additional_permissions_prompt");
}

// ORACLE bottom_pane/approval_overlay.rs:2228 permissions_prompt_snapshot kind=snap owner=dialogs-pane snap=approval_overlay_permissions_prompt
#[test]
fn permissions_prompt_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 18)
        .entry("approvals", "permissions")
        .open()
        // The oracle's screen is the bottom pane alone; ours has the debug menu above it.
        .assert_snap_region("approval_overlay_permissions_prompt", 4, 0);
}

// ORACLE bottom_pane/approval_overlay.rs:2239 apply_patch_prompt_with_thread_label_omits_command_line kind=ui owner=dialogs-pane
#[test]
fn apply_patch_prompt_with_thread_label_omits_command_line() {
    let s = Screen::build(Owner::DialogsPane)
        .size(120, 24)
        .entry("approvals", "patch_thread_label")
        .open();
    s.assert_contains("Thread: Banach [worker]");
    s.assert_contains("Description: Apply proposed file edits");
    s.assert_contains("Destination: /tmp/bug1.txt");
    s.assert_contains("Destination: /tmp/new.txt");
    s.assert_contains("Destination: /tmp/old.txt");
    s.assert_contains("Destination: C:\\workspace\\old.txt");
    s.assert_contains("Destination: C:\\workspace\\new.txt");
    s.assert_contains("o to open thread");
    s.assert_absent("$ apply_patch");
}

// ORACLE bottom_pane/approval_overlay.rs:2297 apply_patch_prompt_without_changes_shows_unavailable_destination kind=snap owner=dialogs-pane snap=approval_overlay_patch_destination_unavailable
#[test]
fn apply_patch_prompt_without_changes_shows_unavailable_destination() {
    // The sheet is bottom-aligned: 12 rows tall, the oracle's buffer.
    Screen::build(Owner::DialogsPane)
        .size(120, 12)
        .entry("approvals", "patch_no_changes")
        .open()
        .assert_snap("approval_overlay_patch_destination_unavailable");
}

// ORACLE bottom_pane/approval_overlay.rs:2316 network_exec_prompt_title_includes_host kind=snap owner=dialogs-pane snap=network_exec_prompt
#[test]
fn network_exec_prompt_title_includes_host() {
    kit::delta(
        Owner::DialogsPane,
        "G54: the text and every style of the dialog match but the hint row: the dialog is drawn over the composer's footer and a Text with no colour keeps the fg (245) of the footer cell under it, where the oracle's overlay replaces the pane (fg Reset); rtwk has no explicit reset colour",
    );
    // The sheet is bottom-aligned: 13 rows tall, the oracle's buffer.
    let s = Screen::build(Owner::DialogsPane)
        .size(100, 13)
        .script(include_str!(
            "fixtures/chat_approvals_1/network_prompt.jsonl"
        ))
        .open();
    s.assert_snap("network_exec_prompt");
    s.assert_contains("Do you want to approve network access to \"example.com\"?");
    s.assert_absent("$ curl");
    s.assert_absent("don't ask again");
}

// ORACLE bottom_pane/approval_overlay.rs:2378 ctrl_shift_a_opens_fullscreen kind=ui owner=dialogs-pane
#[test]
fn ctrl_shift_a_opens_fullscreen() {
    kit::na(
        Owner::DialogsPane,
        "asserts the FullScreenApprovalRequest app event that ctrl+shift+a emits, nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:2399 exec_history_cell_wraps_with_two_space_indent kind=ui owner=dialogs-pane
#[test]
fn exec_history_cell_wraps_with_two_space_indent() {
    kit::pending(
        Owner::DialogsPane,
        "G49: the decision cell's rows are the oracle's apart from the wrap: `TextWrap::Word` keeps `tui/src/render/mod.rs` whole and breaks `renderable.` / `rs`, the oracle's textwrap breaks after each slash (`  git add tui/src/render/` / `  mod.rs tui/src/render/` / `  renderable.rs this time`); the cell's own rows are pinned in tests/sheets/approvals.rs",
    );
    let mut s = Screen::build(Owner::DialogsPane)
        .size(28, 8)
        .script(include_str!("fixtures/approvals_1/exec_zsh_git_add.jsonl"))
        .open();
    s.keys("y");
    // The oracle compares four exact rows; the kit checks them in order until the port's rows are known.
    s.assert_in_order(&[
        "✔ You approved codex to run",
        "  git add tui/src/render/",
        "  mod.rs tui/src/render/",
        "  renderable.rs this time",
    ]);
}

// ORACLE bottom_pane/approval_overlay.rs:2430 exec_history_cell_does_not_render_blank_action_for_empty_command kind=ui owner=dialogs-pane
#[test]
fn exec_history_cell_does_not_render_blank_action_for_empty_command() {
    let mut approved = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(include_str!(
            "fixtures/approvals_1/exec_empty_command.jsonl"
        ))
        .open();
    approved.keys("y");
    approved.assert_contains("✔ You approved this request this time");

    let mut for_session = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(include_str!(
            "fixtures/approvals_1/exec_empty_command_session.jsonl"
        ))
        .open();
    for_session.keys("a");
    for_session.assert_contains("✔ You approved this request every time this session");
}

// ORACLE bottom_pane/approval_overlay.rs:2453 network_access_command_history_uses_target_without_structured_context kind=ui owner=dialogs-pane
#[test]
fn network_access_command_history_uses_target_without_structured_context() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(include_str!(
            "fixtures/approvals_1/exec_network_access.jsonl"
        ))
        .open();
    s.keys("y");
    s.assert_contains("✔ You approved codex network access to https://example.com:8443 this time");
}

// ORACLE bottom_pane/approval_overlay.rs:2499 esc_cancels_mcp_elicitation kind=ui owner=dialogs-pane
#[test]
fn esc_cancels_mcp_elicitation() {
    kit::na(
        Owner::DialogsPane,
        "asserts the ResolveElicitation Cancel op that esc emits (an app event), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:2521 esc_still_cancels_elicitation_with_custom_overlap kind=ui owner=dialogs-pane
#[test]
fn esc_still_cancels_elicitation_with_custom_overlap() {
    kit::na(
        Owner::DialogsPane,
        "asserts the ResolveElicitation ops for esc and n with a keymap overlap (app events), nothing drawn",
    );
}

// ORACLE bottom_pane/approval_overlay.rs:2585 enter_sets_last_selected_index_without_dismissing kind=ui owner=dialogs-pane
#[test]
fn enter_sets_last_selected_index_without_dismissing() {
    let mut s = Screen::build(Owner::DialogsPane)
        .entry("approvals", "exec_request")
        .open();
    s.keys("enter");
    // The oracle asserts the prompt is complete and the Accept op (an event); the visible half is the closed prompt.
    s.assert_absent("Would you like to run the following command?");
}

// ---- oracle: bottom_pane/approval_overlay/clipping_tests.rs (1 screen-level tests here; 0 state tests left to dialogs-pane)
// ORACLE bottom_pane/approval_overlay/clipping_tests.rs:8 clipped_exec_approval_opens_the_complete_command kind=snap owner=dialogs-pane snap=codex_tui__bottom_pane__approval_overlay__clipping_tests__clipped_exec_approval_opens_the_complete_command
#[test]
fn clipped_exec_approval_opens_the_complete_command() {
    // the oracle test joined its frames under `bound={bool} {W}x{H}` lines
    let labels = [
        "bound=true 80x14",
        "bound=true 40x10",
        "bound=true 40x8",
        "bound=true 40x7",
        "bound=false 80x14",
        "bound=false 40x10",
        "bound=false 40x8",
        "bound=false 40x7",
    ];
    let snap = "codex_tui__bottom_pane__approval_overlay__clipping_tests__clipped_exec_approval_opens_the_complete_command";
    for bound in [true, false] {
        for (width, height) in [(80, 14), (40, 10), (40, 8), (40, 7)] {
            let label = format!("bound={bound} {width}x{height}");
            let keymap: &'static [(&str, &str)] = if bound {
                &[("approval.open_fullscreen", "ctrl+g")]
            } else {
                &[("approval.open_fullscreen", "")]
            };
            let mut s = Screen::build(Owner::DialogsPane)
                .size(width, height)
                .entry("approvals", "exec_clipped")
                .keymap(keymap)
                .open();
            s.snap(snap).labelled(&labels).frame(&label).assert();
            // the oracle's own assertions at each size
            if bound {
                s.assert_contains("\u{2303}g view all");
            } else {
                s.assert_absent("\u{2303}g view all");
            }
            s.assert_contains("Yes, proceed");
            s.assert_absent("destructive_suffix");
            s.assert_absent("reason_suffix");
            if bound && (width, height) == (80, 14) {
                s.keys("ctrl+g");
                // The oracle's FullScreenApprovalRequest opens its pager over the complete
                // command (`E X E C`); `q` returns to the prompt, still open.
                s.assert_contains("E X E C");
                s.assert_absent("Yes, proceed");
                s.assert_contains("printf benign");
                s.keys("q");
                s.assert_contains("Yes, proceed");
            }
        }
    }
}

// ---- oracle: bottom_pane/async_questions/state_tests.rs (23 screen-level tests here; 1 state tests left to dialogs-pane)
// ORACLE bottom_pane/async_questions/state_tests.rs:31 taking_pending_drafts_preserves_order_expands_pastes_and_skips_blank_drafts kind=ui owner=dialogs-pane
#[test]
fn taking_pending_drafts_preserves_order_expands_pastes_and_skips_blank_drafts() {
    kit::na(
        Owner::DialogsPane,
        "asserts the drafts that take_pending_drafts returns, the unanswered count and the expanded flag, none drawn",
    );
}

// ORACLE bottom_pane/async_questions/state_tests.rs:54 taking_pending_drafts_bounds_question_titles_without_truncating_answers kind=ui owner=dialogs-pane
#[test]
fn taking_pending_drafts_bounds_question_titles_without_truncating_answers() {
    kit::na(
        Owner::DialogsPane,
        "asserts the draft strings that take_pending_drafts returns (the title bound), not drawn",
    );
}

// ORACLE bottom_pane/async_questions/state_tests.rs:74 replay_preserves_drafts_and_does_not_reopen_handled_questions kind=ui owner=dialogs-pane
#[test]
fn replay_preserves_drafts_and_does_not_reopen_handled_questions() {
    kit::na(
        Owner::DialogsPane,
        "asserts capture, restore and unanswered_count (internal state), not drawn",
    );
}

// ORACLE bottom_pane/async_questions/state_tests.rs:95 arrival_preserves_vim_undo_and_navigation_flushes_buffered_input kind=ui owner=dialogs-pane
#[test]
fn arrival_preserves_vim_undo_and_navigation_flushes_buffered_input() {
    // oracle: vim on, `i` + paste "draft" + Esc; a question arrives; `u` leaves "" and ctrl+r "draft" again (the arrival kept
    // the undo history); vim off, "buffered" typed at once is held by the paste burst and leaving the question and coming back
    // flushes it into the draft; "skipped" is held, ctrl+] skips: the second question is open with an empty answer.
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(include_str!(
            "fixtures/chat_approvals_2/q_first_second.jsonl"
        ))
        .open();
    s.type_text("/vim");
    s.keys("enter");
    s.keys("alt+up");
    s.keys("i");
    s.paste("draft");
    s.keys("esc");
    s.feed(include_str!("fixtures/chat_approvals_2/q_new.jsonl"));
    s.assert_contains("1 of 3");
    s.keys("u");
    s.assert_absent("draft");
    s.keys("ctrl+r");
    s.assert_contains("draft");
    // `set_vim_enabled(false)`: the chat's `/vim` again
    s.keys("alt+down");
    s.type_text("/vim");
    s.keys("enter");
    s.keys("alt+up");
    s.assert_contains("draft");
    s.keys("end");
    s.type_burst("buffered");
    s.keys("alt+up");
    s.keys("alt+down");
    s.assert_contains("draftbuffered");
    s.type_burst("skipped");
    s.keys("ctrl+]");
    s.wait(500);
    s.assert_contains("1 of 2");
    s.assert_contains("Second");
    s.assert_absent("draftbuffered");
    s.assert_absent("skipped");
}

// ORACLE bottom_pane/async_questions/state_tests.rs:133 long_prompt_keeps_the_active_input_visible kind=snap owner=dialogs-pane snap=long_prompt_active_input
#[test]
fn long_prompt_keeps_the_active_input_visible() {
    let s = Screen::build(Owner::DialogsPane)
        .size(40, 8)
        .entry("approvals", "user_input_long_prompt")
        .open();
    s.assert_contains("visible answer");
    s.assert_snap("long_prompt_active_input");
}

// ORACLE bottom_pane/async_questions/state_tests.rs:144 wrapped_question_url_keeps_its_complete_destination kind=snap owner=dialogs-pane snap=question_wrapped_url
#[test]
fn wrapped_question_url_keeps_its_complete_destination() {
    kit::delta(
        Owner::DialogsPane,
        "G49: rtwk Text does not break after a slash; the editor is built (approvals/user_input_wrapped_url) and every row but the URL's break equals the oracle snapshot (`(https://github.com/openai/codex/` / `pull/12345?diff=split)?` there, `.../pul` / `l/12345?...` here)",
    );
    let s = Screen::build(Owner::DialogsPane)
        .size(40, 12)
        .entry("approvals", "user_input_wrapped_url")
        .open();
    s.assert_snap("question_wrapped_url");
    s.assert_link(
        "https://github.com/openai/codex/",
        "https://github.com/openai/codex/pull/12345?diff=split",
    );
    // The oracle's 4-row height keeps a partial link: its check on the clipped render is not written yet.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:184 markdown_question_preserves_formatting_and_link_destinations kind=snap owner=dialogs-pane snap=question_multiline
#[test]
fn markdown_question_preserves_formatting_and_link_destinations() {
    kit::delta(
        Owner::DialogsPane,
        "G73: a rtwk code block pads one cell (the fence row reads ` printf '診断'`, the oracle's has no padding); every other row of the snapshot equals it",
    );
    let s = Screen::build(Owner::DialogsPane)
        .size(60, 15)
        .entry("approvals", "user_input_markdown")
        .open();
    s.assert_snap("question_multiline");
    s.assert_link("diagnostics", "https://example.com/diagnostics?view=full");
    // The oracle's bold cells (this command) and the CRLF variant are not written yet.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:232 selected_other_renders_as_a_dim_placeholder kind=snap owner=dialogs-pane snap=selected_other_placeholder
#[test]
fn selected_other_renders_as_a_dim_placeholder() {
    let s = Screen::build(Owner::DialogsPane)
        .size(50, 10)
        .entry("approvals", "user_input_other")
        .open();
    s.assert_snap("selected_other_placeholder");
    // The oracle's DIM cells of the placeholder (5 columns) and the vim section are not written yet.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:305 question_choice_remaps_paging_and_inline_feedback kind=snap owner=dialogs-pane snap=question_remapped_choice_footer
#[test]
fn question_choice_remaps_paging_and_inline_feedback() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(50, 12)
        .entry("approvals", "user_input_twelve")
        .keymap(&[
            ("list.move_down", "x"),
            ("list.accept", "f9"),
            ("list.jump_top", "7"),
        ])
        .open();
    s.keys("down");
    s.keys("x");
    s.keys("pagedown");
    s.keys("7");
    s.assert_snap("question_remapped_choice_footer");
}

// ORACLE bottom_pane/async_questions/state_tests.rs:340 question_inline_history_search kind=snap owner=dialogs-pane snap=question_inline_history_search
#[test]
fn question_inline_history_search() {
    // oracle: the second of two questions with twelve choices, Other selected, history "earlier answer", "original answer"
    // pasted; ctrl+r then `e` shows the match in the answer (the snapshot) and the draft is what it was after the search.
    let mut s = Screen::build(Owner::DialogsPane)
        .size(50, 12)
        .script(include_str!("fixtures/chat_approvals_2/q_history.jsonl"))
        .message_history(&["earlier answer"])
        .open();
    s.keys("alt+up");
    s.keys("alt+up");
    s.keys("end");
    s.paste("original answer");
    s.keys("ctrl+r");
    s.keys("e");
    s.assert_snap_region("question_inline_history_search", 1, 0);
}

// ORACLE bottom_pane/async_questions/state_tests.rs:367 question_other_remains_visible_at_nine_columns_and_distinguishes_named_other kind=snap owner=dialogs-pane snap=question_named_other snap=question_narrow_other
#[test]
fn question_other_remains_visible_at_nine_columns_and_distinguishes_named_other() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(50, 12)
        .entry("approvals", "user_input_named_other")
        .open();
    s.assert_snap("question_named_other");
    s.keys("down");
    s.paste("x");
    s.resize(9, 8);
    s.assert_snap("question_narrow_other");
    // The oracle's cursor and the x draft in the narrow render are not written yet.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:410 question_options_reserve_wrapped_height_at_the_width_boundary kind=snap owner=dialogs-pane snap=question_options_width_boundary
#[test]
fn question_options_reserve_wrapped_height_at_the_width_boundary() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(24, 13)
        .entry("approvals", "user_input_wrap_boundary")
        .open();
    // the oracle test joined the two renders under its own labels
    let labels = ["Full height:", "Clipped:"];
    s.snap("question_options_width_boundary")
        .labelled(&labels)
        .frame("Full height:")
        .assert();
    s.resize(24, 4);
    s.snap("question_options_width_boundary")
        .labelled(&labels)
        .frame("Clipped:")
        .assert();
}

// ORACLE bottom_pane/async_questions/state_tests.rs:446 question_other_excludes_clipped_options_at_the_width_boundary kind=snap owner=dialogs-pane snap=question_other_clipped_width_boundary
#[test]
fn question_other_excludes_clipped_options_at_the_width_boundary() {
    Screen::build(Owner::DialogsPane)
        .size(20, 2)
        .entry("approvals", "user_input_other_clipped")
        .open()
        .assert_snap("question_other_clipped_width_boundary");
}

// ORACLE bottom_pane/async_questions/state_tests.rs:467 question_wrapped_options_and_other_share_the_text_indent kind=snap owner=dialogs-pane snap=question_clipped_choice_rejected snap=question_clipped_prompt snap=question_wrapped_named_option snap=question_wrapped_selected_option
#[test]
fn question_wrapped_options_and_other_share_the_text_indent() {
    Screen::build(Owner::DialogsPane)
        .size(36, 16)
        .entry("approvals", "user_input_wrapped_option")
        .open()
        .assert_snap("question_wrapped_named_option");
    let s = Screen::build(Owner::DialogsPane)
        .size(36, 10)
        .entry("approvals", "user_input_wrapped_options")
        .open();
    s.assert_snap("question_wrapped_selected_option");
    // Enter on a choice that has not been painted whole is refused: the footer says to scroll.
    let mut clipped = Screen::build(Owner::DialogsPane)
        .size(36, 6)
        .entry("approvals", "user_input_wrapped_options")
        .open();
    clipped.keys("enter");
    clipped.resize(50, 8);
    clipped.assert_snap("question_clipped_choice_rejected");
    Screen::build(Owner::DialogsPane)
        .size(50, 3)
        .entry("approvals", "user_input_clipped_prompt")
        .open()
        .assert_snap("question_clipped_prompt");
}

// ORACLE bottom_pane/async_questions/state_tests.rs:548 question_wrapped_other_shares_the_text_indent kind=snap owner=dialogs-pane snap=question_capped_other snap=question_wrapped_other
#[test]
fn question_wrapped_other_shares_the_text_indent() {
    Screen::build(Owner::DialogsPane)
        .size(36, 16)
        .entry("approvals", "user_input_wrapped_other")
        .open()
        .assert_snap("question_wrapped_other");
    let s = Screen::build(Owner::DialogsPane)
        .size(50, 18)
        .entry("approvals", "user_input_capped_other")
        .open();
    s.assert_snap("question_capped_other");
    s.assert_cursor(7, 12);
    // The oracle's other_label length bounds (128 and 512 bytes) are internal, not drawn.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:591 existing_cross_context_keymaps_load_without_misleading_submit_hints kind=snap owner=dialogs-pane
#[test]
fn existing_cross_context_keymaps_load_without_misleading_submit_hints() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(100, 24)
        .entry("approvals", "user_input_two_questions")
        .keymap(&[
            ("chat.interrupt_turn", "f12"),
            ("chat.edit_queued_message", "f12"),
            ("list.accept", "f12"),
        ])
        .open();
    s.assert_has_row("  ⌃] skip   ⇧→ prev question");
    s.keys("f12");
    // The oracle's submission (no reply sent on F12) is not drawn.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:606 question_navigation_resets_history_recall kind=ui owner=dialogs-pane
#[test]
fn question_navigation_resets_history_recall() {
    // oracle: history "older", "newer"; Up recalls "newer"; leaving the question and coming back, Up shows "newer" again
    // (the walk starts over).
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 24)
        .script(include_str!("fixtures/chat_approvals_2/q_two.jsonl"))
        .message_history(&["older", "newer"])
        .open();
    s.keys("alt+up");
    s.keys("up");
    s.assert_contains("newer");
    s.keys("alt+up");
    s.keys("alt+down");
    s.keys("up");
    s.assert_contains("newer");
    // the walk started over: a second Up does not go on to "older"
    s.keys("up");
    s.assert_absent("older");
}

// ORACLE bottom_pane/async_questions/state_tests.rs:622 named_choices_share_selection_while_other_keeps_its_inline_cursor kind=ui owner=dialogs-pane
#[test]
fn named_choices_share_selection_while_other_keeps_its_inline_cursor() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(40, 16)
        .entry("approvals", "user_input_linked_option")
        .open();
    s.keys("down");
    s.assert_link("guide", "https://example.com");
    s.resize(80, 16);
    s.assert_link("guide", "https://example.com");
    // The oracle's selection background (selection_style) and the italic N cell are compared by colour from the oracle's code; not written yet.
}

// ORACLE bottom_pane/async_questions/state_tests.rs:695 oversized_question_ids_keep_questions_answerable_without_echoing_the_id kind=ui owner=dialogs-pane
#[test]
fn oversized_question_ids_keep_questions_answerable_without_echoing_the_id() {
    kit::na(
        Owner::DialogsPane,
        "asserts the submitted reply (sent to the model), not drawn",
    );
}

const SEED_SESSION: &str = "{\"step\":\"seed\",\"seed\":\"session\",\"thread\":\"thread-1\"}\n";

fn async_question_notify(title: &str, options: &[&str]) -> String {
    let item = serde_json::json!({
        "step": "notify",
        "message": {
            "method": "item/completed",
            "params": {
                "item": {
                    "type": "agentMessage",
                    "moderation": null,
                    "id": "message",
                    "text": title,
                    "phase": "final_answer",
                    "memoryCitation": null,
                    "delivery": null,
                    "questions": [{
                        "title": title,
                        "options": options,
                    }],
                    "startedAtMs": null,
                    "completedAtMs": null,
                },
                "threadId": "thread-1",
                "turnId": "turn-1",
                "completedAtMs": 0,
            }
        }
    });
    format!("{item}\n")
}

// ORACLE bottom_pane/async_questions/state_tests.rs:386 horizontally_clipped_choice_cannot_be_submitted kind=ui owner=dialogs-pane
#[test]
fn horizontally_clipped_choice_cannot_be_submitted() {
    let notify = async_question_notify("Q", &["界", "x"]);
    // Content width is 10 - 4 = 6: `› 1. 界` needs 7 cells (clipped), `  2. x` needs 6 (fits).
    let mut s = Screen::build(Owner::DialogsPane)
        .size(10, 14)
        .script(SEED_SESSION)
        .open();
    s.feed(&notify);
    s.keys("alt+up");
    s.keys("enter");
    kit::assert_same(s.turns().len(), 0, "horizontally clipped choice is rejected");
    // A numbered shortcut still submits another choice that was fully painted.
    s.keys("2");
    let turns = s.turns();
    kit::assert_same(turns.len(), 1, "unclipped numbered shortcut submits");
    kit::assert_same(
        turns[0].text.contains("\"answer\":\"x\""),
        true,
        "submitted choice 2",
    );

    // At width 12 (content width 8 >= 7), choice 1 fits and submits.
    let mut s = Screen::build(Owner::DialogsPane)
        .size(10, 14)
        .script(SEED_SESSION)
        .open();
    s.feed(&notify);
    s.keys("alt+up");
    s.keys("enter");
    kit::assert_same(s.turns().len(), 0, "still clipped at width 10");
    s.resize(12, 14);
    s.keys("enter");
    let turns = s.turns();
    kit::assert_same(turns.len(), 1, "submits once choice 1 fits horizontally");
    kit::assert_same(
        turns[0].text.contains("\"answer\":\"界\""),
        true,
        "submitted choice 1",
    );
}

// ORACLE bottom_pane/async_questions/state_tests.rs:659 resolving_another_question_preserves_the_displayed_choice kind=ui owner=dialogs-pane
#[test]
fn resolving_another_question_preserves_the_displayed_choice() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(40, 12)
        .script(include_str!(
            "fixtures/chat_approvals_2/q_first_second.jsonl"
        ))
        .open();
    s.keys("alt+up alt+up");
    s.assert_contains("2 of 2");
    s.assert_contains("Second");
    s.assert_contains("Named");
    s.feed(include_str!(
        "fixtures/chat_approvals_2/q_desktop_reply.jsonl"
    ));
    s.assert_absent("2 of 2");
    s.assert_contains("Second");
    s.assert_contains("Named");
    s.keys("enter");
    let turns = s.turns();
    kit::assert_same(
        turns.len(),
        1,
        "displayed choice stays authorized after another question resolves",
    );
    kit::assert_same(
        turns[0].text.contains("\"answer\":\"Named\""),
        true,
        "submitted preserved choice",
    );
}

// ORACLE bottom_pane/async_questions/state_tests.rs:711 scrolling_an_oversized_choice_preserves_selection_and_requires_reading_every_line kind=ui owner=dialogs-pane
#[test]
fn scrolling_an_oversized_choice_preserves_selection_and_requires_reading_every_line() {
    let long_choice = format!("Line 1.\n\n{}End of choice.", "More.\n\n".repeat(12));
    let notify = async_question_notify(
        "Second",
        &["Preceding choice", &long_choice, "Second choice"],
    );
    let mut s = Screen::build(Owner::DialogsPane)
        .size(40, 12)
        .script(SEED_SESSION)
        .open();
    s.feed(&notify);
    s.keys("alt+up down");
    s.assert_contains("Line 1.");
    s.assert_absent("End of choice.");

    // Repeated page keys before painting must not authorize skipped middle lines.
    s.keys_together("pagedown pagedown");
    s.keys("enter");
    kit::assert_same(
        s.turns().len(),
        0,
        "skipped middle lines cannot authorize submit",
    );

    s.keys_together("pageup pageup");
    s.keys("pagedown");
    s.assert_absent("Line 1.");

    for _ in 0..20 {
        if s.text().contains("End of choice.") {
            break;
        }
        s.keys("pagedown");
    }
    s.assert_contains("End of choice.");
    s.assert_absent("› 3.");
    s.assert_absent("› 4.");

    // Returning to the start must not scroll above this choice or revoke submission.
    for _ in 0..20 {
        if s.text().contains("Line 1.") {
            break;
        }
        s.keys("pageup");
    }
    s.assert_contains("› 2. Line 1.");
    s.assert_absent("Preceding choice");

    // A taller terminal does not invalidate lines already read at the same width.
    s.resize(40, 13);
    s.keys("enter");
    let turns = s.turns();
    kit::assert_same(turns.len(), 1, "submits after reading every line");
    kit::assert_same(
        turns[0].text.contains("End of choice."),
        true,
        "submitted the oversized choice",
    );

    // Selecting Other keeps inline editing visible on PageUp.
    let mut other = Screen::build(Owner::DialogsPane)
        .size(40, 12)
        .script(SEED_SESSION)
        .open();
    other.feed(&notify);
    other.keys("alt+up end");
    other.paste("My answer");
    other.keys("pageup");
    other.assert_contains("My answer");
    kit::assert_same(
        other.grid().cursor.is_some(),
        true,
        "Other keeps its inline cursor",
    );
}

// ORACLE bottom_pane/async_questions/state_tests.rs:763 paging_waits_for_the_current_choice_to_be_rendered kind=ui owner=dialogs-pane
#[test]
fn paging_waits_for_the_current_choice_to_be_rendered() {
    let oversized = "Oversized choice.\n\n".repeat(20);
    let notify = async_question_notify("Second", &["First choice", &oversized, "Third choice"]);
    let mut s = Screen::build(Owner::DialogsPane)
        .size(40, 12)
        .script(SEED_SESSION)
        .open();
    s.feed(&notify);
    s.keys("alt+up");
    s.assert_contains("First choice");
    // Down + PageDown before paint waits for the newly selected choice to be measured.
    s.keys_together("down pagedown");
    s.assert_contains("option 2/4");
    s.assert_absent("Third choice");
    // After painting, PageDown pages within the oversized choice without changing selection.
    s.keys("pagedown");
    s.assert_contains("option 2/4");
    s.assert_absent("Third choice");
}

// ---- oracle: bottom_pane/mcp_server_elicitation.rs (10 screen-level tests here; 13 state tests left to dialogs-pane)
// ORACLE bottom_pane/mcp_server_elicitation.rs:2203 horizontal_list_keys_move_between_select_fields kind=ui owner=dialogs-pane
#[test]
fn horizontal_list_keys_move_between_select_fields() {
    let mut s = Screen::build(Owner::DialogsPane)
        .entry("approvals", "mcp_two_booleans")
        .keymap(&[("list.accept", "")])
        .open();
    s.keys("ctrl+l");
    s.assert_has_row_trimmed("Second");
    s.keys("ctrl+h");
    s.assert_has_row_trimmed("First");
    s.assert_absent("submit");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2247 switching_fields_clears_length_validation_flash kind=ui owner=dialogs-pane
#[test]
fn switching_fields_clears_length_validation_flash() {
    let mut s = Screen::build(Owner::DialogsPane)
        .entry("approvals", "mcp_two_strings")
        .open();
    // The oracle pastes one character over the input limit: Enter flashes the length error, ctrl+n goes on.
    s.paste_over_the_input_limit();
    s.keys("enter");
    s.keys("ctrl+n");
    // The oracle's frame delay and the flash timing are not drawn; the composer is empty after the switch, so no x run is on the screen.
    s.assert_absent("xxxxxxxxxx");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2275 text_fields_inherit_composer_chord_context_and_submit_binding kind=snap owner=dialogs-pane snap=mcp_server_elicitation_text_configured_key_chords
#[test]
fn text_fields_inherit_composer_chord_context_and_submit_binding() {
    let mut s = Screen::build(Owner::DialogsPane)
        .size(80, 10)
        .entry("approvals", "mcp_text_chords")
        .keymap(&[("composer.submit", "ctrl-x enter")])
        .open();
    s.assert_snap("mcp_server_elicitation_text_configured_key_chords");
    s.keys("ctrl+x");
    s.keys("enter");
    // The oracle's keymap-context check (program status) is internal, not drawn.
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2635 form_prompt_preserves_the_complete_wrapped_url_destination kind=snap owner=dialogs-pane snap=mcp_form_wrapped_url
#[test]
fn form_prompt_preserves_the_complete_wrapped_url_destination() {
    kit::pending(
        Owner::DialogsPane,
        "G49 + G72: the entry approvals/mcp_wrapped_url_form exists and every row but the message equals the oracle snapshot; rtwk Text does not break after a slash (the oracle breaks `https://github.com/openai/` / `codex/pull/12345?diff=split before`) and the URL is plain text, so no cell carries its OSC 8 link",
    );
    let s = Screen::build(Owner::DialogsPane)
        .size(40, 20)
        .entry("approvals", "mcp_wrapped_url_form")
        .open();
    s.assert_snap("mcp_form_wrapped_url");
    s.assert_link(
        "https://github.com/openai/codex/",
        "https://github.com/openai/codex/pull/12345?diff=split",
    );
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2672 boolean_form_snapshot kind=snap owner=dialogs-pane snap=mcp_server_elicitation_boolean_form
#[test]
fn boolean_form_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 16)
        .entry("approvals", "mcp_boolean_form")
        .open()
        .assert_snap("mcp_server_elicitation_boolean_form");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2712 approval_form_tool_approval_snapshot kind=snap owner=dialogs-pane snap=mcp_server_elicitation_approval_form_without_schema
#[test]
fn approval_form_tool_approval_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 16)
        .entry("approvals", "mcp_elicitation")
        .open()
        .assert_snap("mcp_server_elicitation_approval_form_without_schema");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2743 message_only_form_snapshot kind=snap owner=dialogs-pane snap=mcp_server_elicitation_message_only_form
#[test]
fn message_only_form_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 16)
        .entry("approvals", "mcp_message_only")
        .open()
        .assert_snap("mcp_server_elicitation_message_only_form");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2766 message_only_form_with_persist_options_snapshot kind=snap owner=dialogs-pane snap=mcp_server_elicitation_message_only_form_with_persist_options
#[test]
fn message_only_form_with_persist_options_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 16)
        .entry("approvals", "mcp_message_only_persist")
        .open()
        .assert_snap("mcp_server_elicitation_message_only_form_with_persist_options");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2794 approval_form_tool_approval_with_persist_options_snapshot kind=snap owner=dialogs-pane snap=mcp_server_elicitation_approval_form_with_session_persist
#[test]
fn approval_form_tool_approval_with_persist_options_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 16)
        .entry("approvals", "mcp_tool_persist")
        .open()
        .assert_snap("mcp_server_elicitation_approval_form_with_session_persist");
}

// ORACLE bottom_pane/mcp_server_elicitation.rs:2824 approval_form_tool_approval_with_param_summary_snapshot kind=snap owner=dialogs-pane snap=mcp_server_elicitation_approval_form_with_param_summary
#[test]
fn approval_form_tool_approval_with_param_summary_snapshot() {
    Screen::build(Owner::DialogsPane)
        .size(120, 16)
        .entry("approvals", "mcp_param_summary")
        .open()
        .assert_snap("mcp_server_elicitation_approval_form_with_param_summary");
}
