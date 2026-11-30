// test root: pages
//! The footer as a composition of indicators (rn-footer): each indicator reads what it says,
//! so a change reaches the one that shows it, and the row gives way by what the indicators
//! name, not by what the footer counts. The frames of the oracle are the shards'
//! (`pane_footer_*`, `chat_status_*`); these are what a shard cannot say: who is built.

use crate::kit::{Owner, Screen};

const IDLE: &str = include_str!("../../src/pages/session/footer/fixtures/footer_idle.jsonl");
const RUNNING: &str = include_str!("../../src/pages/session/footer/fixtures/footer_running.jsonl");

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

/// A tap reaches the form that is shown: the short queue hint queues the draft, the cells where
/// the long one would stand are nobody's.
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
