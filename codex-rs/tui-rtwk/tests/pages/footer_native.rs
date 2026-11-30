// test root: pages
//! The footer as a composition of indicators (`sp-footer` / `rn-footer`): each indicator reads
//! what it says, so a change reaches the one that shows it, and the row gives way by what the
//! indicators name, not by what the footer counts. The frames of the oracle are the shards'
//! (`pane_footer_*`, `chat_status_*`); these verify rebuild isolation, `KeyHintsBar::pressable` +
//! `GestureDetector` hint clicks, `Lead` flash expiry, and `FooterSlot` mode switching.

use crate::kit::{Owner, Screen};

const IDLE: &str = include_str!("../../src/pages/session/footer/fixtures/footer_idle.jsonl");
const RUNNING: &str = include_str!("../../src/pages/session/footer/fixtures/footer_running.jsonl");
const PLAN_STATUS: &str = include_str!("../oracle/fixtures/pane_footer_1/plan_status.jsonl");
const TWO_WARNINGS: &str = include_str!("../oracle/fixtures/pane_footer_1/two_warnings.jsonl");
const FLASH: &str = r#"{"step":"screen","dir":"chat","ev":{"facts":{"flash":{"text":"Copied to clipboard","millis":1000}}}}"#;

/// The footer with the status line off: the context meter is the footer's.
fn page(script: &str, width: u16) -> Screen {
    Screen::build(Owner::UiPane)
        .size(width, 12)
        .script(Box::leak(script.to_owned().into_boxed_str()))
        .open()
}

fn usage(tokens: u64, window: u64) -> String {
    format!(
        r#"{{"step":"notify","message":{{"method":"thread/tokenUsage/updated","params":{{"threadId":"thread-1","turnId":"turn-1","tokenUsage":{{"total":{{"totalTokens":{tokens},"inputTokens":{tokens},"cachedInputTokens":0,"outputTokens":0,"reasoningOutputTokens":0}},"last":{{"totalTokens":{tokens},"inputTokens":{tokens},"cachedInputTokens":0,"outputTokens":0,"reasoningOutputTokens":0}},"modelContextWindow":{window}}}}}}}}}
"#
    )
}

/// What a change of usage costs in builds over a feed that changes nothing (the host's clock and
/// the animations build the same either way).
fn cost_of_usage(mut s: Screen) -> u64 {
    s.feed(&usage(40_000, 112_000));
    let quiet = s.builds_during(|s| {
        s.feed(&usage(40_000, 112_000));
    });
    let moved = s.builds_during(|s| {
        s.feed(&usage(80_000, 112_000));
    });
    moved - quiet
}

/// A change of usage builds the context meter and nothing around it: not the footer, not the
/// hints beside the meter, not the composer. With the status line on the meter is not in the
/// footer, and the same change builds one element less: the others read usage for their own sake.
#[test]
fn usage_builds_the_meter_alone() {
    let with_meter = cost_of_usage(page(IDLE, 60));
    let without = cost_of_usage(page(
        &IDLE.replace(r#""items":[]"#, r#""items":["model-name"]"#),
        60,
    ));
    assert_eq!(
        with_meter,
        without + 1,
        "builds: {with_meter} with the meter, {without} without"
    );
}

/// The hint row of a page `width` wide holding `draft`, the meter at 72%.
fn hints(script: &str, width: u16, draft: &str) -> String {
    let mut s = page(script, width);
    s.feed(&usage(40_000, 112_000));
    s.type_text(draft);
    let rows = s.rows();
    let from = rows.iter().rposition(|r| r.starts_with('›')).unwrap_or(0);
    rows[from + 2..].join("\n").trim_end().to_owned()
}

/// The row gives way as the indicators name: the shortcuts hint first, then the agents hint,
/// the meter last (idle); the long queue hint to its short form, then the meter (a draft kept
/// while a turn runs). The frames are the oracle's (`single_line_footer_layout`).
#[test]
fn the_row_gives_way_by_what_the_indicators_name() {
    for (width, row) in [
        (
            60,
            "  ← for agents · ? for shortcuts          72% context left",
        ),
        (40, "  ← for agents        72% context left"),
        (32, "  ← for agents 72% context left"),
        (28, "          72% context left"),
    ] {
        assert_eq!(hints(IDLE, width, ""), row, "idle at {width}");
    }
    for (width, row) in [
        (
            60,
            "  tab to queue message                    72% context left",
        ),
        (40, "  tab to queue message 72% context left"),
        (32, "  tab to queue 72% context left"),
        (28, "  tab to queue"),
    ] {
        assert_eq!(hints(RUNNING, width, "later"), row, "running at {width}");
    }
}

/// A tap reaches the form that is shown (`GestureDetector` → `QueueDraftIntent`): the short queue
/// hint queues the draft, the cells where the long one would stand are nobody's.
#[test]
fn a_tap_reaches_the_shown_form_only() {
    let mut s = page(RUNNING, 28);
    s.type_text("later");
    s.assert_contains("tab to queue");
    s.assert_absent("tab to queue message");
    let row = s.row_of("tab to queue");
    // past `tab to queue` (cells 2..14), where `tab to queue message` would still stand
    s.click(16, u16::try_from(row).expect("a row"));
    s.assert_absent("Queued follow-up inputs");
    s.click_text("tab to queue");
    s.assert_contains("Queued follow-up inputs");
}

/// Clicking the warnings badge (`GestureDetector` → `OpenWarningsIntent`) opens the warnings sheet.
#[test]
fn clicking_warnings_opens_warnings_via_gesture_detector() {
    let mut s = page(TWO_WARNINGS, 80);
    s.assert_contains("2 warnings");
    s.click_text("2 warnings");
    s.assert_contains("Warnings · 1 of 2");
    s.assert_contains("First warning");
}

/// Clicking the shortcut overlay's close hint (`GestureDetector` → `CloseShortcutsIntent`) closes
/// the shortcut overlay.
#[test]
fn clicking_close_hint_closes_shortcut_overlay_via_gesture_detector() {
    let mut s = Screen::build(Owner::UiPane)
        .size(80, 24)
        .script(IDLE)
        .open();
    s.type_text("?");
    s.assert_contains("esc close");
    s.click_text("esc close");
    s.assert_absent("esc close");
    s.assert_contains("? for shortcuts");
}

/// `LiveFlash` + `TimedRow` shows a flash from `ScreenStates` and expires it after its duration,
/// restoring the passive hints.
#[test]
fn flash_shows_and_expires_in_timed_state() {
    let mut s = page(IDLE, 60);
    s.assert_contains("? for shortcuts");
    s.feed(FLASH);
    s.assert_contains("Copied to clipboard");
    s.assert_absent("? for shortcuts");
    s.wait(1200);
    s.assert_absent("Copied to clipboard");
    s.assert_contains("? for shortcuts");
}

/// `FooterSlot` swaps `Footer` for `FindBar` on F3 and restores `Footer` on Esc.
#[test]
fn footer_slot_switches_between_find_bar_and_footer() {
    let mut s = page(IDLE, 60);
    s.assert_contains("? for shortcuts");
    s.keys("f3");
    s.assert_contains("Find:");
    s.assert_absent("? for shortcuts");
    s.keys("esc");
    s.assert_absent("Find:");
    s.assert_contains("? for shortcuts");
}

/// `FooterSlot` swaps `Footer` for the Ctrl+R reverse history search row and restores `Footer` on Esc.
#[test]
fn footer_slot_switches_to_ctrl_r_search_and_back() {
    let mut s = page(IDLE, 60);
    s.assert_contains("? for shortcuts");
    s.keys("ctrl+r");
    s.assert_contains("search:");
    s.assert_absent("? for shortcuts");
    s.keys("esc");
    s.assert_absent("search:");
    s.assert_contains("? for shortcuts");
}

/// Clicking bare `⚠ 2` at narrow width (`GestureDetector` pressing `f2`) still opens warnings.
#[test]
fn clicking_bare_warning_count_opens_warnings() {
    let mut s = page(TWO_WARNINGS, 24);
    s.assert_contains("⚠ 2");
    s.assert_absent("f2");
    s.click_text("⚠ 2");
    s.assert_contains("Warnings · 1 of 2");
}

/// `AdaptiveRow::needs_two` matches oracle `passive_hints.rs::desired_rows` at the exact
/// width boundary where compact essential start (`tab to queue`, 12 cells) + 1 gap + compact
/// essential end (`Plan mode`, 9 cells) = 22 cells (plus 3 cells indent/right-clear = 25 cols):
/// 25 cols stays on 1 row, 24 cols opens 2 rows.
#[test]
fn two_row_layout_opens_at_oracle_desired_rows_boundary() {
    let script = format!(
        "{}\n{{\"step\":\"notify\",\"message\":{{\"method\":\"turn/started\",\"params\":{{\"threadId\":\"thread-1\",\"turn\":{{\"id\":\"turn-1\",\"rootTurnId\":null,\"items\":[],\"itemsView\":\"full\",\"status\":\"inProgress\",\"error\":null,\"startedAt\":null,\"completedAt\":null,\"durationMs\":null}}}}}}}}\n",
        PLAN_STATUS.replace(
            r#""items":["model-name","project-name","context-used"]"#,
            r#""items":[]"#,
        )
    );
    let one_row = hints(&script, 25, "later");
    assert_eq!(
        one_row.lines().count(),
        1,
        "25 cols should fit 1 row:\n{one_row}"
    );
    assert!(one_row.contains("tab to queue"));
    assert!(one_row.contains("Plan mode"));

    let two_rows = hints(&script, 24, "later");
    assert_eq!(
        two_rows.lines().count(),
        2,
        "24 cols should open 2 rows:\n{two_rows}"
    );
    assert!(two_rows.contains("Plan mode"));
    assert!(two_rows.contains("tab to queue"));
}
