//! The composer alone with its footer (`composer/alone`): the real composer and the real key
//! footer at the screen's size and nothing else, as the oracle's composer harness draws them
//! (`snapshot_composer_state_with_width`: a `ChatComposer` rendered over `footer_height + 8`
//! rows). The page's bottom pane is the same two widgets under a transcript and a status row.
//!
//! What this owner keeps is the footer's mode (`FooterMode`): the keys it reads before the field
//! (`Keys.owner`) and the draft's own notification are told to its state, which turns them into
//! the mode the footer is in. The composer is [`StandaloneComposer`]'s, the same layers as the
//! chat's.

use std::rc::Rc;
use std::time::Duration;

use rtwk::binding::{AppBinding, Timer};
use rtwk::editing::TakeKey;
use rtwk::focus::{Actions, AnyIntent, CallbackAction, Intent, Shortcuts};
use rtwk::foundation::Listening;
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize};
use rtwk::provider::read;
use rtwk::style::Span;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::keymap::fixed;
use codex_tui_core::threads::ThreadModel;

use crate::app::theme;
use crate::keymap::press::is_escape;
use crate::keymap::pressed_fixed;
use crate::pages::session::footer::{Flash, FooterSlot, StatusRows};
use crate::pages::session::intents::ShortcutsIntent;
use crate::pages::session::thread_ui::ThreadUi;
use crate::sheets::dialogs::{Panel, shortcut_panel_fixed};

use super::box_::{ChatComposer, Field, Keys, Layers};
use super::clear_sent;
use super::edit_keys::Gate;
use super::variants::StandaloneComposer;

/// Esc unhandled by the composer's own layers: closes the shortcut overlay or primes the Esc hint
/// on an empty idle draft without popping the debug menu route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AloneEsc;

impl Intent for AloneEsc {}

/// How long the quit hint stays (`QUIT_SHORTCUT_TIMEOUT`).
const QUIT_HINT: Duration = Duration::from_secs(1);

/// The composer of `ui` over its footer, filling the screen.
#[derive(Clone)]
pub struct Alone {
    pub ui: Rc<ThreadUi>,
    /// `set_footer_hint_override`: `(key, label)` items in place of the hints.
    hint_override: Option<Vec<(String, String)>>,
    /// `show_footer_flash`: a line over the hints for a while.
    flash: Option<Flash>,
    /// `enable_agents_navigation`: the empty prompt's `←` is the agents page's key.
    agents: bool,
    /// `set_status_line`: the text of the status line over the hints.
    status: Option<Rc<str>>,
    /// `set_esc_backtrack_hint(true)`: the first Esc has primed the backtrack.
    esc_hint: bool,
    /// `show_quit_shortcut_hint`: `⌃c again to quit` until its time is up.
    quit_hint: bool,
    /// `set_queue_submissions(true)`: the send key queues.
    queue: bool,
    /// The app primes the Esc hint once the shortcut overlay is open
    /// (`set_esc_backtrack_hint(true)` right after `?`).
    esc_after_overlay: bool,
    /// `enhanced_keys_supported`: the overlay names Shift+Enter for the new line.
    enhanced: bool,
}

impl PartialEq for Alone {
    fn eq(&self, other: &Alone) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.hint_override == other.hint_override
            && self.flash == other.flash
            && self.agents == other.agents
            && self.status == other.status
            && self.esc_hint == other.esc_hint
            && self.quit_hint == other.quit_hint
            && self.queue == other.queue
            && self.esc_after_overlay == other.esc_after_overlay
            && self.enhanced == other.enhanced
    }
}

impl Alone {
    pub fn new(ui: Rc<ThreadUi>) -> Alone {
        Alone {
            ui,
            hint_override: None,
            flash: None,
            agents: false,
            status: None,
            esc_hint: false,
            quit_hint: false,
            queue: false,
            esc_after_overlay: false,
            enhanced: false,
        }
    }

    /// The terminal tells Shift+Enter from Enter (`enhanced_keys_supported`).
    pub fn enhanced_keys(mut self) -> Alone {
        self.enhanced = true;
        self
    }

    /// The backtrack is primed: the footer asks for `esc again` (`set_esc_backtrack_hint`).
    pub fn esc_hint(mut self) -> Alone {
        self.esc_hint = true;
        self
    }

    /// The footer shows `⌃c again to quit` for a second (`show_quit_shortcut_hint`).
    pub fn quit_hint(mut self) -> Alone {
        self.quit_hint = true;
        self
    }

    /// The send key queues the message (`set_queue_submissions`).
    pub fn queue_submissions(mut self) -> Alone {
        self.queue = true;
        self
    }

    /// The app primes the Esc hint right after the shortcut overlay opens.
    pub fn esc_hint_after_overlay(mut self) -> Alone {
        self.esc_after_overlay = true;
        self
    }

    /// The agents page is reachable from the empty prompt: the hints name its key.
    pub fn agents(mut self) -> Alone {
        self.agents = true;
        self
    }

    /// The status line shows `text` over the hints.
    pub fn status_line(mut self, text: &str) -> Alone {
        self.status = Some(Rc::from(text));
        self
    }

    /// The footer shows `items` instead of its hints.
    pub fn hint_override(mut self, items: Vec<(String, String)>) -> Alone {
        self.hint_override = Some(items);
        self
    }

    /// The footer flashes `flash` over everything else until it runs out.
    pub fn flash(mut self, flash: Flash) -> Alone {
        self.flash = Some(flash);
        self
    }
}

impl_widget!(stateful eq Alone);

/// What the footer is in and what ends it.
pub struct AloneState {
    /// What the footer is in (`FooterMode`).
    mode: Mode,
    /// `esc_backtrack_hint`: the Esc line (and the overlay's row) asks for one more press.
    esc_hint: bool,
    /// The end of the quit hint.
    quit_timer: Option<Timer>,
    /// The draft's own notification.
    text: Option<Listening>,
    /// Clears transient footer modes when another non-shortcut key reaches the field.
    activity: Option<TakeKey>,
    /// TEMPORARY (G43): relays `ShortcutsIntent` from `DraftKeys` until `KeyCx::invoke` lands.
    tell: Option<Rc<dyn Fn(AnyIntent)>>,
}

/// The footer's mode (`FooterMode`, for the ones a key or the app sets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// `ComposerEmpty` / `ComposerHasDraft`: the passive hints.
    Passive,
    /// `ShortcutOverlay`: the shortcut overlay is open above the composer.
    Overlay,
    /// `QuitShortcutReminder`.
    Quit,
    /// `EscHint`.
    Esc,
}

/// What the composer's footer is told of.
#[derive(Clone, PartialEq)]
pub enum Msg {
    /// The draft changed.
    Changed,
    /// Enter: the oracle's harness composer clears with what it submitted.
    Submitted,
    /// Any other key: the transient lines and the overlay go (`reset_mode_after_activity`).
    Activity,
    /// `?` on an empty composer (`ShortcutsIntent` from `DraftKeys`).
    Shortcuts,
    /// The quit hint ran out.
    QuitExpired,
}

impl StatefulWidget for Alone {
    type State = AloneState;

    fn create_state(&self) -> AloneState {
        AloneState {
            mode: if self.quit_hint {
                Mode::Quit
            } else if self.esc_hint {
                Mode::Esc
            } else {
                Mode::Passive
            },
            esc_hint: self.esc_hint,
            quit_timer: None,
            text: None,
            activity: None,
            tell: None,
        }
    }
}

impl State for AloneState {
    type Widget = Alone;
    type Msg = Msg;

    fn init_state(&mut self, w: &Alone, cx: &mut Cx<'_, Self>) {
        self.text = Some(Listening::new(
            cx,
            w.ui.composer.text.listenable(),
            Msg::Changed,
        ));
        let send = cx.local_sender();
        self.activity = Some(Rc::new({
            let send = send.clone();
            move |_, key, _| {
                if !is_escape(key) && !pressed_fixed(fixed::OPEN_SHORTCUTS, key) {
                    send(Msg::Activity);
                }
                false
            }
        }));
        self.tell = Some(Rc::new(move |intent: AnyIntent| {
            if intent.downcast_ref::<ShortcutsIntent>().is_some() {
                send(Msg::Shortcuts);
            }
        }));
        if w.quit_hint
            && let Some(binding) = AppBinding::maybe_of(cx)
        {
            self.quit_timer = Some(binding.start_timer(QUIT_HINT, cx.map(|()| Msg::QuitExpired)));
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = &self.text {
            listening.cancel();
        }
        if let Some(timer) = self.quit_timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, msg: Msg, w: &Alone, _: &mut Cx<'_, Self>) -> Rebuild {
        let was = self.mode;
        let c = &w.ui.composer;
        let empty = c.text.text().is_empty() && !c.draft.shell();
        match msg {
            // any other edit puts the overlay and the transient lines away
            Msg::Changed => {
                if let Some(listening) = &self.text {
                    listening.handled();
                }
                if !empty {
                    self.mode = Mode::Passive;
                }
            }
            Msg::Activity => self.mode = Mode::Passive,
            Msg::Shortcuts => match self.mode {
                Mode::Quit => {}
                Mode::Overlay => self.mode = Mode::Passive,
                Mode::Passive | Mode::Esc => {
                    self.mode = Mode::Overlay;
                    if w.esc_after_overlay {
                        self.esc_hint = true;
                        self.mode = Mode::Esc;
                    }
                }
            },
            Msg::QuitExpired => {
                self.quit_timer = None;
                if self.mode == Mode::Quit {
                    self.mode = Mode::Passive;
                }
            }
            Msg::Submitted => {
                clear_sent(&w.ui);
                self.mode = Mode::Passive;
            }
        }
        if was == self.mode && !matches!(msg, Msg::Submitted) {
            Rebuild::No
        } else {
            Rebuild::Yes
        }
    }

    fn build(&self, w: &Alone, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = theme::Tokens::of(cx);
        let thread = read::<ThreadModel, _>(cx);
        let running = thread.is_running();
        let hints: AnyWidget = match self.mode {
            Mode::Quit => FooterSlot::quit(w.ui.clone()).into(),
            Mode::Esc if self.esc_hint => FooterSlot::esc_primed(w.ui.clone()).into(),
            Mode::Esc => FooterSlot::esc_idle(w.ui.clone()).into(),
            Mode::Overlay => FooterSlot::new(w.ui.clone())
                .agents(w.agents)
                .shortcuts(true)
                .into(),
            Mode::Passive => FooterSlot::new(w.ui.clone())
                .agents(w.agents)
                .hint_override(w.hint_override.clone())
                .flash(w.flash.clone())
                .into(),
        };
        // the status line stands over the hints (`status_surface`); a search's row takes the
        // place of both
        let slot: AnyWidget = match &w.status {
            Some(text) => Column::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .main_axis_size(MainAxisSize::Min)
                .child(StatusRows {
                    spans: vec![Span::styled(text.to_string(), tokens.dim())],
                    composer: w.ui.composer.text.clone(),
                    footer: None,
                })
                .child(hints)
                .into(),
            None => hints,
        };
        let panel = (self.mode == Mode::Overlay).then(|| {
            shortcut_panel_fixed(
                cx,
                Panel {
                    running,
                    agents: w.agents,
                    queue: w.queue,
                    esc_primed: self.esc_hint,
                    enhanced: w.enhanced,
                    // the oracle's composer harness has neither the modes nor `/voice` on
                    ..Panel::default()
                },
            )
        });
        let chat = ChatComposer {
            keys: Keys {
                c: w.ui.composer.clone(),
                thread: Some(thread.id().clone()),
                tell: self.tell.clone().unwrap_or_else(|| Rc::new(|_| {})),
                submit: Some(cx.send(Msg::Submitted)),
                gate: Some(Gate {
                    running,
                    edit_queued: false,
                    queues: w.queue,
                    ui: None,
                }),
                field: Field::default(),
                layers: Layers::CHAT,
                owner: (self.mode != Mode::Passive)
                    .then(|| self.activity.clone())
                    .flatten(),
                under: None,
                restricted: None,
            },
            off: None,
        };
        let ui = w.ui.clone();
        let on_esc = CallbackAction::new(cx.callback_with::<AloneEsc>(
            move |s: &mut AloneState, _, _| {
                if s.mode == Mode::Overlay {
                    s.mode = Mode::Passive;
                    return Rebuild::Yes;
                }
                let c = &ui.composer;
                let empty = c.text.text().is_empty() && !c.burst.in_burst();
                if empty && !c.draft.shell() && !running && s.mode != Mode::Esc {
                    s.mode = Mode::Esc;
                    return Rebuild::Yes;
                }
                Rebuild::No
            },
        ));
        let body = Actions::new(StandaloneComposer { chat, slot, panel }).action(on_esc);
        Shortcuts::new([("escape", AnyIntent::new(AloneEsc))], body).into()
    }
}
