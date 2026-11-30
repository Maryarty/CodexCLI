//! One timed lead widget for the footer (`Lead`): selects live flashes
//! (`ScreenStates.chat.facts.flash`) and cloud-switch hints (`SessionSlice.cloud_switch`),
//! combines them with an optional page override (flash > override > cloud), runs one
//! `Timer` (`AppBinding::start_timer`) in `State`, and draws either the lead row (start child
//! with `.cut()` + right modes in one `AdaptiveRow`) or its `child`.

use std::time::Duration;

use rtwk::binding::{AppBinding, Timer};
use rtwk::provider::{Provider, select};
use rtwk::style::Span;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::app::{CloudSwitch, SessionSlice};
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::chat::facts::{FlashTone, Flashed};

use crate::app::theme::Tokens;
use crate::pages::session::strings as chat_strings;
use crate::widgets::adaptive_row::{Adaptive, AdaptiveRow};
use crate::widgets::status_line::SEPARATOR;

use super::{Footer, Line, indented, strings};

/// How long a cloud-switch refusal's hint stays (`cloud_switch_wait.rs`: one failure frame).
const CLOUD_BRIEF: Duration = Duration::from_millis(50);

/// The style the flash line is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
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

/// Selects live flash + cloud switch, combines with `hint_override`, runs one `Timer` in `State`,
/// and returns either the lead row (start child `.cut()` + end `modes`) or `child`.
#[derive(Clone, PartialEq)]
pub(super) struct Lead {
    pub hint_override: Option<Vec<(String, String)>>,
    pub explicit_flash: Option<Flash>,
    pub live: bool,
    pub modes: Vec<AnyWidget>,
    pub child: AnyWidget,
}

impl_widget!(stateful eq Lead);

pub(super) struct LeadState {
    flash: Option<Flash>,
    cloud: Option<CloudSwitch>,
    live_flash: Option<u64>,
    spent_flash: Option<u64>,
    cloud_spent: bool,
    timer: Option<Timer>,
}

#[derive(Clone, PartialEq)]
pub(super) enum Msg {
    FlashExpired(u64),
    CloudExpired,
}

impl StatefulWidget for Lead {
    type State = LeadState;

    fn create_state(&self) -> LeadState {
        LeadState {
            flash: None,
            cloud: None,
            live_flash: None,
            spent_flash: None,
            cloud_spent: false,
            timer: None,
        }
    }
}

impl LeadState {
    fn sync(&mut self, w: &Lead, cx: &mut Cx<'_, Self>) {
        self.flash = w.explicit_flash.clone().or_else(|| {
            (w.live && Provider::<ScreenStates>::maybe_of(cx, false).is_some())
                .then(|| {
                    select::<ScreenStates, Option<Flash>, _>(cx, |s| {
                        s.chat.facts.flash().map(Flash::of)
                    })
                })
                .flatten()
        });
        self.cloud = (w.live && Provider::<SessionSlice>::maybe_of(cx, false).is_some())
            .then(|| select::<SessionSlice, Option<CloudSwitch>, _>(cx, |s| s.cloud_switch))
            .flatten();
        if let Some(flash) = &self.flash {
            let epoch = flash.epoch;
            if self.live_flash != Some(epoch) && self.spent_flash != Some(epoch) {
                if let Some(old) = self.timer.take() {
                    old.cancel();
                }
                self.live_flash = Some(epoch);
                if let Some(binding) = AppBinding::maybe_of(cx) {
                    self.timer = Some(
                        binding
                            .start_timer(flash.lasts, cx.map(move |()| Msg::FlashExpired(epoch))),
                    );
                }
            }
            return;
        }
        if self.cloud != Some(CloudSwitch::Failed) {
            self.cloud_spent = false;
            if self.live_flash.is_none()
                && let Some(old) = self.timer.take()
            {
                old.cancel();
            }
            return;
        }
        if self.live_flash.is_none()
            && !self.cloud_spent
            && self.timer.is_none()
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            self.timer = Some(binding.start_timer(CLOUD_BRIEF, cx.map(|()| Msg::CloudExpired)));
        }
    }
}

impl State for LeadState {
    type Widget = Lead;
    type Msg = Msg;

    fn did_change_dependencies(&mut self, w: &Lead, cx: &mut Cx<'_, Self>) {
        self.sync(w, cx);
    }

    fn did_update_widget(&mut self, _: &Lead, w: &Lead, cx: &mut Cx<'_, Self>) {
        self.sync(w, cx);
    }

    fn dispose(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, msg: Msg, _: &Lead, _: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::FlashExpired(epoch) if self.live_flash == Some(epoch) => {
                self.live_flash = None;
                self.spent_flash = Some(epoch);
                self.timer = None;
            }
            Msg::CloudExpired => {
                self.cloud_spent = true;
                self.timer = None;
            }
            Msg::FlashExpired(_) => {}
        }
        Rebuild::Yes
    }

    fn build(&self, w: &Lead, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let own = strings::of(cx);
        let active_flash = self
            .flash
            .as_ref()
            .filter(|f| Some(f.epoch) == self.live_flash);
        let cloud_items = (w.hint_override.is_none() && !self.cloud_spent)
            .then_some(self.cloud)
            .flatten()
            .map(|switch| {
                let s = chat_strings::of(cx);
                let (label, action) = match switch {
                    CloudSwitch::Connecting => (s.cloud_connecting, ""),
                    CloudSwitch::Failed => (s.cloud_failed, s.cloud_failed_action),
                };
                vec![(label.to_owned(), action.to_owned())]
            });
        let spans = match (
            active_flash,
            w.hint_override.as_ref().or(cloud_items.as_ref()),
        ) {
            (Some(flash), _) => vec![match flash.tone {
                Tone::Plain => Span::new(flash.text.clone()),
                Tone::Error => Span::styled(flash.text.clone(), tokens.error()),
            }],
            (None, Some(items)) => items
                .iter()
                .enumerate()
                .flat_map(|(index, (key, label))| {
                    let between = (index > 0).then(|| Span::styled(SEPARATOR, tokens.dim()));
                    let what = [own.key_gap, label.as_str()].concat();
                    between.into_iter().chain([
                        Span::styled(key.clone(), tokens.bold()),
                        Span::styled(what, tokens.dim()),
                    ])
                })
                .collect(),
            (None, None) => return w.child.clone(),
        };
        let lead = (!spans.is_empty()).then(|| {
            Adaptive::new([Text::rich_line(spans).into()])
                .keep(200)
                .cut()
                .into()
        });
        let row = AdaptiveRow::new(
            Text::line(SEPARATOR).style(tokens.dim()),
            lead.into_iter().chain(w.modes.clone()),
        );
        indented(cx, row.into())
    }
}

/// Compatibility wrapper for `composer/alone.rs` (owned by `sp-composer`); migrates once
/// `sp-composer` lands.
#[derive(Clone, PartialEq)]
pub struct Timed {
    pub footer: Footer,
}

impl_widget!(stateless eq Timed);

impl StatelessWidget for Timed {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let mut plain = self.footer.clone();
        let explicit_flash = plain.flash.take();
        let hint_override = plain.hint_override.take();
        let modes = if plain.line == Line::Passive {
            plain.compat_modes()
        } else {
            Vec::new()
        };
        Lead {
            hint_override,
            explicit_flash,
            live: false,
            modes,
            child: plain.into(),
        }
        .into()
    }
}
