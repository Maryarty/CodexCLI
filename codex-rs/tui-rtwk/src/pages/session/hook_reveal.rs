//! The 300 ms a hook run is held back before the status row names it (oracle
//! `history_cell/hook_cell.rs` `HOOK_RUN_REVEAL_DELAY`, `HookRunState::PendingReveal`): a hook
//! that is quiet and over sooner never draws, so activity does not flash for work that was
//! effectively instant.
//!
//! In Flutter this is a `Timer` the widget's `State` starts for the next run that is due, and a
//! map from the run to the moment it was first seen. The runs are the thread's
//! (`ThreadModel::running_hooks`, each with a `run` number, so a restart of the same id is a new
//! run with a new delay); the delay is a presentation matter, timed on the app clock (ADR-012:
//! core reads no clock). The oracle's 600 ms linger of a quiet run that has drawn shows nothing
//! (the summary clears on completion) and is not kept.

use std::collections::HashMap;
use std::time::Duration;

use rtwk::binding::{AppBinding, Timer};
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::hooks::{self, RunningHook};

use crate::pages::session::activity::StatusSlot;

/// How long a run runs before it is shown (`HOOK_RUN_REVEAL_DELAY`).
pub(super) const REVEAL_DELAY: Duration = Duration::from_millis(300);

/// The status row: it holds a hook run back until it has run 300 ms.
#[derive(Clone, PartialEq)]
pub(super) struct StatusRow;

impl_widget!(stateful eq StatusRow);

impl StatefulWidget for StatusRow {
    type State = StatusRowState;

    fn create_state(&self) -> StatusRowState {
        StatusRowState::default()
    }
}

/// When each run under way was first seen, and the timer of the next one that is due.
#[derive(Default)]
pub(super) struct StatusRowState {
    seen: HashMap<u32, Duration>,
    /// The moment the timer is due on the app clock, and the timer.
    timer: Option<(Duration, Timer)>,
}

impl StatusRowState {
    fn cancel_timer(&mut self) {
        if let Some((_, timer)) = self.timer.take() {
            timer.cancel();
        }
    }

    /// Records newly seen runs, drops finished ones, and keeps one timer for the earliest pending
    /// run.
    fn sync_runs(&mut self, runs: &[RunningHook], cx: &mut Cx<'_, Self>) {
        let Some(binding) = AppBinding::maybe_of(cx) else {
            self.cancel_timer();
            self.seen.clear();
            return;
        };
        let now = binding.clock().now();
        self.seen
            .retain(|number, _| runs.iter().any(|run| run.run == *number));
        for run in runs {
            self.seen.entry(run.run).or_insert(now);
        }
        let next = runs
            .iter()
            .filter_map(|run| self.seen.get(&run.run).map(|first| *first + REVEAL_DELAY))
            .filter(|at| *at > now)
            .min();
        if self.timer.as_ref().map(|(at, _)| *at) == next {
            return;
        }
        self.cancel_timer();
        if let Some(at) = next {
            self.timer = Some((at, binding.start_timer(at.saturating_sub(now), cx.send(()))));
        }
    }
}

impl State for StatusRowState {
    type Widget = StatusRow;
    type Msg = ();

    fn did_change_dependencies(&mut self, _: &StatusRow, cx: &mut Cx<'_, Self>) {
        let runs = select::<ThreadModel, Vec<RunningHook>, _>(cx, |t| t.running_hooks().to_vec());
        self.sync_runs(&runs, cx);
    }

    fn dispose(&mut self) {
        self.cancel_timer();
    }

    fn update(&mut self, (): (), _: &StatusRow, cx: &mut Cx<'_, Self>) -> Rebuild {
        let runs = read::<ThreadModel, _>(cx).running_hooks().to_vec();
        self.sync_runs(&runs, cx);
        Rebuild::Yes
    }

    fn build(&self, _: &StatusRow, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let thread = read::<ThreadModel, _>(cx);
        let runs = thread.running_hooks();
        let hook = match AppBinding::maybe_of(cx) {
            // no app clock to time it on (a bare widget tree): nothing is held back
            None => hooks::summary(runs),
            Some(binding) => {
                let now = binding.clock().now();
                let shown = runs.iter().filter(|run| {
                    self.seen
                        .get(&run.run)
                        .is_some_and(|first| now.saturating_sub(*first) >= REVEAL_DELAY)
                });
                hooks::summary(shown)
            }
        };
        StatusSlot { hook }.into()
    }
}
