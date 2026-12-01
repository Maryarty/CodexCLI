//! Live timed lead for the passive footer row (`Lead`): selects `ScreenStates.chat.facts.flash`
//! and `SessionSlice.cloud_switch`, combines with any page hint override (flash > override >
//! cloud), runs one `Timer` (`AppBinding::start_timer`) in `State`, and draws either the lead
//! row (start child with `cut: true` + right `modes` in one `AdaptiveRow`) or `passive_row`.

use std::rc::Rc;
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
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::adaptive_row::{Adaptive, AdaptiveRow, Give};
use crate::widgets::status_line::SEPARATOR;

use super::{indented, live_modes, passive_row, strings};

/// How long a cloud-switch refusal's hint stays (`cloud_switch_wait.rs`: one failure frame).
const CLOUD_BRIEF: Duration = Duration::from_millis(50);

/// The style a flash line is drawn in.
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

fn override_spans<S>(cx: &mut Cx<'_, S>, items: &[(String, String)]) -> Vec<Span> {
    let (tokens, own) = (Tokens::of(cx), strings::of(cx));
    items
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
        .collect()
}

/// Live passive-row wrapper: draws active flash / override / cloud switch with right modes,
/// or falls through to `passive_row`.
#[derive(Clone)]
pub(super) struct Lead {
    pub ui: Rc<ThreadUi>,
    pub hint_override: Option<Vec<(String, String)>>,
    pub static_flash: Option<Flash>,
    pub show_agents: bool,
}

impl PartialEq for Lead {
    fn eq(&self, other: &Lead) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.hint_override == other.hint_override
            && self.static_flash == other.static_flash
            && self.show_agents == other.show_agents
    }
}

impl_widget!(stateless eq Lead);

impl StatelessWidget for Lead {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let flash = self.static_flash.clone().or_else(|| {
            Provider::<ScreenStates>::maybe_of(cx, false)
                .is_some()
                .then(|| {
                    select::<ScreenStates, Option<Flash>, _>(cx, |s| {
                        s.chat.facts.flash().map(Flash::of)
                    })
                })
                .flatten()
        });
        let cloud = Provider::<SessionSlice>::maybe_of(cx, false)
            .is_some()
            .then(|| select::<SessionSlice, Option<CloudSwitch>, _>(cx, |s| s.cloud_switch))
            .flatten();
        LeadView {
            ui: self.ui.clone(),
            hint_override: self.hint_override.clone(),
            flash,
            cloud,
            show_agents: self.show_agents,
        }
        .into()
    }
}

#[derive(Clone)]
struct LeadView {
    ui: Rc<ThreadUi>,
    hint_override: Option<Vec<(String, String)>>,
    flash: Option<Flash>,
    cloud: Option<CloudSwitch>,
    show_agents: bool,
}

impl PartialEq for LeadView {
    fn eq(&self, other: &LeadView) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.hint_override == other.hint_override
            && self.flash == other.flash
            && self.cloud == other.cloud
            && self.show_agents == other.show_agents
    }
}

impl_widget!(stateful eq LeadView);

struct LeadState {
    live_flash: Option<u64>,
    spent_flash: Option<u64>,
    cloud_spent: bool,
    timer: Option<Timer>,
}

#[derive(Clone, PartialEq)]
enum Msg {
    FlashExpired(u64),
    CloudExpired,
}

impl StatefulWidget for LeadView {
    type State = LeadState;

    fn create_state(&self) -> LeadState {
        LeadState {
            live_flash: None,
            spent_flash: None,
            cloud_spent: false,
            timer: None,
        }
    }
}

impl LeadState {
    fn sync_timer(&mut self, w: &LeadView, cx: &mut Cx<'_, Self>) {
        if let Some(flash) = &w.flash {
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
        if w.cloud != Some(CloudSwitch::Failed) {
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
    type Widget = LeadView;
    type Msg = Msg;

    fn init_state(&mut self, w: &LeadView, cx: &mut Cx<'_, Self>) {
        self.sync_timer(w, cx);
    }

    fn did_update_widget(&mut self, _: &LeadView, w: &LeadView, cx: &mut Cx<'_, Self>) {
        self.sync_timer(w, cx);
    }

    fn dispose(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, msg: Msg, _: &LeadView, _: &mut Cx<'_, Self>) -> Rebuild {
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

    fn build(&self, w: &LeadView, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let hint_override = w.hint_override.as_ref();
        let active_flash = w
            .flash
            .as_ref()
            .filter(|f| Some(f.epoch) == self.live_flash);
        let cloud_items = (hint_override.is_none() && !self.cloud_spent)
            .then_some(w.cloud)
            .flatten()
            .map(|switch| {
                let s = chat_strings::of(cx);
                let (label, action) = match switch {
                    CloudSwitch::Connecting => (s.cloud_connecting, ""),
                    CloudSwitch::Failed => (s.cloud_failed, s.cloud_failed_action),
                };
                vec![(label.to_owned(), action.to_owned())]
            });
        let spans = match (active_flash, hint_override.or(cloud_items.as_ref())) {
            (Some(flash), _) => vec![match flash.tone {
                Tone::Plain => Span::new(flash.text.clone()),
                Tone::Error => Span::styled(flash.text.clone(), tokens.error()),
            }],
            (None, Some(items)) => override_spans(cx, items),
            (None, None) => return passive_row(cx, &w.ui, w.show_agents),
        };
        let lead = (!spans.is_empty()).then(|| {
            Adaptive::new(
                [Text::rich_line(spans).into()],
                Give {
                    keep: 200,
                    cut: true,
                    ..Give::default()
                },
            )
            .into()
        });
        let row = AdaptiveRow::new(
            Text::line(SEPARATOR).style(tokens.dim()),
            lead.into_iter().chain(live_modes(&w.ui)),
        );
        indented(cx, row.into())
    }
}
