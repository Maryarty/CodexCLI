//! The composer's variants (mod.rs): the same layers as the chat's, composed differently, no flags
//! on one widget. [`PlainComposer`] is an answer inside a question sheet; [`BareComposer`] is the
//! debug menu's bare text area; [`StandaloneComposer`] is the composer alone over its footer, as the
//! oracle's composer harness draws it; [`PlainDemo`] is the plain one over its footer with the
//! refusal's flash.

use std::rc::Rc;
use std::time::Duration;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Handler;
use rtwk::LayoutBuilder;
use rtwk::Rebuild;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::StatelessWidget;
use rtwk::binding::{AppBinding, Timer};
use rtwk::editing::TakeKey;
use rtwk::focus::AnyIntent;
use rtwk::impl_widget;
use rtwk::layout::BoxConstraints;
use rtwk::layout::BoxWidget;
use rtwk::layout::Column;
use rtwk::layout::ConstrainedBox;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::EdgeInsets;
use rtwk::layout::Expanded;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Padding;
use rtwk::layout::Row;
use rtwk::layout::UNBOUNDED;
use rtwk::style::Style;
use rtwk::widgets::Text;

use codex_tui_core::screens::composer::{MAX_INPUT_CHARS, too_large};

use crate::app::theme::Tokens;
use crate::l10n::strings as l10n;
use crate::pages::session::footer::FooterSlot;
use crate::pages::session::strings as chat_strings;
use crate::pages::session::thread_ui::ThreadUi;

use super::box_::ChatComposer;
use super::box_::Field;
use super::box_::Keys;
use super::box_::Layers;
use super::controllers::ComposerControllers;
use super::footer::ComposerFooter;
use super::popups::options::{MentionOptions, SlashOptions};
use super::strings;

/// The composer's prompt, as wide as its text: a trailing blank is a cell.
pub fn prompt(text: &'static str, style: Style) -> AnyWidget {
    let label = text.trim_end_matches(' ');
    Padding::new(EdgeInsets::only(0, 0, 1, 0), Text::line(label).style(style)).into()
}

fn deaf() -> Rc<dyn Fn(AnyIntent)> {
    Rc::new(|_| {})
}

/// What the owner of a plain-text composer sets: the words of the empty draft (the chat's when
/// none), the style of the prompt (bold when none), whether the field takes the focus when built,
/// whether it draws a prompt at all, and the most rows it grows to.
#[derive(Clone, PartialEq)]
pub struct Look {
    pub placeholder: Option<&'static str>,
    pub prompt: Option<Style>,
    pub autofocus: bool,
    pub unprompted: bool,
    pub max_lines: Option<usize>,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            placeholder: None,
            prompt: None,
            autofocus: true,
            unprompted: false,
            max_lines: None,
        }
    }
}

/// The plain-text composer of the answers inside question sheets: the controllers are
/// `ComposerControllers::plain`'s, no popup, no shell mode, no image, no queue, so `!`, `/` and `?`
/// are text. A large paste is a placeholder, a `> ` paste is quoted, and an over-long message is
/// refused whole with the draft kept.
#[derive(Clone)]
pub struct PlainComposer {
    pub c: ComposerControllers,
    pub look: Look,
    /// Told the answer is sent (Enter, or Tab when nothing queues).
    pub on_submit: Option<Handler<()>>,
    /// Told the size of a message over the limit that was refused; without it the message goes to
    /// `on_submit` as it is, for an owner that checks it itself.
    pub on_too_long: Option<Handler<usize>>,
    /// The keys the owner reads before the composer: a key it takes goes no further.
    pub owner: Option<TakeKey>,
}

impl PartialEq for PlainComposer {
    fn eq(&self, other: &PlainComposer) -> bool {
        self.c == other.c
            && self.look == other.look
            && self.on_submit == other.on_submit
            && self.on_too_long == other.on_too_long
            && match (&self.owner, &other.owner) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

pub struct PlainComposerState;

impl StatefulWidget for PlainComposer {
    type State = PlainComposerState;

    fn create_state(&self) -> PlainComposerState {
        PlainComposerState
    }
}

impl_widget!(stateful eq PlainComposer);

impl State for PlainComposerState {
    type Widget = PlainComposer;
    type Msg = ();

    fn update(&mut self, (): (), w: &PlainComposer, cx: &mut Cx<'_, Self>) -> Rebuild {
        match (&w.on_too_long, too_large(&w.c.draft.sent_text())) {
            (Some(refuse), Some(size)) => cx.emit(refuse, size),
            _ => {
                if let Some(send) = &w.on_submit {
                    cx.emit(send, ());
                }
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &PlainComposer, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let label = chat_strings::of(cx).prompt;
        let placeholder = w
            .look
            .placeholder
            .unwrap_or(l10n::of(cx).chat.placeholder);
        let keys: AnyWidget = Keys {
            c: w.c.clone(),
            thread: None,
            tell: deaf(),
            submit: Some(cx.send(())),
            gate: None,
            field: Field {
                placeholder: Some(placeholder),
                max_lines: w.look.max_lines.unwrap_or(6),
                autofocus: w.look.autofocus,
                passive: false,
            },
            layers: Layers::PLAIN,
            owner: w.owner.clone(),
            under: None,
            restricted: None,
        }
        .into();
        if w.look.unprompted {
            return keys;
        }
        let style = w.look.prompt.clone().unwrap_or_else(|| tokens.bold());
        Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(prompt(label, style))
            .child(Expanded::new(1, keys))
            .into()
    }
}

/// How long the refusal of an over-long message shows.
const FLASH_FOR: Duration = Duration::from_secs(5);

/// The plain-text composer of `ui` over its key footer, filling the screen (debug menu
/// `composer/plain`): what the oracle's composer harness draws for
/// `ChatComposerConfig::plain_text()`. An over-long message is refused with the footer's red flash
/// for five seconds, the draft kept.
#[derive(Clone)]
pub struct PlainDemo {
    pub ui: Rc<ThreadUi>,
}

impl PartialEq for PlainDemo {
    fn eq(&self, other: &PlainDemo) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
    }
}

impl_widget!(stateful eq PlainDemo);

/// The refusal on show, until its five-second timer expires.
pub struct PlainDemoState {
    flash: bool,
    timer: Option<Timer>,
}

/// What `PlainDemoState` hears.
#[derive(Clone, PartialEq)]
pub enum PlainDemoMsg {
    /// A submit of this many characters was refused.
    TooLong(usize),
    /// The flash's five seconds are up.
    Expired,
}

impl StatefulWidget for PlainDemo {
    type State = PlainDemoState;

    fn create_state(&self) -> PlainDemoState {
        PlainDemoState {
            flash: false,
            timer: None,
        }
    }
}

impl State for PlainDemoState {
    type Widget = PlainDemo;
    type Msg = PlainDemoMsg;

    fn dispose(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
    }

    fn update(&mut self, msg: PlainDemoMsg, _: &PlainDemo, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            PlainDemoMsg::TooLong(_) => {
                self.flash = true;
                if let Some(old) = self.timer.take() {
                    old.cancel();
                }
                if let Some(binding) = AppBinding::maybe_of(cx) {
                    self.timer =
                        Some(binding.start_timer(FLASH_FOR, cx.map(|()| PlainDemoMsg::Expired)));
                }
            }
            PlainDemoMsg::Expired => {
                self.flash = false;
                self.timer = None;
            }
        }
        Rebuild::Yes
    }

    fn build(&self, w: &PlainDemo, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let surface = tokens.prompt_surface(cx, false);
        let composer = PlainComposer {
            c: w.ui.composer.clone(),
            look: Look::default(),
            on_submit: None,
            on_too_long: Some(cx.map(PlainDemoMsg::TooLong)),
            owner: None,
        };
        let footer: AnyWidget = if self.flash {
            let table = strings::of(cx);
            FooterSlot::replaced(
                w.ui.clone(),
                Padding::new(
                    EdgeInsets::only(2, 0, 0, 0),
                    Text::line(table.too_long(MAX_INPUT_CHARS)).style(tokens.error()),
                )
                .into(),
            )
            .into()
        } else {
            FooterSlot::new(w.ui.clone()).agents(false).into()
        };
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Max)
            .child(Expanded::new(
                1,
                BoxWidget::new()
                    .style(surface)
                    .padding(EdgeInsets::only(0, 1, 1, 1))
                    .child(composer),
            ))
            .child(footer)
            .into()
    }
}

/// The bare text area (the oracle's `TextArea` alone): Enter breaks the line, no prompt, no
/// placeholder, none of the chat's popups, history or page keys.
#[derive(Clone)]
pub struct BareComposer {
    pub c: ComposerControllers,
}

impl_widget!(stateless BareComposer);

impl StatelessWidget for BareComposer {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        Keys {
            c: self.c.clone(),
            thread: None,
            tell: deaf(),
            submit: None,
            gate: None,
            field: Field {
                placeholder: None,
                max_lines: 6,
                autofocus: true,
                passive: false,
            },
            layers: Layers::BARE,
            owner: None,
            under: None,
            restricted: None,
        }
        .into()
    }
}

/// The footer's row (`FooterMode::Passive`), kept clear of the popups.
const FOOTER_ROWS: i32 = 1;
/// The rows the oracle's composer layout keeps for the draft (`Min(3)`).
const DRAFT_ROWS: i32 = 3;

/// The composer over its footer and nothing else, filling the screen (`snapshot_composer_state`
/// draws a `ChatComposer` over `footer_height + 8` rows). `slot` is the footer's row while no
/// search stands in its place; `panel` is the shortcut overlay above the draft while it is open.
/// The popups stand above the draft and take the rows the draft's three and the footer leave, up
/// to their own height; the draft takes the rest of the screen.
#[derive(Clone)]
pub struct StandaloneComposer {
    pub chat: ChatComposer,
    pub slot: AnyWidget,
    pub panel: Option<AnyWidget>,
}

impl_widget!(stateless StandaloneComposer);

impl StatelessWidget for StandaloneComposer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let surface = Tokens::of(cx).prompt_surface(cx, false);
        let chat = self.chat.clone();
        let tell = chat.keys.tell.clone();
        let c = &chat.keys.c;
        let footer = ComposerFooter {
            history: c.history.clone(),
            vim: c.vim.clone(),
            draft: c.draft.clone(),
            global: None,
            slot: self.slot.clone(),
        };
        let (mentions, slash) = (c.mentions.clone(), c.slash.clone());
        let panel = self.panel.clone();
        LayoutBuilder::new(move |_, constraints| {
            let room = (constraints.max_height - FOOTER_ROWS - DRAFT_ROWS).max(0);
            let cap = BoxConstraints::new(0, UNBOUNDED, 0, room);
            let mut body = Column::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .main_axis_size(MainAxisSize::Max);
            if let Some(panel) = panel.clone() {
                body = body.child(ConstrainedBox::new(cap, panel));
            }
            let popups = Column::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .main_axis_size(MainAxisSize::Min)
                .child(
                    MentionOptions {
                        mentions: mentions.clone(),
                    }
                    .widget(),
                )
                .child(
                    SlashOptions {
                        slash: slash.clone(),
                        tell: tell.clone(),
                    }
                    .widget(),
                );
            body.child(ConstrainedBox::new(cap, popups))
                .child(Expanded::new(
                    1,
                    BoxWidget::new()
                        .style(surface.clone())
                        .padding(EdgeInsets::only(0, 1, 1, 1))
                        .child(chat.clone()),
                ))
                .child(footer.clone())
                .into()
        })
        .into()
    }
}
