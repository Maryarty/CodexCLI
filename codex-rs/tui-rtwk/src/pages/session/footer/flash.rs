//! The footer's timed notices:
//! - timed flash (oracle `chat_composer/footer_state.rs` `show_footer_flash`, `flash_visible`):
//!   a line that takes the footer's left side for some seconds and then gives it back (to the
//!   hint override, else the passive hints);
//! - cloud-switch hint (oracle `cloud_switch_wait.rs`): `Connecting to Cloud…` while Cloud
//!   prepares the destination, and `Cloud conversation did not open · draft kept` for 50 ms
//!   after a refusal.
//!
//! Flutter writes both as a `SnackBar` with a `duration`: the owner raises a fact, the widget's
//! `State` keeps the `Timer` and selects its own slice so neither rebuilds the page.

use std::time::Duration;

use rtwk::binding::{AppBinding, Timer};
use rtwk::provider::{Provider, select};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::app::{CloudSwitch, SessionSlice};
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat::facts::{FlashTone, Flashed};

use crate::pages::session::strings as chat_strings;

use super::{Footer, FooterBody};

/// How long a cloud-switch refusal's hint stays: the oracle draws it for the one frame of the
/// failure, and the error is on screen with the next (`cloud_switch_wait.rs`).
const CLOUD_BRIEF: Duration = Duration::from_millis(50);

/// The style the flash line is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The terminal's own text style (`Line::from("..")`).
    Plain,
    /// A refusal (`.red()`).
    Error,
}

/// A line the footer shows for `lasts`; `epoch` tells one showing from the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flash {
    pub text: String,
    pub tone: Tone,
    pub epoch: u64,
    pub lasts: Duration,
}

impl Flash {
    /// The flash the facts hold (`facts::Ev::Flash`): the showing's number is the epoch the
    /// timer is started by.
    pub fn of(flashed: &Flashed) -> Flash {
        Flash {
            text: flashed.line.text.clone(),
            tone: match flashed.line.tone {
                FlashTone::Plain => Tone::Plain,
                FlashTone::Error => Tone::Error,
            },
            epoch: flashed.showing,
            lasts: Duration::from_millis(flashed.line.millis),
        }
    }
}

/// Self-selecting live flash wrapper for the Session Page: selects `ScreenStates.chat.facts.flash`
/// directly so a flash never rebuilds the page, and hands it to [`TimedRow`].
#[derive(Clone, PartialEq)]
pub(super) struct LiveFlash {
    pub body: FooterBody,
}

impl_widget!(stateless eq LiveFlash);

impl StatelessWidget for LiveFlash {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let flash = Provider::<ScreenStates>::maybe_of(cx, false).and_then(|_| {
            select::<ScreenStates, Option<Flash>, _>(cx, |s| s.chat.facts.flash().map(Flash::of))
        });
        TimedRow {
            flash,
            body: self.body.clone(),
            cloud: true,
        }
        .into()
    }
}

/// A footer body that lets its flash run out via a `Timer` in `State`, falling back to
/// [`CloudHint`] (in SessionPage) or the plain [`FooterBody`].
#[derive(Clone, PartialEq)]
pub(super) struct TimedRow {
    pub flash: Option<Flash>,
    pub body: FooterBody,
    pub cloud: bool,
}

impl_widget!(stateful eq TimedRow);

/// Which flash is on, and the timer that ends it.
pub(super) struct TimedRowState {
    live: Option<u64>,
    spent: Option<u64>,
    timer: Option<Timer>,
}

/// The timer fired for the flash of this epoch.
#[derive(Clone, PartialEq)]
pub(super) enum Msg {
    Expired(u64),
}

impl StatefulWidget for TimedRow {
    type State = TimedRowState;

    fn create_state(&self) -> TimedRowState {
        TimedRowState {
            live: None,
            spent: None,
            timer: None,
        }
    }
}

impl TimedRowState {
    /// Starts the timer of a flash not seen before.
    fn arm(&mut self, w: &TimedRow, cx: &mut Cx<'_, Self>) {
        let Some(flash) = &w.flash else {
            return;
        };
        let epoch = flash.epoch;
        if self.live == Some(epoch) || self.spent == Some(epoch) {
            return;
        }
        if let Some(old) = self.timer.take() {
            old.cancel();
        }
        self.live = Some(epoch);
        if let Some(binding) = AppBinding::maybe_of(cx) {
            self.timer =
                Some(binding.start_timer(flash.lasts, cx.map(move |()| Msg::Expired(epoch))));
        }
    }
}

impl State for TimedRowState {
    type Widget = TimedRow;
    type Msg = Msg;

    fn init_state(&mut self, w: &TimedRow, cx: &mut Cx<'_, Self>) {
        self.arm(w, cx);
    }

    fn did_update_widget(&mut self, _: &TimedRow, w: &TimedRow, cx: &mut Cx<'_, Self>) {
        self.arm(w, cx);
    }

    fn dispose(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, msg: Msg, _: &TimedRow, _: &mut Cx<'_, Self>) -> Rebuild {
        let Msg::Expired(epoch) = msg;
        if self.live == Some(epoch) {
            self.live = None;
            self.spent = Some(epoch);
            self.timer = None;
        }
        Rebuild::Yes
    }

    fn build(&self, w: &TimedRow, _: &mut Cx<'_, Self>) -> AnyWidget {
        let active_flash = w
            .flash
            .as_ref()
            .filter(|flash| Some(flash.epoch) == self.live)
            .cloned();
        if let Some(flash) = active_flash {
            let mut body = w.body.clone();
            body.flash = Some(flash);
            return body.into();
        }
        if w.cloud {
            CloudHint {
                body: w.body.clone(),
            }
            .into()
        } else {
            w.body.clone().into()
        }
    }
}

/// Self-selecting cloud-switch footer indicator (`SessionSlice::cloud_switch`): shows
/// `Connecting to Cloud…` while connecting, or `Cloud conversation did not open · draft kept`
/// for 50 ms after a refusal, when no higher-priority hint override is present.
#[derive(Clone, PartialEq)]
struct CloudHint {
    body: FooterBody,
}

impl_widget!(stateless eq CloudHint);

impl StatelessWidget for CloudHint {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let switch = Provider::<SessionSlice>::maybe_of(cx, false)
            .and_then(|_| select::<SessionSlice, Option<CloudSwitch>, _>(cx, |s| s.cloud_switch));
        let Some(switch) = switch else {
            return self.body.clone().into();
        };
        let strings = chat_strings::of(cx);
        let (label, action, brief) = match switch {
            CloudSwitch::Connecting => (strings.cloud_connecting, "", false),
            CloudSwitch::Failed => (strings.cloud_failed, strings.cloud_failed_action, true),
        };
        CloudHintTimer {
            body: self.body.clone(),
            items: vec![(label.to_owned(), action.to_owned())],
            brief,
        }
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct CloudHintTimer {
    body: FooterBody,
    items: Vec<(String, String)>,
    brief: bool,
}

impl_widget!(stateful eq CloudHintTimer);

struct CloudHintTimerState {
    spent: bool,
    timer: Option<Timer>,
}

#[derive(Clone, PartialEq)]
enum CloudMsg {
    Expired,
}

impl StatefulWidget for CloudHintTimer {
    type State = CloudHintTimerState;

    fn create_state(&self) -> CloudHintTimerState {
        CloudHintTimerState {
            spent: false,
            timer: None,
        }
    }
}

impl CloudHintTimerState {
    fn arm(&mut self, w: &CloudHintTimer, cx: &mut Cx<'_, Self>) {
        if !w.brief {
            self.stop();
            return;
        }
        if self.spent || self.timer.is_some() {
            return;
        }
        if let Some(binding) = AppBinding::maybe_of(cx) {
            self.timer = Some(binding.start_timer(CLOUD_BRIEF, cx.map(|()| CloudMsg::Expired)));
        }
    }

    fn stop(&mut self) {
        self.spent = false;
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }
}

impl State for CloudHintTimerState {
    type Widget = CloudHintTimer;
    type Msg = CloudMsg;

    fn init_state(&mut self, w: &CloudHintTimer, cx: &mut Cx<'_, Self>) {
        self.arm(w, cx);
    }

    fn did_update_widget(&mut self, _: &CloudHintTimer, w: &CloudHintTimer, cx: &mut Cx<'_, Self>) {
        self.arm(w, cx);
    }

    fn dispose(&mut self) {
        self.stop();
    }

    fn update(&mut self, msg: CloudMsg, _: &CloudHintTimer, _: &mut Cx<'_, Self>) -> Rebuild {
        let CloudMsg::Expired = msg;
        self.spent = true;
        self.timer = None;
        Rebuild::Yes
    }

    fn build(&self, w: &CloudHintTimer, _: &mut Cx<'_, Self>) -> AnyWidget {
        let mut body = w.body.clone();
        if !(w.brief && self.spent) && body.hint_override.is_none() {
            body.hint_override = Some(w.items.clone());
        }
        body.into()
    }
}

/// Compatibility wrapper for standalone composer harnesses (`composer/alone.rs`): lets
/// `footer.flash` run out via [`TimedRow`].
#[derive(Clone, PartialEq)]
pub struct Timed {
    pub footer: Footer,
}

impl_widget!(stateless eq Timed);

impl StatelessWidget for Timed {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let mut body = FooterBody::from_legacy(&self.footer);
        let flash = body.flash.take();
        TimedRow {
            flash,
            body,
            cloud: false,
        }
        .into()
    }
}
