//! The status row between the transcript and the composer: what the thread's
//! run shows (`StatusSlot`), and the running turn's native spinner and elapsed
//! time (`Activity`, mounted only while the turn runs).

use std::time::Duration;

use rtwk::animation::{AnimatedBuilder, AnimationController};
use rtwk::binding::AppBinding;
use rtwk::layout::{Column, CrossAxisAlignment, Expanded, MainAxisSize, Row, SizedBox};
use rtwk::provider::select;
use rtwk::style::{Attrs, Span};
use rtwk::text::{Text, TextOverflow, TextWrap, segmenter_of};
use rtwk_core::unicode::{BidiClass, bidi_class_of};
use rtwk::{
    AnyWidget, Cx, Key, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget,
};

use codex_tui_core::app::{ConnectionState, Session, SessionSlice};
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::actions::CHAT_INTERRUPT_TURN;
use codex_tui_core::screens::approvals::guardian::Reviewing;
use codex_tui_core::screens::{ScreenStates, chat};
use codex_tui_core::threads::compaction::Running as ActiveCompaction;
use codex_tui_core::threads::{
    Failure, Item, MessagePhase, Notice, ThreadModel, TurnState, WaitStreak,
};

use crate::app::theme;
use crate::l10n::strings as l10n;
use crate::sheets::approvals;
use crate::widgets::dots::dots_spans;
use crate::widgets::measure::{self, Measure};

use super::actions::failure_text;
use super::cells::notice::NoticeCell;
use super::status::{self, Pending, PendingInput, TerminalsLine};

/// What a thread's run looks like to the status row and to the status line:
/// the part of the thread model they read (`select` keeps the widget off every
/// streamed delta).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Run {
    pub id: ThreadId,
    turn: TurnState,
    pub can_interrupt: bool,
    pub read_only: bool,
    transcript_empty: bool,
    /// A streamed complete line or a completed final answer supplies the turn's progress row.
    answer_displaces_status: bool,
    /// The thread's last failure, or the one the chat screen keeps.
    failure: Option<Failure>,
    chat: chat::ThreadPart,
    /// The running turn's reasoning header (`ThreadPart::reasoning_header`), without and with
    /// the raw reasoning: the view picks by `show_raw_agent_reasoning`.
    reasoning: [Option<String>; 2],
    /// The context compaction under way (`ThreadModel::compaction`): the status row's header,
    /// and the timer counts from its start.
    compaction: Option<ActiveCompaction>,
    /// The auto-reviews under way: while one runs they own the row's header and details.
    reviews: Vec<Reviewing>,
    /// Background terminals still running (`ThreadModel::terminals`).
    terminals: usize,
    /// The process the model keeps polling with nothing to write (`ThreadModel::terminal_wait`):
    /// it owns the row's header and details while it lasts.
    wait: Option<WaitStreak>,
    safety_wait: bool,
    /// What the running hooks say once the reveal delay passed (`hook_reveal::Reveal`).
    pub(super) hook: Option<String>,
    /// The user's input that waits: steers, refused steers, the queue, the model's questions.
    pending: bool,
    /// How many questions the model asked that wait.
    pub asking: usize,
}

impl Run {
    pub(super) fn of(thread: &ThreadModel) -> Run {
        let screen_error = thread.screen_slots().chat.error.clone().map(Failure::from);
        let transcript = thread.transcript();
        // A committed stream line follows wire order, even when its display row is older.
        // A completed final answer still follows the last relevant transcript row.
        let answer_displaces_status = if let TurnState::Running(running) = thread.turn()
            && thread.pending_steers().is_empty()
        {
            thread.has_recent_agent_line()
                || (0..transcript.len())
                    .rev()
                    .filter_map(|at| transcript.get(at))
                    .take_while(|(key, _)| key.turn == running.turn)
                    .find(|(_, item)| {
                        !matches!(
                            item,
                            Item::Warning { .. }
                                | Item::LocalWarning(_)
                                | Item::Deprecation { .. }
                                | Item::Note(_)
                                | Item::Status { .. }
                        )
                    })
                    .is_some_and(|(key, item)| {
                        matches!(
                            item,
                            Item::Agent {
                                text,
                                phase: None | Some(MessagePhase::FinalAnswer),
                                questions: None,
                            } if !text.trim_start().is_empty()
                        ) && !transcript.is_agent_streaming(key)
                            && thread.received_item_completion(key)
                    })
        } else {
            false
        };
        let reasoning = match thread.turn() {
            TurnState::Running(running) => [false, true].map(|raw| {
                thread
                    .screen_slots()
                    .chat
                    .reasoning_header(thread.transcript(), &running.turn, raw)
            }),
            TurnState::Idle => [None, None],
        };
        Run {
            id: thread.id().clone(),
            turn: thread.turn().clone(),
            can_interrupt: thread.can_interrupt(),
            read_only: thread.read_only(),
            transcript_empty: transcript.is_empty(),
            answer_displaces_status,
            failure: thread.last_error().cloned().or(screen_error),
            chat: thread.screen_slots().chat.clone(),
            reasoning,
            compaction: thread.compaction().running().cloned(),
            reviews: thread.screen_slots().approvals.reviews.clone(),
            terminals: thread.terminals().len(),
            wait: thread.terminal_wait().cloned(),
            safety_wait: thread.safety().is_waiting(),
            hook: None,
            pending: !Pending::of(thread).is_empty(),
            asking: 0,
        }
    }

    /// The same, with the hooks `hook` says shown in the row.
    pub(super) fn hooked(mut self, hook: Option<String>) -> Run {
        self.hook = hook;
        self
    }

    /// The same, with `count` questions waiting: they keep the preview's group on show.
    pub(super) fn asking(mut self, count: usize) -> Run {
        self.asking = count;
        self.pending |= count > 0;
        self
    }

    pub(super) fn running(&self) -> bool {
        matches!(self.turn, TurnState::Running(_))
    }

    /// A terminal poll owns the row and no other visible turn activity needs motion.
    pub(super) fn wait_only(&self) -> bool {
        self.running()
            && self.wait.is_some()
            && !self.safety_wait
            && self.reviews.is_empty()
            && self.chat.header().is_none()
            && !self.compacting()
            && self.hook.is_none()
    }

    /// The hook line, the background terminals' line or the pending preview
    /// shows above the composer.
    pub(super) fn has_activity_rows(&self) -> bool {
        self.pending || self.terminals > 0 || self.hook.is_some()
    }

    pub(super) fn compacting(&self) -> bool {
        self.compaction.is_some() || self.chat.is_compacting()
    }

    /// The session's failure first, then the thread's last one.
    pub(super) fn failure_of<'a>(&'a self, status: &'a Session) -> Option<&'a Failure> {
        match status {
            Session::Failed(failure) => Some(failure),
            _ => self.failure.as_ref(),
        }
    }

    /// Whether two `Run` snapshots produce the same status-line / title inputs (ignoring
    /// streamed reasoning text, pending previews and transcript-row details).
    pub(super) fn surface_eq(&self, other: &Run) -> bool {
        self.running() == other.running()
            && self.compacting() == other.compacting()
            && self.wait_only() == other.wait_only()
            && self.wait.is_some() == other.wait.is_some()
            && self.failure.is_some() == other.failure.is_some()
            && self.chat.activity == other.chat.activity
    }

    /// The word of the status line's run-state item.
    pub(super) fn word(&self, session: &SessionSlice, reconnecting: bool) -> &'static str {
        self.word_with(matches!(session.status, Session::Failed(_)), reconnecting)
    }

    /// The word of the status line's run-state item, without watching the whole `SessionSlice`.
    pub(super) fn word_with(&self, session_failed: bool, reconnecting: bool) -> &'static str {
        if self.compacting() {
            "Compacting"
        } else if self.running() && self.wait.is_some() {
            "Waiting"
        } else if self.running() {
            match self.chat.activity {
                chat::ActivityPhase::Working => "Working",
                chat::ActivityPhase::Thinking => "Thinking",
            }
        } else if reconnecting {
            "Reconnecting"
        } else if session_failed || self.failure.is_some() {
            "Error"
        } else {
            "Ready"
        }
    }
}

/// The status area above the composer (the oracle's bottom pane flex): the
/// connection lost, the session's or the thread's failure, the session
/// starting, or the running turn's `Activity`; else the hook line and the
/// background terminals' line; a blank row, then the pending preview;
/// nothing when none of them is there (and a one-row gap above the status
/// row once the transcript has rows).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StatusSlot {
    /// What the running hooks say once the reveal delay passed (the page times it).
    pub hook: Option<String>,
}

impl_widget!(stateless eq StatusSlot);

impl StatelessWidget for StatusSlot {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = theme::Tokens::of(cx);
        let strings = l10n::of(cx);
        let session_strings = super::strings::of(cx);
        let status_strings = status::strings::of(cx);
        let composer_strings = super::composer::strings::of(cx);
        let run = select::<ThreadModel, Run, _>(cx, Run::of);
        let asking = {
            let thread = run.id.clone();
            select::<FeatureStates, usize, _>(cx, move |features| {
                features.async_questions.of(&thread).len()
            })
        };
        let run = run.asking(asking).hooked(self.hook.clone());
        let setting_up =
            select::<FeatureStates, bool, _>(cx, |features| features.windows_sandbox.setting_up());
        if run.read_only {
            return SizedBox::shrink().into();
        }
        // `/recap` generating: the oracle's `ThreadRecapLoadingCell` stands at the transcript's tail
        let recapping = {
            let thread = run.id.clone();
            select::<FeatureStates, bool, _>(cx, move |features| features.recap.generating(&thread))
        };
        // `/mcp` asked: the oracle's `McpInventoryLoadingCell` stands there until the answer
        let inventory_loading = {
            let thread = run.id.clone();
            select::<FeatureStates, bool, _>(cx, move |features| {
                features.mcp_inventory.loading(Some(&thread)).is_some()
            })
        };
        let owner = run.id.clone();
        let (backend, now, facts) = select::<ScreenStates, _, _>(cx, move |states| {
            (
                states.agents.owner_of(owner.as_str()),
                states.agents.now,
                states.chat.status.clone(),
            )
        });
        let keymap = crate::keymap::keymap(cx);
        let interrupt = run
            .can_interrupt
            .then(|| crate::keymap::label(&keymap, CHAT_INTERRUPT_TURN))
            .flatten();
        let (reconnecting, session_status, startup_draft) =
            select::<SessionSlice, (bool, Session, bool), _>(cx, move |session| {
                (
                    session.connections.get(&backend) == Some(&ConnectionState::Reconnecting),
                    session.status.clone(),
                    super::transcript_header::startup_draft(session),
                )
            });
        let (spinner, shimmer) = effects(&facts);
        let running = match &run.turn {
            TurnState::Running(running) => Some(running),
            TurnState::Idle => None,
        };
        let compacting = run.compacting();
        let show_raw = select::<ScreenStates, _, _>(cx, |states| states.cells.show_raw_reasoning);
        // the model's own words, once it has any (oracle `restore_reasoning_status_header`)
        let reasoning = run.reasoning[usize::from(show_raw)].clone();
        let review = approvals::review_status(approvals::strings::of(cx), &run.reviews);
        // the empty polls own the row unless a review, a retry or the MCP startup does
        let waiting = run
            .wait
            .as_ref()
            .filter(|_| review.is_none() && run.chat.header().is_none());
        let mut working = false;
        let status: Option<AnyWidget> = if reconnecting {
            Some(
                Text::new(strings.chat.reconnecting)
                    .style(tokens.dim())
                    .into(),
            )
        } else if let Some(failure) = run.failure_of(&session_status) {
            Some(
                Text::new(failure_text(strings, failure))
                    .style(tokens.error())
                    .into(),
            )
        } else if session_status == Session::Starting {
            // the startup draft has no status row of its own: the heading says `loading`
            (!startup_draft).then(|| Text::new(strings.chat.starting).style(tokens.dim()).into())
        } else if setting_up {
            // `show_windows_sandbox_setup_status`: its own header and details, no interrupt, a
            // clock that starts when the setup does (a new key on the run of the setup)
            working = true;
            Some(
                AnyWidget::from(Activity {
                    interrupt: None,
                    spinner,
                    shimmer,
                    header: composer_strings.setup_header.to_string(),
                    details: Some(chat::StatusDetails::new(
                        composer_strings.setup_details.to_string(),
                        chat::STATUS_DETAILS_MAX_LINES,
                    )),
                    inline: None,
                    hook: None,
                    offset_seconds: 0,
                })
                .with_key(Key::value("windows-sandbox-setup")),
            )
        } else if compacting
            || review.is_some()
            || (running.is_some()
                && (!run.answer_displaces_status
                    || run.safety_wait
                    || waiting.is_some()
                    || run.chat.header().is_some()))
        {
            working = true;
            let (spinner, shimmer) = if run.wait_only() {
                (spinner.still(), shimmer.still())
            } else {
                (spinner, shimmer)
            };
            // the compaction has its own clock; the turn's comes back when it is over
            let offset_seconds = run
                .compaction
                .as_ref()
                .map(|compaction| compaction.started_at)
                .or_else(|| running.and_then(|running| running.started_at))
                .filter(|started| *started > 0)
                .map(|started| u64::try_from(now.saturating_sub(started)).unwrap_or(0))
                .unwrap_or(0);
            Some(
                AnyWidget::from(Activity {
                    interrupt,
                    spinner,
                    shimmer,
                    header: review
                        .as_ref()
                        .map(|review| review.header.clone())
                        .or_else(|| run.safety_wait.then(|| strings.chat.working.to_string()))
                        .or_else(|| {
                            run.chat
                                .header()
                                .map(|header| session_strings.status_header(&header))
                        })
                        .or_else(|| waiting.map(|_| status_strings.terminal_wait.to_string()))
                        .or_else(|| (!compacting).then(|| reasoning.clone()).flatten())
                        .unwrap_or_else(|| {
                            if compacting {
                                strings.chat.compacting
                            } else if run.chat.activity == chat::ActivityPhase::Thinking {
                                strings.chat.thinking
                            } else {
                                strings.chat.working
                            }
                            .to_string()
                        }),
                    details: review
                        .as_ref()
                        .map(|review| {
                            chat::StatusDetails::preserved(&review.details, review.max_lines)
                        })
                        .or_else(|| {
                            run.safety_wait.then(|| {
                                chat::StatusDetails::preserved(
                                    super::footer::safety::WAITING,
                                    chat::STATUS_DETAILS_MAX_LINES,
                                )
                            })
                        })
                        .or_else(|| match waiting {
                            // the oracle's `set_status` replaces the details: no command, none
                            Some(wait) => wait
                                .command
                                .as_deref()
                                .map(|command| chat::StatusDetails::preserved(command, 1)),
                            None => run.chat.details().cloned(),
                        })
                        .or_else(|| {
                            compacting.then(|| {
                                chat::StatusDetails::new(
                                    status_strings.compaction_details.to_string(),
                                    chat::STATUS_DETAILS_MAX_LINES,
                                )
                            })
                        }),
                    // the summary rides after the elapsed label while the row is there
                    inline: (run.terminals > 0).then(|| status_strings.terminals(run.terminals)),
                    hook: run.hook.clone(),
                    offset_seconds,
                })
                .with_key(Key::value((
                    run.id.clone(),
                    running.map(|running| running.turn.clone()),
                    run.compaction
                        .as_ref()
                        .map(|compaction| compaction.id.clone()),
                ))),
            )
        } else {
            None
        };
        // the hook line and the terminals' line stand in for a missing activity row
        let hook_line = run.hook.as_deref().filter(|_| !working);
        let terminals_line = run.terminals > 0 && !working;
        if status.is_none()
            && hook_line.is_none()
            && !terminals_line
            && !run.pending
            && !recapping
            && !inventory_loading
        {
            return SizedBox::shrink().into();
        }
        let blank = || -> AnyWidget { SizedBox::new(None, Some(1), None).into() };
        // a window under four rows clips this column under the blank sheet
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .overflow_intended(true)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        if recapping {
            if !run.transcript_empty {
                column = column.child(blank());
            }
            column = column.child(NoticeCell {
                notice: Notice::RecapLoading,
            });
        }
        if inventory_loading {
            if !run.transcript_empty || recapping {
                column = column.child(blank());
            }
            column = column.child(crate::features::mcp_inventory_loading());
        }
        if let Some(status) = status {
            if !run.transcript_empty {
                column = column.child(blank());
            }
            column = column.child(status);
        }
        if let Some(message) = hook_line {
            column = column.child(HookLine {
                message: message.to_string(),
            });
        }
        if terminals_line {
            column = column.child(TerminalsLine);
        }
        // the preview stands apart from the activity above it; with none, the composer's gap row
        // (a blank row, or the reader's control after a blank one) is what separates the activity
        // from the composer (`needs_separator` of the oracle's `ComposerGap`)
        let above = working || hook_line.is_some() || terminals_line;
        if run.pending {
            if above {
                column = column.child(blank());
            }
            column = column.child(PendingInput {
                questions: run.asking > 0,
            });
        }
        column.into()
    }
}

/// Hook activity with no turn row to ride on: `• ` and the message, dim,
/// clipped with an ellipsis (`bottom_pane/hook_status.rs`).
#[derive(Clone, Debug, PartialEq)]
struct HookLine {
    message: String,
}

impl_widget!(stateless eq HookLine);

impl StatelessWidget for HookLine {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let strings = status::strings::of(cx);
        let mut message = self.message.chars();
        let message: String = message
            .next()
            .map(|first| first.to_uppercase().chain(message).collect())
            .unwrap_or_default();
        Text::line(format!("{}{message}", strings.bullet))
            .overflow(TextOverflow::Ellipsis)
            .style(status::dim())
            .into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ActivityEffect {
    Off,
    Still,
    Animated,
}

impl ActivityEffect {
    fn enabled(enabled: bool) -> Self {
        if enabled { Self::Animated } else { Self::Off }
    }

    fn still(self) -> Self {
        if self == Self::Animated {
            Self::Still
        } else {
            self
        }
    }
}

/// The progress bullet and the shimmer of the header: each on its own switch,
/// both under the master switch of the animations (`StatusIndicatorWidget`).
pub(super) fn effects(facts: &chat::StatusFacts) -> (ActivityEffect, ActivityEffect) {
    (
        ActivityEffect::enabled(facts.animations && facts.progress_effect),
        ActivityEffect::enabled(facts.animations && facts.shimmer_effect),
    )
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Activity {
    /// The key shown after the elapsed label (`esc to interrupt`), none while the turn cannot be interrupted.
    pub interrupt: Option<String>,
    pub spinner: ActivityEffect,
    pub shimmer: ActivityEffect,
    pub header: String,
    pub details: Option<chat::StatusDetails>,
    /// The summary after the elapsed label (`N background terminals running ...`).
    pub inline: Option<String>,
    /// What the running hooks say: after the label when it fits, else a row of its own.
    pub hook: Option<String>,
    pub offset_seconds: u64,
}

#[derive(Default)]
pub(super) struct ActivityState {
    elapsed_seconds: u64,
    started: Option<Duration>,
    initial_offset: u64,
    timer: Option<rtwk::binding::Timer>,
    /// The header's sweep (`summary_shimmer`: one second of wave every four), on a terminal whose colours are known.
    shimmer: Option<AnimationController>,
    /// The bullet's pulse (`shimmer_spans`, two seconds a round), on such a terminal.
    pulse: Option<AnimationController>,
    /// The bullet's blink on a terminal without them (`animated_activity_indicator`: 600 ms on, 600 ms off).
    blink: Option<AnimationController>,
}

/// Whether `text` contains a strong RTL character or an Arabic-Indic numeral, matching
/// oracle `text_formatting::contains_rtl_or_arabic_number` (`BidiClass::R | AL | AN`).
/// Per-character shimmer updates break terminal bidi shaping, so bidi-sensitive headers stay
/// static in one span and schedule only the 1s clock tick when no progress bullet animates.
fn contains_rtl_or_arabic_number(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            bidi_class_of(ch as u32),
            BidiClass::R | BidiClass::Al | BidiClass::An
        )
    })
}

impl ActivityState {
    /// A clock that runs round `period` over and over.
    fn spin(period: Duration, cx: &mut Cx<'_, Self>) -> AnimationController {
        let controller = AnimationController::new(cx).with_duration(period);
        AnimationController::repeat(&controller, false, None, cx);
        controller
    }

    /// The clocks the effects need: the header's sweep and the bullet's pulse
    /// where the terminal's colours are known, else the bullet's blink.
    fn configure_clocks(&mut self, w: &Activity, cx: &mut Cx<'_, Self>) {
        let colours = theme::terminal_colors(cx).is_some();
        let spinner = w.spinner == ActivityEffect::Animated;
        let static_bidi = contains_rtl_or_arabic_number(&w.header);
        if !(w.shimmer == ActivityEffect::Animated && colours && !static_bidi) {
            self.shimmer.take().inspect(AnimationController::dispose);
        } else if self.shimmer.is_none() {
            self.shimmer = Some(Self::spin(Duration::from_secs(4), cx));
        }
        if !(spinner && colours) {
            self.pulse.take().inspect(AnimationController::dispose);
        } else if self.pulse.is_none() {
            self.pulse = Some(Self::spin(Duration::from_secs(2), cx));
        }
        if !(spinner && !colours) {
            self.blink.take().inspect(AnimationController::dispose);
        } else if self.blink.is_none() {
            self.blink = Some(Self::spin(Duration::from_millis(1200), cx));
        }
    }

    /// The header: plain; the sweep of `summary_shimmer` while the shimmer is
    /// on (each letter a blend of the terminal's colours, the band brightest),
    /// dim and still where the colours are unknown or the header is bidi-sensitive.
    fn header(&self, w: &Activity, cx: &mut Cx<'_, Self>) -> AnyWidget {
        if w.shimmer == ActivityEffect::Off {
            return Text::line(w.header.clone()).into();
        }
        let colours = theme::terminal_colors(cx);
        if w.shimmer == ActivityEffect::Still || contains_rtl_or_arabic_number(&w.header) {
            let base = colours.map_or_else(status::dim, |(fg, bg)| theme::blended(fg, bg, 0.5));
            return Text::line(w.header.clone()).style(base).into();
        }
        let (Some(animation), Some((fg, bg))) = (&self.shimmer, colours) else {
            return Text::line(w.header.clone()).style(status::dim()).into();
        };
        let seg = segmenter_of(cx);
        // each grapheme cluster with the column its middle is at
        let mut letters: Vec<(String, f64)> = Vec::new();
        let mut column = 0.0;
        for (start, end) in rtwk::render::grapheme_boundaries(&w.header) {
            let cluster = &w.header[start..end];
            let width = seg.width(cluster) as f64;
            letters.push((cluster.to_owned(), column + width / 2.0));
            column += width;
        }
        let extent = column;
        AnimatedBuilder::new(animation.clone(), move |animation, _| {
            const START_DELAY: f64 = 0.6;
            const SWEEP: f64 = 1.0;
            const INTERVAL: f64 = 4.0;
            let half = (extent * 0.1).max(3.0);
            let sweep = (animation.value() * INTERVAL - START_DELAY)
                .rem_euclid(INTERVAL)
                .min(SWEEP);
            let position = sweep / SWEEP * (extent + 2.0 * half) - half;
            let spans: Vec<_> = letters
                .iter()
                .map(|(letter, center)| {
                    let distance = ((center - position).abs() / half).min(1.0);
                    let intensity = 0.5 * (1.0 + (std::f64::consts::PI * distance).cos());
                    let alpha = 0.5 + 0.5 * intensity;
                    Span::styled(letter.clone(), theme::blended(fg, bg, alpha))
                })
                .collect();
            Text::rich_line(spans).into()
        })
        .into()
    }

    /// The activity bullet before the header: steady while waiting, otherwise the
    /// pulse (bold, toward the background) or the blink.
    fn bullet(&self, w: &Activity, cx: &mut Cx<'_, Self>) -> Option<AnyWidget> {
        match w.spinner {
            ActivityEffect::Off => return None,
            ActivityEffect::Still => return Some(Text::line("\u{2022}").into()),
            ActivityEffect::Animated => {}
        }
        if let Some(pulse) = &self.pulse {
            let colours = theme::terminal_colors(cx)?;
            return Some(
                AnimatedBuilder::new(pulse.clone(), move |animation, _| {
                    // `shimmer_spans("•")`: the band's middle ten letters in, 21 steps a round
                    let position = (animation.value() * 21.0).floor();
                    let distance = (10.0 - position).abs();
                    let t = if distance <= 5.0 {
                        0.5 * (1.0 + (std::f64::consts::PI * distance / 5.0).cos())
                    } else {
                        0.0
                    };
                    let (fg, bg) = colours;
                    Text::line("\u{2022}")
                        .style(theme::blended(bg, fg, t * 0.9).attrs(Attrs::BOLD))
                        .into()
                })
                .into(),
            );
        }
        let blink = self.blink.as_ref()?;
        let dim = status::dim();
        Some(
            AnimatedBuilder::new(blink.clone(), move |animation, _| {
                if animation.value() < 0.5 {
                    Text::line("\u{2022}").into()
                } else {
                    Text::line("\u{25e6}").style(dim.clone()).into()
                }
            })
            .into(),
        )
    }
}

impl StatefulWidget for Activity {
    type State = ActivityState;

    fn create_state(&self) -> ActivityState {
        ActivityState::default()
    }
}

impl State for ActivityState {
    type Widget = Activity;
    type Msg = ();

    fn init_state(&mut self, w: &Activity, cx: &mut Cx<'_, Self>) {
        self.initial_offset = w.offset_seconds;
        if let Some(binding) = AppBinding::maybe_of(cx) {
            self.started = binding.ticker().map(|ticker| ticker.now());
            self.timer = Some(binding.start_periodic(Duration::from_secs(1), cx.send(())));
        }
    }

    fn did_update_widget(&mut self, old: &Activity, w: &Activity, cx: &mut Cx<'_, Self>) {
        if old.shimmer != w.shimmer
            || old.spinner != w.spinner
            || contains_rtl_or_arabic_number(&old.header)
                != contains_rtl_or_arabic_number(&w.header)
        {
            self.configure_clocks(w, cx);
        }
    }

    fn did_change_dependencies(&mut self, w: &Activity, cx: &mut Cx<'_, Self>) {
        self.configure_clocks(w, cx);
    }

    fn dispose(&mut self) {
        if let Some(animation) = self.shimmer.take() {
            animation.dispose();
        }
        for controller in [self.blink.take(), self.pulse.take()].into_iter().flatten() {
            controller.dispose();
        }
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, (): (), _w: &Activity, cx: &mut Cx<'_, Self>) -> Rebuild {
        self.elapsed_seconds = self
            .started
            .zip(AppBinding::maybe_of(cx).and_then(|binding| binding.ticker()))
            .map_or(
                self.elapsed_seconds.saturating_add(1),
                |(started, ticker)| ticker.now().saturating_sub(started).as_secs(),
            );
        Rebuild::Yes
    }

    fn build(&self, w: &Activity, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let strings = status::strings::of(cx);
        let elapsed = compact_elapsed(
            self.elapsed_seconds
                .saturating_add(self.initial_offset)
                .max(w.offset_seconds),
        );
        let dim = status::dim();
        // `(0s • esc to interrupt)`, or `(0s)` while the turn cannot be interrupted
        let mut label = Vec::new();
        match &w.interrupt {
            Some(key) => {
                label.push(Span::styled(
                    format!("({elapsed}{}", strings.elapsed_sep),
                    dim.clone(),
                ));
                // the key in the terminal's own foreground, bold (`key_hint`)
                let key_style = match theme::terminal_colors(cx) {
                    Some((fg, _)) => theme::terminal_foreground(fg).attrs(Attrs::BOLD),
                    None => status::bold(),
                };
                label.push(Span::styled(key.clone(), key_style));
                label.push(Span::styled(strings.to_interrupt, dim.clone()));
            }
            None => label.push(Span::styled(
                format!("{}{elapsed}{}", strings.elapsed_open, strings.elapsed_close),
                dim.clone(),
            )),
        }
        if let Some(inline) = &w.inline {
            label.push(Span::styled(strings.inline_sep, dim.clone()));
            label.push(Span::styled(inline.clone(), dim.clone()));
        }
        let header = self.header(w, cx);
        let bullet = self.bullet(w, cx);
        let (spinner, header_text, hook, details) = (
            bullet.is_some(),
            w.header.clone(),
            w.hook.clone(),
            w.details.clone(),
        );
        LayoutBuilder::new(move |cx, constraints| {
            let seg = segmenter_of(cx);
            let width = usize::try_from(constraints.max_width).unwrap_or(0);
            let mut label = label.clone();
            // The hook text rides after the label while the whole row fits, else it
            // moves under it (`StatusIndicator::lines`).
            let mut hook_row = None;
            if let Some(hook) = &hook {
                let indicator = if spinner { 2 } else { 0 };
                let used = indicator
                    + seg.width(&header_text)
                    + 1
                    + label
                        .iter()
                        .map(|span| seg.width(&span.text))
                        .sum::<usize>();
                if used + seg.width(strings.inline_sep) + seg.width(hook) <= width {
                    label.push(Span::styled(strings.inline_sep, dim.clone()));
                    label.push(Span::styled(hook.clone(), dim.clone()));
                } else {
                    hook_row = Some(
                        Text::rich_line(vec![
                            Span::styled(strings.details_prefix, dim.clone()),
                            Span::styled(hook.clone(), dim.clone()),
                        ])
                        .overflow(TextOverflow::Ellipsis),
                    );
                }
            }
            // a window of one column cuts the blank after the bullet: a clip is meant
            let mut line = Row::new().spacing(1).overflow_intended(true);
            if let Some(bullet) = &bullet {
                line = line.child(bullet.clone());
            }
            // the oracle's cut keeps the blank before the `…` (N1); a header (the model's own
            // words) wider than the row is the cut itself: the label is past it
            let room = width.saturating_sub(if spinner { 2 } else { 0 });
            let line = if seg.width(&header_text) > room {
                line.child(Expanded::new(
                    1,
                    Text::rich_line(vec![Span::new(header_text.clone())])
                        .max_lines(Some(1))
                        .overflow(TextOverflow::Ellipsis),
                ))
            } else {
                line.child(header.clone())
                    .child(Expanded::new(1, dots_spans(label)))
            };
            let mut body = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .child(line);
            if let Some(row) = hook_row {
                body = body.child(row);
            }
            if let Some(details) = &details {
                body = body.child(details_rows(strings, details, width, seg));
            }
            body.into()
        })
        .into()
    }
}

/// The lines under the header: `  └ ` before the first row, four columns of
/// indent under it, at most `max_lines` rows, the last ending in `…` when
/// more were cut (`wrapped_details_lines`). `Text` with `max_lines` cuts the
/// last row at the width through the rest of the text instead of at the word
/// boundary (open G74), so when wrapping exceeds `max_lines` we split the first
/// `max_lines` word-wrapped rows and let `Text::line(..).overflow(Ellipsis)`
/// clip the last row with `…`.
fn details_rows(
    strings: &status::strings::Strings,
    details: &chat::StatusDetails,
    width: usize,
    seg: Measure,
) -> AnyWidget {
    let hang = i32::try_from(strings.item_hang.len()).unwrap_or(4);
    let room = width.saturating_sub(strings.item_hang.len()).max(1);
    let mark = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .child(Text::line(strings.details_prefix.trim_end()).style(status::dim()));
    let rows = measure::rows(seg, &details.text, room);
    let body: AnyWidget = if rows.len() <= details.max_lines {
        Text::new(details.text.clone())
            .wrap(TextWrap::Word)
            .style(status::dim())
            .into()
    } else {
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch);
        let kept = details.max_lines.min(rows.len());
        for (idx, row) in rows.iter().take(kept).enumerate() {
            let trimmed = row.trim_end();
            let line = if idx + 1 == kept {
                Text::line(format!("{trimmed}\u{2026}")).overflow(TextOverflow::Ellipsis)
            } else {
                Text::line(trimmed.to_owned()).overflow(TextOverflow::Clip)
            };
            column = column.child(line.style(status::dim()));
        }
        column.into()
    };
    Row::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(SizedBox::new(Some(hang), None, Some(mark.into())))
        .child(Expanded::new(1, body))
        .into()
}

impl_widget!(stateful eq Activity);

// Oracle: status_indicator_widget.rs::fmt_elapsed_compact.
pub(super) fn compact_elapsed(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!(
            "{}h {:02}m {:02}s",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        ),
    }
}
