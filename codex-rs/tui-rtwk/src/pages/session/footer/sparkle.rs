//! The composer's sparkle (oracle `bottom_pane/chat_composer/sparkle.rs` and
//! `sparkle_field.rs`): braille dots that twinkle in the free cells of an
//! empty composer on a fresh Astra thread, for the first fifteen seconds that
//! it is shown, the last of them fading.
//!
//! Flutter writes this as a foreground `CustomPaint` over the composer, a
//! `Ticker` that asks for the next frame while the dots are due, and a
//! controller (`SparkleController`, one per thread in `ThreadUi`) the keys
//! and the page talk to. `Sparkle` is the widget: it wraps the page's
//! composer box, so the dots reach the padding rows and the right margin the
//! way the oracle's whole-area pass does. It reads what is on the surface
//! when it paints (only a blank, unstyled cell with a true-colour background
//! gets a dot) and puts the dots over it, so what is written there never
//! needs to know of them. The frames are a pure function of the elapsed time
//! (`stars`), checked by the unit tests below against the oracle's hash.
//!
//! `build` paints what `judge` last found; `judge` runs where Flutter's controller would be
//! told (`init_state`, `did_change_dependencies`, `did_update_widget`, a message of the
//! controllers it listens to, the tick), so a rebuild without news changes nothing.

use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::{AppBinding, InputListener, Timer};
use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, Listening};
use rtwk::layout::{CellPainter, CustomPaint};
use rtwk::provider::Provider;
use rtwk::text::segmenter_of;
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};
use rtwk_core::canvas::Canvas;
use rtwk_core::input::InputEvent;
use rtwk_core::style::{Attrs, ColorMode};
use rtwk_core::surface::BLANK;

use codex_tui_core::commands::{CommandFlags, ServiceTierCommand};

use crate::app::theme::Rgb;
use crate::app::theme::effort::{Colors, blend, channels, dot_style};
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::composer_sparkle::{Draft, FRAME_TICK, IDLE_FADE, IDLE_TIMEOUT, Phase};

/// The glyphs of the dots (`DOTS`): one or two of the eight braille points.
pub const DOTS: [char; 8] = ['⠁', '⠂', '⠄', '⠈', '⠐', '⠠', '⡀', '⢀'];

/// The dots of the frame `elapsed` into the show, at `visibility`, in a box of
/// `width` by `height` cells: `(x, y, glyph, brightness)` of each, cell by
/// cell (`render_stars` without the surface). The hash is the oracle's, so the
/// same cells twinkle in the same phase.
pub fn stars(
    width: i32,
    height: i32,
    elapsed: Duration,
    visibility: f32,
) -> Vec<(i32, i32, char, f32)> {
    let time = elapsed.as_secs_f32();
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let mut hash = u64::try_from(y).unwrap_or(0) * 65537 + u64::try_from(x).unwrap_or(0);
            hash = (hash ^ (hash >> 16)).wrapping_mul(0x045d_9f3b);
            hash = (hash ^ (hash >> 16)).wrapping_mul(0x045d_9f3b);
            hash ^= hash >> 16;
            if hash % 5 != 0 {
                continue;
            }
            let phase =
                (time / (4.0 + (hash % 31) as f32 / 10.0) + (hash % 997) as f32 / 997.0).fract();
            let brightness = (phase * std::f32::consts::PI).sin().powi(12) * 0.55 * visibility;
            if brightness < 0.04 {
                continue;
            }
            out.push((x, y, DOTS[(hash / 161 % 8) as usize], brightness));
        }
    }
    out
}

/// How visible the dots are `elapsed` into the show: whole, then fading over
/// the last `IDLE_FADE`.
pub fn visibility(elapsed: Duration) -> f32 {
    let fade_start = IDLE_TIMEOUT - IDLE_FADE;
    if elapsed > fade_start {
        (IDLE_TIMEOUT.saturating_sub(elapsed)).as_secs_f32() / IDLE_FADE.as_secs_f32()
    } else {
        1.0
    }
}

/// The dots the show has `elapsed` into it, in a box of `width` by `height`
/// cells whose field starts at column 2 of row 1 with a placeholder of
/// `protected` columns (never a dot's): the field stops moving when the fade
/// begins, and the fade only takes dots away.
pub fn frame(
    width: i32,
    height: i32,
    elapsed: Duration,
    protected: i32,
) -> Vec<(i32, i32, char, f32)> {
    let still = elapsed.min(IDLE_TIMEOUT - IDLE_FADE);
    let protected = protected.min(width - 3);
    stars(width, height, still, visibility(elapsed))
        .into_iter()
        .filter(|&(x, y, _, _)| !(y == 1 && (2..2 + protected).contains(&x)))
        .collect()
}

/// The frame as a painter: the dots over the blank cells of the surface the
/// box's own paint left, but for the placeholder's (protected) and the cursor's.
#[derive(Clone, Debug, PartialEq)]
struct StarPaint {
    elapsed: Duration,
    foreground: Rgb,
    /// The columns the placeholder takes, in the text area.
    protected: i32,
}

impl CellPainter for StarPaint {
    fn paint(&self, canvas: &mut Canvas<'_>, width: i32, height: i32) {
        // `render_sparkle_at`: an area under three rows holds no field
        if width < 4 || height < 3 || canvas.styles().color_mode() != ColorMode::TrueColor {
            return;
        }
        let (ox, oy) = (canvas.origin_x(), canvas.origin_y());
        for (x, y, glyph, brightness) in frame(width, height, self.elapsed, self.protected) {
            let (Ok(ax), Ok(ay)) = (usize::try_from(x + ox), usize::try_from(y + oy)) else {
                continue;
            };
            let surface = canvas.surface();
            if ax >= surface.width() || ay >= surface.height() || surface.cell(ax, ay) != BLANK {
                continue;
            }
            let style = surface.style(ax, ay);
            let styles = canvas.styles();
            let Some(background) = channels(Some(styles.bg_of(style))) else {
                continue;
            };
            if styles.attrs_of(style) != Attrs::NONE {
                continue;
            }
            let pen = dot_style(blend(self.foreground, background, brightness))
                .pen_in(canvas.styles_mut());
            canvas.fill_char(x, y, 1, 1, pen, glyph);
        }
    }

    fn should_repaint(&self, old: &dyn CellPainter) -> bool {
        old.downcast_ref::<Self>().is_none_or(|old| old != self)
    }
}

/// The composer's sparkle: always wraps `child` (so the draft keeps its element
/// and focus) and paints the dots over it while they are due.
#[derive(Clone, PartialEq)]
pub struct Sparkle {
    pub ui: Rc<ThreadUi>,
    /// The composer's focus: the dots show only where typing would land.
    pub focus: FocusNode,
    /// The thread is offered the sparkle (`ThreadPart::sparkle_eligible`).
    pub eligible: bool,
    /// What tells a command being typed from a message: the gates of the slash commands, the
    /// tiers the model adds, and whether the draft is in shell mode. The controller is told
    /// when they arrive (`init_state`) and when they change (`did_update_widget`).
    pub flags: CommandFlags,
    pub tiers: Vec<ServiceTierCommand>,
    pub shell: bool,
    /// Something the page shows hides the dots: the shortcut overlay, a
    /// running turn, the history search.
    pub hidden: bool,
    /// The placeholder: its cells are the field's, never a dot's.
    pub placeholder: &'static str,
    pub child: AnyWidget,
}

impl_widget!(stateful eq Sparkle);

#[derive(Clone, Copy)]
pub enum Msg {
    /// The focus or the sparkle phase moved: ask again.
    Poke,
    /// The composer's text changed: tell the sparkle controller and ask again.
    Text,
    /// The next frame of the dots is due.
    Tick,
    /// The terminal gained or lost window focus (`InputEvent::Focus`).
    TerminalFocus(bool),
}

pub struct SparkleState {
    timer: Option<Timer>,
    poke: Option<Listening>,
    text: Option<Listening>,
    /// The terminal's foreground, the dots' colour (none: it told none and no dot shows).
    foreground: Option<Rgb>,
    /// How long the dots have run as the last `judge` found them, or none while they are not on show:
    /// what `build` paints.
    shown: Option<Duration>,
    /// Whether the terminal window currently holds focus (`set_sparkle_terminal_focus`).
    terminal_focused: bool,
}

impl Default for SparkleState {
    fn default() -> Self {
        Self {
            timer: None,
            poke: None,
            text: None,
            foreground: None,
            shown: None,
            terminal_focused: true,
        }
    }
}

impl SparkleState {
    fn listen(&mut self, w: &Sparkle, cx: &mut Cx<'_, Self>) {
        let poke: Rc<dyn Listenable> = Rc::new(<dyn Listenable>::merge([
            Some(w.ui.sparkle.listenable() as Rc<dyn Listenable>),
            Some(Rc::new(w.focus.clone()) as Rc<dyn Listenable>),
        ]));
        match &mut self.poke {
            Some(listening) => listening.set(&poke),
            None => self.poke = Some(Listening::new(cx, poke, Msg::Poke)),
        }
        let text: Rc<dyn Listenable> = w.ui.composer.text.listenable();
        match &mut self.text {
            Some(listening) => listening.set(&text),
            None => self.text = Some(Listening::new(cx, text, Msg::Text)),
        }
    }

    fn unlisten(&mut self) {
        if let Some(listening) = self.poke.take() {
            listening.cancel();
        }
        if let Some(listening) = self.text.take() {
            listening.cancel();
        }
    }

    fn cancel_timer(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    /// The frame is due `after` from now, unless one is already asked for.
    fn schedule(&mut self, after: Duration, due: Handler<()>, binding: &AppBinding) {
        if self.timer.as_ref().is_some_and(Timer::is_active) {
            return;
        }
        self.timer = Some(binding.start_timer(after, due));
    }
}

impl StatefulWidget for Sparkle {
    type State = SparkleState;

    fn create_state(&self) -> SparkleState {
        SparkleState::default()
    }
}

impl State for SparkleState {
    type Widget = Sparkle;
    type Msg = Msg;

    fn init_state(&mut self, w: &Sparkle, cx: &mut Cx<'_, Self>) {
        w.ui.sparkle.know(w.flags, w.tiers.clone(), w.shell);
        self.listen(w, cx);
    }

    // after `init_state` and whenever the terminal's colour changes: the dots' colour is read
    // here, and the show is judged with it
    fn did_change_dependencies(&mut self, w: &Sparkle, cx: &mut Cx<'_, Self>) {
        self.foreground = Colors::of(cx).fg;
        self.judge(w, cx);
    }

    fn did_update_widget(&mut self, old: &Sparkle, w: &Sparkle, cx: &mut Cx<'_, Self>) {
        w.ui.sparkle.know(w.flags, w.tiers.clone(), w.shell);
        let elsewhere = !Rc::ptr_eq(&old.ui, &w.ui) || old.focus != w.focus;
        if elsewhere {
            self.listen(w, cx);
        }
        // what the show follows of the widget moved: a rebuild of the page with the same news
        // judges nothing and moves no dot
        if elsewhere
            || (old.eligible, old.hidden, old.shell) != (w.eligible, w.hidden, w.shell)
            || old.flags != w.flags
            || old.tiers != w.tiers
        {
            self.judge(w, cx);
        }
    }

    fn dispose(&mut self) {
        self.unlisten();
        self.cancel_timer();
    }

    fn update(&mut self, msg: Msg, w: &Sparkle, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Poke => {
                if let Some(listening) = &self.poke {
                    listening.handled();
                }
            }
            Msg::Text => {
                if let Some(listening) = &self.text {
                    listening.handled();
                }
                // every change of the composer's text, whoever made it: a key, a
                // paste, history, a clear (`note_sparkle_replaced_text`); the
                // history search's own previews are not the draft
                let text = w.ui.composer.text.text();
                w.ui.sparkle
                    .text_changed(&text, w.ui.composer.history.searching());
            }
            Msg::Tick => {
                // the timer that brought it is spent
                self.timer = None;
            }
            Msg::TerminalFocus(focused) => {
                if self.terminal_focused == focused {
                    return Rebuild::No;
                }
                self.terminal_focused = focused;
            }
        }
        self.judge(w, cx);
        Rebuild::Yes
    }

    fn build(&self, w: &Sparkle, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let mut paint = CustomPaint::new();
        if let (Some(elapsed), Some(foreground)) = (self.shown, self.foreground) {
            paint = paint.foreground_painter(StarPaint {
                elapsed,
                foreground,
                protected: i32::try_from(segmenter_of(cx).width(w.placeholder)).unwrap_or(i32::MAX),
            });
        }
        let tell = cx.local_sender();
        let inner = Provider::value(w.ui.sparkle.clone()).child(paint.child(w.child.clone()));
        InputListener::new(inner, move |event| {
            if let InputEvent::Focus(focused) = event {
                tell(Msg::TerminalFocus(*focused));
            }
            false
        })
        .into()
    }
}

impl SparkleState {
    /// What the frame shows (`render_sparkle_at`), judged when something it follows moved (the
    /// widget, the draft, the focus, the terminal's colour, the clock's tick): the dots of the
    /// time since they were first due, or nothing; the next frame is asked for while they are
    /// due. `build` only paints the verdict.
    fn judge(&mut self, w: &Sparkle, cx: &mut Cx<'_, Self>) {
        let sparkle = &w.ui.sparkle;
        let draft = &w.ui.composer.draft;
        let text = w.ui.composer.text.text();
        let searching = w.ui.composer.history.searching();
        sparkle.text_changed(&text, searching);
        sparkle.offer(w.eligible);
        let empty = text.is_empty() && !draft.shell();
        sparkle.settle(&text, empty, searching);
        self.shown = self.due(w, cx, empty);
    }

    /// How long the dots have run, if they are on show now.
    fn due(&mut self, w: &Sparkle, cx: &mut Cx<'_, Self>, empty: bool) -> Option<Duration> {
        let sparkle = &w.ui.sparkle;
        let binding = AppBinding::maybe_of(cx)?;
        let now = binding.clock().now();
        let (since, elapsed) = match sparkle.phase() {
            Phase::Visible(since) => (Some(since), now.saturating_sub(since)),
            Phase::Waiting => (None, Duration::ZERO),
            Phase::Unarmed | Phase::Finished => {
                self.cancel_timer();
                return None;
            }
        };
        if elapsed >= IDLE_TIMEOUT {
            self.cancel_timer();
            sparkle.stop_visible();
            return None;
        }
        if !self.terminal_focused
            || !w.focus.has_focus()
            || w.hidden
            || !empty
            || sparkle.draft() == Draft::Command
            || w.ui.composer.burst.in_burst()
        {
            self.cancel_timer();
            return None;
        }
        // a terminal that told no foreground colour shows nothing
        self.foreground?;
        if since.is_none() {
            sparkle.begin(now);
        }
        let due = cx.map(|()| Msg::Tick);
        self.schedule(FRAME_TICK.min(IDLE_TIMEOUT - elapsed), due, &binding);
        Some(elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cells the oracle's `sparkle_field` snapshot has dotted at time 0
    /// are a pure function of the hash: none of them in the cell 0,0.
    #[test]
    fn the_same_cells_twinkle_at_the_same_phase_every_run() {
        let a = stars(80, 4, Duration::ZERO, 1.0);
        let b = stars(80, 4, Duration::ZERO, 1.0);
        assert_eq!(a, b);
        assert!(!a.is_empty());
        assert!(a.iter().all(|(_, _, glyph, _)| DOTS.contains(glyph)));
    }

    #[test]
    fn a_fade_adds_no_dot_and_the_deadline_leaves_none() {
        let whole = stars(80, 4, Duration::from_secs(14), 1.0);
        let faded = stars(80, 4, Duration::from_secs(14), 0.5);
        assert!(faded.len() <= whole.len());
        for (x, y, _, _) in &faded {
            assert!(whole.iter().any(|(wx, wy, _, _)| (wx, wy) == (x, y)));
        }
        assert!(stars(80, 4, Duration::from_secs(14), 0.0).is_empty());
        assert_eq!(visibility(Duration::from_secs(14)), 1.0);
        assert_eq!(visibility(Duration::from_millis(14_500)), 0.5);
        assert_eq!(visibility(IDLE_TIMEOUT), 0.0);
    }

    /// The oracle's own snapshots, at its own instants: what each of their
    /// rows holds where the box has three rows (`sparkle_tests.rs` draws
    /// them at `now`, 14 s, 14.5 s and 15 s with no tick between).
    const FIELD: &str = include_str!(
        "../../../../../tui/src/bottom_pane/chat_composer/snapshots/codex_tui__bottom_pane__chat_composer__sparkle__tests__sparkle_matches_the_original_starfield_and_protects_the_placeholder_and_cursor.snap"
    );
    const FADE: &str = include_str!(
        "../../../../../tui/src/bottom_pane/chat_composer/snapshots/codex_tui__bottom_pane__chat_composer__sparkle__tests__sparkle_fades_without_adding_dots_and_finishes_by_fifteen_seconds.snap"
    );

    fn oracle_rows(text: &str, label: &str) -> Vec<Vec<char>> {
        let body = text.splitn(3, "---\n").nth(2).expect("snapshot body");
        let body = body.split_once("---\n").map_or(body, |(_, rest)| rest);
        let lines: Vec<&str> = body.lines().collect();
        let at = lines
            .iter()
            .position(|line| *line == label)
            .unwrap_or_else(|| panic!("no row `{label}`"));
        lines[at + 1..at + 4]
            .iter()
            .map(|line| line.chars().collect())
            .collect()
    }

    /// The dots of `frame(width, 3, elapsed, protected)` are the dots of the oracle's
    /// rows, and no other blank cell of those rows holds one.
    fn assert_matches(rows: &[Vec<char>], width: i32, elapsed: Duration, protected: i32) {
        let dots = frame(width, 3, elapsed, protected);
        for (y, row) in rows.iter().enumerate() {
            for x in 0..width {
                let cell = row.get(usize::try_from(x).unwrap()).copied().unwrap_or(' ');
                let ours = dots
                    .iter()
                    .find(|d| (d.0, d.1) == (x, i32::try_from(y).unwrap()))
                    .map(|d| d.2);
                if DOTS.contains(&cell) {
                    assert_eq!(ours, Some(cell), "dot at column {x}, row {y}, {elapsed:?}");
                } else if cell == ' ' {
                    assert_eq!(ours, None, "no dot at column {x}, row {y}, {elapsed:?}");
                }
            }
        }
    }

    #[test]
    fn the_starfield_is_the_oracles_at_its_first_instant() {
        assert_matches(
            &oracle_rows(FIELD, "80 columns, cursor Some((2, 1))"),
            80,
            Duration::ZERO,
            24,
        );
        assert_matches(
            &oracle_rows(FIELD, "40 columns, cursor Some((2, 1))"),
            40,
            Duration::ZERO,
            24,
        );
    }

    #[test]
    fn the_fade_is_the_oracles_at_fourteen_and_a_half_seconds() {
        assert_matches(
            &oracle_rows(FADE, "before fade:"),
            80,
            Duration::from_secs(14),
            24,
        );
        assert_matches(
            &oracle_rows(FADE, "fading:"),
            80,
            Duration::from_millis(14_500),
            24,
        );
        assert_matches(&oracle_rows(FADE, "finished:"), 80, IDLE_TIMEOUT, 24);
    }
}
