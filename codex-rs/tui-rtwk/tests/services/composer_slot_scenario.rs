//! PTY scenario runner for `tests/scenarios/composer_slot.jsonl` (mirrors `tests/scenarios/main.rs`
//! while `tests/scenarios/main.rs` is held by another slice's claim area).
#![allow(clippy::disallowed_methods)]

#[path = "../support/mod.rs"]
mod support;

use std::path::Path;

use support::backend;
use support::run::{Outcome, Side, SideRun, differences, report_dir, run_both, run_side};
use support::script::{Scenario, parse};

fn load(name: &str) -> Scenario {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/scenarios")
        .join(format!("{name}.jsonl"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn oracle_alone(name: &str) -> SideRun {
    let scn = load(name);
    let exe = backend::binary("oracle").unwrap_or_else(|e| panic!("{e}"));
    let run = run_side(&scn, Side::Oracle, &exe).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        run.notes.is_empty() && run.checkpoint_notes.is_empty(),
        "oracle notes: {:#?} {:#?}\nscreens in {}",
        run.notes,
        run.checkpoint_notes,
        report_dir(name).display()
    );
    assert!(
        run.ended_early.is_none(),
        "the oracle ended early: {:?}",
        run.ended_early
    );
    run
}

#[test]
#[ignore = "pty scenario: run with `~/.cache/rtwk/acargo nextest run --run-ignored only --test shell -E 'test(composer_slot_)'`"]
fn composer_slot_oracle() {
    let run = oracle_alone("composer_slot");
    assert_eq!(run.exit_code, Some(0));
}

#[test]
#[ignore = "pty scenario: run with `~/.cache/rtwk/acargo nextest run --run-ignored only --test shell -E 'test(composer_slot_)'`"]
fn composer_slot_oracle_is_stable() {
    let scn = load("composer_slot");
    let exe = backend::binary("oracle").unwrap_or_else(|e| panic!("{e}"));
    let first = run_side(&scn, Side::Oracle, &exe).unwrap_or_else(|e| panic!("{e}"));
    let second = run_side(&scn, Side::Oracle, &exe).unwrap_or_else(|e| panic!("{e}"));
    let failures = differences(&scn, &first, &second).failures(true);
    assert!(
        failures.is_empty(),
        "composer_slot: two oracle runs differ:\n{}",
        failures.join("\n")
    );
}

#[test]
#[ignore = "pty scenario: run with `~/.cache/rtwk/acargo nextest run --run-ignored only --test shell -E 'test(composer_slot_)'`"]
fn composer_slot_parity() {
    let scn = load("composer_slot");
    match run_both(&scn).unwrap_or_else(|e| panic!("{e}")) {
        Outcome::Skipped(why) => eprintln!("SKIPPED composer_slot: {why}"),
        Outcome::Compared(report) => {
            for gap in report.expected_gaps() {
                eprintln!("EXPECTED GAP composer_slot {gap}");
            }
            let strict = std::env::var_os("SCENARIO_STRICT").is_some_and(|v| v != "0");
            let failures = report.failures(strict);
            assert!(
                failures.is_empty(),
                "composer_slot: oracle and codex-rtwk differ:\n{}\nboth screens in {}",
                failures.join("\n"),
                report_dir("composer_slot").display()
            );
        }
    }
}
