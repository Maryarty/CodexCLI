//! The composer's variants (mod.rs): the same layers as the chat's, composed differently, no flags
//! on one widget. [`PlainComposer`] is an answer inside a question sheet; [`BareComposer`] is the
//! debug menu's bare text area; [`StandaloneComposer`] is the composer alone over its footer, as the
//! oracle's composer harness draws it.

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::StatelessWidget;
use rtwk::editing::TakeKey;
use rtwk::focus::AnyIntent;
use rtwk::impl_widget;
use rtwk::layout::BoxWidget;
use rtwk::layout::Column;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::EdgeInsets;
use rtwk::layout::Expanded;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Row;
use rtwk::style::Style;

use codex_tui_core::screens::composer::too_large;

use crate::app::theme::Tokens;
use crate::l10n::strings as l10n;
use crate::pages::session::actions::prompt;
use crate::pages::session::strings as chat_strings;

use super::box_::ChatComposer;
use super::box_::Field;
use super::box_::Keys;
use super::box_::Layers;
use super::controllers::ComposerControllers;
use super::footer::ComposerFooter;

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
    pub on_submit: Rc<dyn Fn()>,
    /// Told the size of a message over the limit that was refused; without it the message goes to
    /// `on_submit` as it is, for an owner that checks it itself.
    pub on_too_long: Option<Rc<dyn Fn(usize)>>,
    /// The keys the owner reads before the composer: a key it takes goes no further.
    pub owner: Option<TakeKey>,
}

impl_widget!(stateless PlainComposer);

impl StatelessWidget for PlainComposer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let label = chat_strings::of(cx).prompt;
        let placeholder = self
            .look
            .placeholder
            .unwrap_or(l10n::of(cx).chat.placeholder);
        let (draft, send, too_long) = (
            self.c.draft.clone(),
            self.on_submit.clone(),
            self.on_too_long.clone(),
        );
        let submit: Rc<dyn Fn()> =
            Rc::new(move || match (&too_long, too_large(&draft.sent_text())) {
                (Some(refuse), Some(size)) => refuse(size),
                _ => send(),
            });
        let keys: AnyWidget = Keys {
            c: self.c.clone(),
            thread: None,
            tell: deaf(),
            submit: Some(submit),
            gate: None,
            field: Field {
                placeholder: Some(placeholder),
                max_lines: self.look.max_lines.unwrap_or(6),
                autofocus: self.look.autofocus,
                passive: false,
            },
            layers: Layers::PLAIN,
            owner: self.owner.clone(),
        }
        .into();
        if self.look.unprompted {
            return keys;
        }
        let style = self.look.prompt.clone().unwrap_or_else(|| tokens.bold());
        Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(prompt(label, style))
            .child(Expanded::new(1, keys))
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
        }
        .into()
    }
}

/// The composer over its footer and nothing else, filling the screen (`snapshot_composer_state`
/// draws a `ChatComposer` over `footer_height + 8` rows). `slot` is the footer's row while no
/// search stands in its place.
#[derive(Clone)]
pub struct StandaloneComposer {
    pub chat: ChatComposer,
    pub slot: AnyWidget,
}

impl_widget!(stateless StandaloneComposer);

impl StatelessWidget for StandaloneComposer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let c = &self.chat.keys.c;
        let footer = ComposerFooter {
            history: c.history.clone(),
            vim: c.vim.clone(),
            slot: self.slot.clone(),
        };
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Max)
            .child(Expanded::new(
                1,
                BoxWidget::new()
                    .style(tokens.prompt_surface(cx, false))
                    .padding(EdgeInsets::only(0, 1, 1, 1))
                    .child(self.chat.clone()),
            ))
            .child(footer)
            .into()
    }
}
