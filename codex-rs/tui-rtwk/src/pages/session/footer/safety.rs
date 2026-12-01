//! Session-owned menus for a live safety check and a stopped conversation.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use rtwk::focus::{Focus, FocusNode, FocusScope};
use rtwk::foundation::{Listening, ValueNotifier};
use rtwk::layout::{Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, Padding, SizedBox};
use rtwk::overlay::show_dialog;
use rtwk::provider::{Provider, read, select};
use rtwk::style::{Span, Style};
use rtwk::text::{Text, TextWrap};
use rtwk::{AnyWidget, Cx, Handler, Key, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::SessionSlice;
use codex_tui_core::commands::{SessionIntent, SlashCommand, Target};
use codex_tui_core::features::{FeatureStates, daybreak_of};
use codex_tui_core::ids::{ThreadId, TurnId};
use codex_tui_core::keymap::{actions, fixed};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, chat, transcript::PagerDoc};
use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::composer::composer_state;
use codex_tui_core::threads::safety::{Domain, Offer, RetryOffer, Review, ReviewId, Verb};

use crate::app::{theme::Tokens, view::Hs};
use crate::pages::session::thread_ui::ThreadUi;
use crate::pages::session::{open::open, transcript::pager};
use crate::widgets::options::{OptionStyles, Options, RichRow};

#[path = "safety/strings.rs"]
mod strings;

pub(in crate::pages::session) use strings::WAITING;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Check {
    turn: TurnId,
    revision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Surface {
    Waiting {
        check: Check,
        retry: Option<RetryOffer>,
    },
    ConfirmRetry {
        check: Check,
        offer: RetryOffer,
    },
    Retrying,
    EnableDaybreak(TurnId),
    Recourse {
        offer: Offer,
        can_enable: bool,
        can_give_feedback: bool,
    },
    Precaution(Option<ReviewId>),
    Findings {
        review: ReviewId,
        can_continue: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    OfferRetry,
    KeepWaiting,
    StopAndRetry,
    Dismiss,
    Learn,
    Review,
    Acknowledge,
    Back,
    New,
    Agents,
    Resume,
    EnableDaybreak,
    CloseRefusal,
    ReviewRewrite(usize),
    GiveFeedback,
}

impl Action {
    fn label(self, surface: &Surface) -> &str {
        match self {
            Self::OfferRetry => strings::RETRY,
            Self::KeepWaiting => strings::KEEP_WAITING,
            Self::StopAndRetry => strings::STOP_AND_RETRY,
            Self::Dismiss => strings::DISMISS,
            Self::Learn => strings::LEARN,
            Self::Review => strings::REVIEW,
            Self::Acknowledge => strings::ACKNOWLEDGE,
            Self::Back => strings::BACK,
            Self::New => strings::NEW,
            Self::Agents => strings::AGENTS,
            Self::Resume => strings::RESUME,
            Self::EnableDaybreak => strings::ENABLE_DAYBREAK,
            Self::CloseRefusal => strings::NOT_NOW,
            Self::ReviewRewrite(index) => match surface {
                Surface::Recourse { offer, .. } => offer
                    .suggestions
                    .get(index)
                    .map_or("", |(label, _)| label.as_str()),
                _ => "",
            },
            Self::GiveFeedback => strings::GIVE_FEEDBACK,
        }
    }
}

impl Surface {
    fn actions(&self) -> Cow<'static, [Action]> {
        use Action::*;
        let actions: &'static [Action] = match self {
            Self::Waiting { retry: Some(_), .. } => &[OfferRetry, Dismiss, Learn],
            Self::Waiting { .. } => &[Dismiss, Learn],
            Self::ConfirmRetry { .. } => &[KeepWaiting, StopAndRetry],
            Self::Retrying => &[],
            Self::EnableDaybreak(_) => &[EnableDaybreak, CloseRefusal],
            Self::Recourse {
                offer,
                can_enable,
                can_give_feedback,
            } => {
                return (0..offer.suggestions.len())
                    .map(ReviewRewrite)
                    .chain(can_enable.then_some(EnableDaybreak))
                    .chain(can_give_feedback.then_some(GiveFeedback))
                    .collect::<Vec<_>>()
                    .into();
            }
            Self::Precaution(Some(_)) => &[Review, Agents, New, Resume],
            Self::Precaution(_) => &[New, Agents, Resume],
            Self::Findings { .. } => &[Acknowledge, Back],
        };
        actions.into()
    }

    fn refusal_turn(&self) -> Option<&TurnId> {
        match self {
            Self::EnableDaybreak(turn) => Some(turn),
            Self::Recourse { offer, .. } => Some(&offer.turn),
            _ => None,
        }
    }
}

/// Keeps dismissed safety refusals per thread in widget `State` above the session page so a
/// dismissal survives switching threads and returning.
pub(in crate::pages::session) fn scope(child: AnyWidget) -> AnyWidget {
    RefusalScope { child }.into()
}

#[derive(Clone, PartialEq)]
struct RefusalScope {
    child: AnyWidget,
}

impl_widget!(stateful eq RefusalScope);

impl StatefulWidget for RefusalScope {
    type State = RefusalScopeState;

    fn create_state(&self) -> RefusalScopeState {
        RefusalScopeState {
            dismissals: RefusalDismissals::default(),
        }
    }
}

#[derive(Clone)]
struct RefusalDismissals(Rc<ValueNotifier<HashMap<ThreadId, TurnId>>>);

impl Default for RefusalDismissals {
    fn default() -> Self {
        Self(Rc::new(ValueNotifier::new(HashMap::new())))
    }
}

impl RefusalDismissals {
    fn get(&self, thread: &ThreadId) -> Option<TurnId> {
        self.0.with(|map| map.get(thread).cloned())
    }

    fn dismiss(&self, thread: ThreadId, turn: TurnId) {
        self.0.update(|map| {
            map.insert(thread, turn);
        });
    }

    fn dispose(&self) {
        self.0.dispose();
    }
}

impl PartialEq for RefusalDismissals {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

struct RefusalScopeState {
    dismissals: RefusalDismissals,
}

impl State for RefusalScopeState {
    type Widget = RefusalScope;
    type Msg = ();

    fn dispose(&mut self) {
        self.dismissals.dispose();
    }

    fn build(&self, w: &RefusalScope, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        Provider::value(self.dismissals.clone())
            .update_should_notify(|_, _| false)
            .child(w.child.clone())
            .into()
    }
}

pub(in crate::pages::session) fn slot(
    ui: &Rc<ThreadUi>,
    _composer_focus: FocusNode,
    child: AnyWidget,
) -> AnyWidget {
    // The first thread inherits the provisional composer's controllers.
    let key = Key::object(ui);
    AnyWidget::from(Slot {
        child,
        ui: ui.clone(),
    })
    .with_key(key)
}

#[derive(Clone, PartialEq)]
struct Slot {
    child: AnyWidget,
    ui: Rc<ThreadUi>,
}

#[derive(Default)]
struct SlotState {
    dismissed: Option<Check>,
    local_dismissed_refusal: Option<TurnId>,
    confirming: Option<RetryOffer>,
    viewed: Option<ReviewId>,
    stopped: bool,
    dismissals: Option<Listening>,
}

impl StatefulWidget for Slot {
    type State = SlotState;

    fn create_state(&self) -> Self::State {
        SlotState::default()
    }
}

impl_widget!(stateful eq Slot);

#[derive(Clone, PartialEq)]
struct Facts {
    thread: ThreadId,
    check: Option<Check>,
    retry: Option<RetryOffer>,
    retrying: bool,
    daybreak: Option<TurnId>,
    recourse: Option<Offer>,
    // Outer Option: this chat is stopped. Inner Option: it can show live findings.
    precaution: Option<Option<ReviewId>>,
    can_continue: bool,
}

impl Facts {
    fn of(thread: &ThreadModel) -> Self {
        let safety = thread.safety();
        let waiting = safety
            .buffering()
            .filter(|held| held.waiting() && thread.is_running() && !thread.stream_lost());
        let violation = safety.violation();
        let review = violation.and_then(|violation| violation.review.as_ref());
        let view = thread.view();
        let eligible = view.has_writer()
            && !view.busy()
            && !view.stream_lost()
            && !view.slots().chat.parent_owned;
        let is_current = |turn| eligible && thread.last_ended() == Some(turn);
        Self {
            thread: thread.id().clone(),
            check: waiting.map(|held| Check {
                turn: held.turn.clone(),
                revision: held.revision,
            }),
            retry: waiting.and_then(|held| held.retry_offer()).cloned(),
            retrying: safety.retrying(),
            daybreak: safety
                .daybreak_refusal()
                .filter(|turn| is_current(*turn) && !daybreak_of(view).unwrap_or(false))
                .cloned(),
            recourse: safety
                .offer()
                .filter(|offer| offer.domain == Domain::Cyber && is_current(&offer.turn))
                .cloned(),
            precaution: violation.map(|_| review.map(|review| review.id().clone())),
            can_continue: review.and_then(Review::continuation).is_some()
                && composer_state(thread, false).takes_text(),
        }
    }
}

fn can_offer_in_chat(states: &ScreenStates, thread: &ThreadId) -> bool {
    !states.chat.flags.side_conversation_active
        && !states
            .agents
            .is_cloud(states.agents.owner_of(thread.as_str()))
}

impl SlotState {
    fn dismissed_refusal(&self, cx: &mut Cx<'_, Self>, thread: &ThreadId) -> Option<TurnId> {
        match Provider::<RefusalDismissals>::maybe_of(cx, false) {
            Some(scope) => scope.get(thread),
            None => self.local_dismissed_refusal.clone(),
        }
    }

    fn surface(
        &self,
        facts: Facts,
        can_offer: bool,
        can_give_feedback: bool,
        dismissed_refusal: Option<&TurnId>,
    ) -> Option<Surface> {
        if let Some(review) = facts.precaution {
            return Some(match review {
                Some(review) if self.viewed.as_ref() == Some(&review) => Surface::Findings {
                    review,
                    can_continue: facts.can_continue,
                },
                review => Surface::Precaution(review),
            });
        }
        if facts.retrying {
            return Some(Surface::Retrying);
        }
        if can_offer {
            if let Some(offer) = facts.recourse
                && dismissed_refusal != Some(&offer.turn)
            {
                let can_enable = facts.daybreak.as_ref() == Some(&offer.turn);
                if can_enable || can_give_feedback || !offer.suggestions.is_empty() {
                    return Some(Surface::Recourse {
                        can_enable,
                        can_give_feedback,
                        offer,
                    });
                }
            }
            if let Some(turn) = facts.daybreak
                && dismissed_refusal != Some(&turn)
            {
                return Some(Surface::EnableDaybreak(turn));
            }
        }
        let check = facts.check?;
        if self.dismissed.as_ref() == Some(&check) {
            return None;
        }
        let retry = facts.retry.filter(|_| can_offer);
        match retry {
            Some(offer) if self.confirming.as_ref() == Some(&offer) => {
                Some(Surface::ConfirmRetry { check, offer })
            }
            retry => Some(Surface::Waiting { check, retry }),
        }
    }

    fn current_surface(&self, cx: &mut Cx<'_, Self>) -> (ThreadId, Option<Surface>) {
        let current = select::<ThreadModel, _, _>(cx, Facts::of);
        let owner = current.thread.clone();
        let dismissed_refusal = self.dismissed_refusal(cx, &owner);
        let can_offer =
            (current.retry.is_some() || current.recourse.is_some() || current.daybreak.is_some())
                && select::<ScreenStates, _, _>(cx, {
                    let owner = owner.clone();
                    move |states| can_offer_in_chat(states, &owner)
                });
        let can_give_feedback = current.recourse.is_some()
            && select::<FeatureStates, _, _>(cx, |features| features.feedback.can_upload());
        let surface = self.surface(
            current,
            can_offer,
            can_give_feedback,
            dismissed_refusal.as_ref(),
        );
        (owner, surface)
    }
}

#[derive(Clone, PartialEq)]
enum SlotMsg {
    DismissalsChanged,
    Decision {
        owner: ThreadId,
        surface: Surface,
        action: Action,
    },
}

impl State for SlotState {
    type Widget = Slot;
    type Msg = SlotMsg;

    fn dispose(&mut self) {
        if let Some(listening) = self.dismissals.take() {
            listening.cancel();
        }
    }

    fn update(&mut self, msg: Self::Msg, _: &Slot, cx: &mut Cx<'_, Self>) -> Rebuild {
        let (owner, surface, action) = match msg {
            SlotMsg::DismissalsChanged => {
                if let Some(listening) = &self.dismissals {
                    listening.handled();
                }
                return Rebuild::Yes;
            }
            SlotMsg::Decision {
                owner,
                surface,
                action,
            } => (owner, surface, action),
        };
        let thread = read::<ThreadModel, _>(cx);
        let session = read::<SessionSlice, _>(cx);
        let states = read::<ScreenStates, _>(cx);
        let can_give_feedback = matches!(surface, Surface::Recourse { .. })
            && read::<FeatureStates, _>(cx).feedback.can_upload();
        let dismissed_refusal = self.dismissed_refusal(cx, &owner);
        if thread.id() != &owner
            || session.active.as_ref() != Some(&owner)
            || self
                .surface(
                    Facts::of(&thread),
                    can_offer_in_chat(&states, &owner),
                    can_give_feedback,
                    dismissed_refusal.as_ref(),
                )
                .as_ref()
                != Some(&surface)
        {
            return Rebuild::No;
        }
        let hs = read::<Hs, _>(cx);
        match (surface, action) {
            (
                Surface::EnableDaybreak(turn)
                | Surface::Recourse {
                    offer: Offer { turn, .. },
                    ..
                },
                Action::CloseRefusal,
            ) => {
                if let Some(scope) = Provider::<RefusalDismissals>::maybe_of(cx, false) {
                    scope.dismiss(owner, turn);
                } else {
                    self.local_dismissed_refusal = Some(turn);
                }
            }
            (
                Surface::EnableDaybreak(turn)
                | Surface::Recourse {
                    offer: Offer { turn, .. },
                    can_enable: true,
                    ..
                },
                Action::EnableDaybreak,
            ) => {
                if let Some(scope) = Provider::<RefusalDismissals>::maybe_of(cx, false) {
                    scope.dismiss(owner.clone(), turn.clone());
                } else {
                    self.local_dismissed_refusal = Some(turn.clone());
                }
                crate::features::enable_daybreak_for_refusal(cx, owner, turn);
            }
            (Surface::Recourse { offer, .. }, Action::GiveFeedback) => {
                crate::features::open_safety_feedback(cx, owner, offer.turn);
                return Rebuild::No;
            }
            (Surface::Recourse { offer, .. }, Action::ReviewRewrite(index)) => {
                if let Some((label, prompt)) = offer.suggestions.get(index) {
                    show_safety_text(cx, label.clone(), prompt.clone());
                }
                return Rebuild::No;
            }
            (Surface::Waiting { retry, .. }, Action::OfferRetry) => self.confirming = retry,
            (Surface::ConfirmRetry { check, .. }, Action::KeepWaiting) => {
                self.dismissed = Some(check);
                self.confirming = None;
            }
            (Surface::ConfirmRetry { check, offer }, Action::StopAndRetry) => {
                self.dismissed = Some(check);
                self.confirming = None;
                cx.emit(
                    &hs.screen,
                    ScreenIntent::Chat(chat::Intent::Safety {
                        thread: owner,
                        verb: Verb::Retry(offer),
                    }),
                );
            }
            (Surface::Waiting { check, .. }, Action::Dismiss) => self.dismissed = Some(check),
            (Surface::Waiting { .. }, Action::Learn) => {
                crate::features::open_transcript_link(
                    cx,
                    owner,
                    strings::LEARN_MORE_URL.to_owned(),
                );
                return Rebuild::No;
            }
            (Surface::Precaution(Some(id)), Action::Review) => {
                if let Some(review) = thread.safety().violation().and_then(|v| v.review.as_ref()) {
                    self.viewed = Some(id);
                    show_findings(cx, review);
                }
            }
            (
                Surface::Findings {
                    review,
                    can_continue: true,
                },
                Action::Acknowledge,
            ) => {
                self.viewed = None;
                cx.emit(
                    &hs.screen,
                    ScreenIntent::Chat(chat::Intent::Safety {
                        thread: owner,
                        verb: Verb::Continue { review },
                    }),
                );
            }
            (Surface::Findings { .. }, Action::Back) => self.viewed = None,
            (Surface::Precaution(_), Action::New) => cx.emit(
                &hs.screen,
                ScreenIntent::Chat(chat::Intent::Session {
                    thread: Some(owner),
                    command: SlashCommand::New,
                    intent: SessionIntent::New { name: None },
                }),
            ),
            (Surface::Precaution(_), Action::Agents) => open(cx, Target::Agents),
            (Surface::Precaution(_), Action::Resume) => open(cx, Target::Resume),
            _ => return Rebuild::No,
        }
        Rebuild::Yes
    }

    /// A stop (the thread gains a violation): the draft is discarded and the questions' editor
    /// closes immediately as dependencies change.
    fn did_change_dependencies(&mut self, w: &Slot, cx: &mut Cx<'_, Self>) {
        if let Some(scope) = Provider::<RefusalDismissals>::maybe_of(cx, false) {
            let listenable: Rc<dyn rtwk::foundation::Listenable> = scope.0.clone();
            match &mut self.dismissals {
                Some(listening) => listening.set(&listenable),
                None => {
                    self.dismissals =
                        Some(Listening::new(cx, listenable, SlotMsg::DismissalsChanged));
                }
            }
        } else if let Some(listening) = self.dismissals.take() {
            listening.cancel();
        }
        let stopped = select::<ThreadModel, bool, _>(cx, |t| t.safety().violation().is_some());
        if stopped && !std::mem::replace(&mut self.stopped, stopped) {
            crate::pages::session::composer::edges::discard(&w.ui);
            w.ui.questions.set_open(false);
        }
        self.stopped = stopped;
    }

    fn build(&self, w: &Slot, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (owner, surface) = self.current_surface(cx);
        let Some(surface) = surface else {
            return AnyWidget::from(FocusScope::new(w.child.clone()))
                .with_key(Key::value("safety-child"));
        };
        let on_action = {
            let surface = surface.clone();
            cx.map(move |action| SlotMsg::Decision {
                owner: owner.clone(),
                surface: surface.clone(),
                action,
            })
        };
        AnyWidget::from(FocusScope::new(Menu { surface, on_action }))
            .with_key(Key::value("safety-menu"))
    }
}

fn show_findings(cx: &mut Cx<'_, SlotState>, review: &Review) {
    let text = if let Some(message) = review.continuation() {
        strings::quoted(message, review.findings())
    } else {
        review.findings().to_owned()
    };
    show_safety_text(cx, strings::FINDINGS.to_owned(), text);
}

fn show_safety_text(cx: &mut Cx<'_, SlotState>, title: String, text: String) {
    // The pager can display ANSI. Treat all server-provided text as plain text.
    let text = text
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    let doc = PagerDoc {
        title,
        text,
        action: None,
    };
    drop(show_dialog::<(), _>(
        cx,
        move |_| pager::covering(doc.clone()),
        pager::cover_options(),
    ));
}

#[derive(Clone, PartialEq)]
struct Menu {
    surface: Surface,
    on_action: Handler<Action>,
}

#[derive(Clone, Copy, PartialEq)]
enum KeyMsg {
    Move(i64),
    Enter,
    Pick(usize),
    Escape,
}

impl StatefulWidget for Menu {
    type State = OptionsState;

    fn create_state(&self) -> Self::State {
        OptionsState {
            options: Options::new(),
        }
    }
}

impl_widget!(stateful eq Menu);

struct OptionsState {
    options: Options,
}

impl State for OptionsState {
    type Widget = Menu;
    type Msg = KeyMsg;

    fn did_update_widget(&mut self, old: &Menu, new: &Menu, _: &mut Cx<'_, Self>) {
        if old.surface != new.surface {
            self.options.set(0);
        }
    }

    fn dispose(&mut self) {
        self.options.dispose();
    }

    fn update(&mut self, msg: KeyMsg, w: &Menu, cx: &mut Cx<'_, Self>) -> Rebuild {
        let actions = w.surface.actions();
        let action = match msg {
            KeyMsg::Move(step) => {
                self.options.step(step, actions.len());
                return Rebuild::No;
            }
            KeyMsg::Enter => actions.get(self.options.cursor()).copied(),
            KeyMsg::Pick(row) => actions.get(row).copied(),
            KeyMsg::Escape if matches!(w.surface, Surface::Waiting { .. }) => Some(Action::Dismiss),
            KeyMsg::Escape if matches!(w.surface, Surface::ConfirmRetry { .. }) => {
                Some(Action::KeepWaiting)
            }
            KeyMsg::Escape if w.surface.refusal_turn().is_some() => Some(Action::CloseRefusal),
            KeyMsg::Escape => None,
        };
        if let Some(action) = action {
            cx.emit(&w.on_action, action);
        }
        Rebuild::No
    }

    fn build(&self, w: &Menu, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let (title, detail) = match &w.surface {
            Surface::Waiting { retry, .. } => {
                (WAITING, retry.as_ref().map(|_| strings::WITH_RETRY))
            }
            Surface::ConfirmRetry { .. } => (strings::RETRY_TITLE, Some(strings::RETRY_DETAIL)),
            Surface::Retrying => (strings::RETRYING, None),
            Surface::EnableDaybreak(_) => (strings::OFFER_DAYBREAK, None),
            Surface::Recourse { .. } => (strings::REVIEW_RECOURSE, None),
            Surface::Precaution(Some(_)) => (strings::PAUSED, Some(strings::PAUSED_DETAIL)),
            Surface::Precaution(_) => (strings::STOPPED, Some(strings::STOPPED_DETAIL)),
            Surface::Findings { .. } => (strings::PAUSED, None),
        };
        let inset = |text: String, style| {
            Padding::new(
                EdgeInsets::only(2, 0, 0, 0),
                Text::new(text).style(style).wrap(TextWrap::Word),
            )
        };
        let mut pane = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(inset(title.to_owned(), tokens.bold()));
        if let Some(detail) = detail {
            if matches!(w.surface, Surface::ConfirmRetry { .. }) {
                pane = pane.child(SizedBox::new(None, Some(1), None));
            }
            pane = pane.child(inset(detail.to_owned(), tokens.dim()));
        }
        if let Surface::ConfirmRetry { offer, .. } = &w.surface {
            let model = offer.model().to_owned();
            let name = select::<ScreenStates, _, _>(cx, move |states| {
                states
                    .select
                    .catalog
                    .presets
                    .iter()
                    .find(|preset| preset.model == model)
                    .map_or_else(|| model.clone(), |preset| preset.name.clone())
            });
            pane = pane
                .child(SizedBox::new(None, Some(1), None))
                .child(inset(strings::retry_model(&name), tokens.dim()));
        }
        if matches!(w.surface, Surface::Retrying) {
            return pane.into();
        }
        let actions = w.surface.actions();
        let rows: Vec<_> = actions
            .iter()
            .enumerate()
            .map(|(index, action)| RichRow {
                prefix: format!("{}. ", index + 1),
                label: vec![Span::styled(
                    action.label(&w.surface).to_owned(),
                    if *action == Action::Acknowledge
                        && matches!(
                            w.surface,
                            Surface::Findings {
                                can_continue: false,
                                ..
                            }
                        )
                    {
                        tokens.dim()
                    } else {
                        Style::new()
                    },
                )],
                description: None,
            })
            .collect();
        let options = self.options.on_accept(cx.map(KeyMsg::Pick)).view_rich(
            Rc::new(rows),
            OptionStyles {
                cursor: tokens.accent(),
                label: Style::new(),
                description: tokens.dim(),
            },
            0,
        );
        pane = pane
            .child(SizedBox::new(None, Some(2), None))
            .child(options);
        if matches!(w.surface, Surface::Waiting { .. }) {
            pane = pane
                .child(SizedBox::new(None, Some(1), None))
                .child(inset(strings::WAIT_FOOTER.to_owned(), tokens.dim()));
        }
        let mut focus = Focus::new(pane).can_request_focus(true).autofocus();
        let keys = crate::keymap::keymap(cx);
        for (id, msg) in [
            (actions::LIST_MOVE_UP, KeyMsg::Move(-1)),
            (actions::LIST_MOVE_DOWN, KeyMsg::Move(1)),
            (actions::LIST_ACCEPT, KeyMsg::Enter),
            (actions::LIST_CANCEL, KeyMsg::Escape),
            (fixed::ESCAPE, KeyMsg::Escape),
        ] {
            for key in crate::keymap::presses(&keys, id) {
                focus = focus.bind(key, cx.send(msg));
            }
        }
        for (index, digit) in ['1', '2', '3', '4', '5', '6', '7', '8', '9']
            .into_iter()
            .take(actions.len())
            .enumerate()
        {
            focus = focus.bind(digit, cx.send(KeyMsg::Pick(index)));
        }
        focus.into()
    }
}
