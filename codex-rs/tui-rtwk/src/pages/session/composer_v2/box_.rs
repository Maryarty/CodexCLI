//! The composer's tree (mod.rs): the key layers over one `TextArea`, the prompt row, the rows of
//! the remote images and the thumbnails, and the box the page mounts in its bottom pane.
//!
//! - [`Keys`] is the stack of layers around the field, nearest (asked first) outwards: the owner's
//!   keys, global keys, the page's draft keys (before the burst: it holds a first char back, and
//!   `?` or a banner's digit is the page's before it is typing), the burst (it settles what it
//!   holds before any key below sees it, Ctrl+R's too), remote rows, history, popups, Vim, the
//!   edit keys, the editor's chords, and around them `ComposerEffects` (answers from outside). A
//!   layer is there while its controller is on (the popups while one is open, Vim while it is on,
//!   the rows while there are any; the flags are the variant's, variants.rs) and the stack is made
//!   again as one of them moves; the field keeps its state through that by its `GlobalKey`
//!   (`ComposerControllers::field`). Nothing here writes in a build.
//! - [`ChatComposer`] is the full composer: prompt (`›`, or `!` in shell mode), remote image rows,
//!   thumbnails, the field.
//! - [`ComposerBox`] is the pane's slot: the popups' options views above the prompt surface (they
//!   take the rows above the draft: the app's, not the field's), the voice strip, and what the
//!   page wraps the surface in (the sparkle).

use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Key;
use rtwk::Rebuild;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::StatelessWidget;
use rtwk::editing::EditingKeys;
use rtwk::editing::TakeKey;
use rtwk::editing::TextArea;
use rtwk::editing::TextEditingController;
use rtwk::focus::Actions;
use rtwk::focus::AnyIntent;
use rtwk::foundation::Listenable;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::IgnorePointer;
use rtwk::impl_widget;
use rtwk::layout::BoxWidget;
use rtwk::layout::Column;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::EdgeInsets;
use rtwk::layout::Expanded;
use rtwk::layout::Flexible;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Attrs;
use rtwk::style::Style;
use rtwk_core::presenter::CursorShape;

use codex_tui_core::ids::ThreadId;
use codex_tui_core::kit::vim::VimMode;

use crate::app::theme::Tokens;
use crate::keymap::press::yielding;
use crate::l10n::strings as l10n;
use crate::pages::session::actions::prompt;
use crate::pages::session::composer::strings;
use crate::pages::session::footer::Aura;
use crate::pages::session::footer::Prompt;
use crate::pages::session::strings as chat_strings;
use crate::sheets::pets::ambient;
use codex_tui_core::keymap::actions::EDITOR_MOVE_DOWN;
use codex_tui_core::keymap::actions::EDITOR_MOVE_UP;
use codex_tui_core::keymap::actions::VIM_NORMAL_MOVE_DOWN;
use codex_tui_core::keymap::actions::VIM_NORMAL_MOVE_UP;

use super::chords::EditorChords;
use super::controllers::ComposerControllers;
use super::draft::What;
use super::edit_keys::DraftKeys;
use super::edit_keys::EditKeys;
use super::edit_keys::Gate;
use super::edit_keys::GlobalKeys;
use super::effects::ComposerEffects;
use super::history::HistoryKeys;
use super::images::AttachmentThumbnails;
use super::images::RemoteImageKeys;
use super::images::RemoteImagesBar;
use super::images::Thumb;
use super::paste::BurstHost;
use super::paste::BurstKeys;
use super::popups::PopupKeys;
use super::popups::options::MentionOptions;
use super::popups::options::SlashOptions;
use super::vim::VimKeys;

// ------------------------------------------------------------------------- the field --

/// The one `TextArea`'s configuration.
#[derive(Clone, PartialEq)]
pub struct Field {
    /// What the empty draft says (the chat's when none); shell mode shows none.
    pub placeholder: Option<&'static str>,
    pub max_lines: usize,
    pub autofocus: bool,
    /// The preview of a draft the history search stands over, or a docked peer: no mouse.
    pub passive: bool,
}

impl Default for Field {
    fn default() -> Field {
        Field {
            placeholder: None,
            max_lines: 6,
            autofocus: true,
            passive: false,
        }
    }
}

/// Which layers a variant mounts around its field.
#[derive(Clone, Copy, PartialEq)]
pub struct Layers {
    pub global: bool,
    pub remote: bool,
    pub history: bool,
    pub popups: bool,
    pub burst: bool,
    pub vim: bool,
    pub chords: bool,
}

impl Layers {
    /// The chat's composer.
    pub const CHAT: Layers = Layers {
        global: true,
        remote: true,
        history: true,
        popups: true,
        burst: true,
        vim: true,
        chords: true,
    };

    /// An answer inside a question sheet: no popups, no history walk (Up and Down move in the
    /// answer), no image rows.
    pub const PLAIN: Layers = Layers {
        global: true,
        remote: false,
        history: false,
        popups: false,
        burst: true,
        vim: true,
        chords: true,
    };

    /// The bare area of the debug menu: the editor and nothing of the chat.
    pub const BARE: Layers = Layers {
        global: false,
        remote: false,
        history: false,
        popups: false,
        burst: true,
        vim: true,
        chords: true,
    };
}

/// What a burst, and the keys that type, do to the draft: the draft's paste, as one step of
/// Vim's history, recorded for `.` while Vim is inserting.
struct Typing {
    c: ComposerControllers,
}

impl BurstHost for Typing {
    fn paste(&self, text: &TextEditingController, pasted: &str) {
        paste_into(&self.c, text, pasted);
    }

    fn slash_context(&self, text: &TextEditingController) -> bool {
        self.c.draft.slash_context(text)
    }

    fn typing(&self) -> bool {
        self.c.vim.types_text()
    }
}

/// A paste as the draft takes it (a placeholder, a quote, an image), or as plain text.
fn paste_into(c: &ComposerControllers, text: &TextEditingController, pasted: &str) {
    let draft = &c.draft;
    let paste = || {
        if !draft.paste(pasted) {
            text.insert(pasted);
        }
    };
    if c.vim.enabled() {
        c.vim.transaction(paste);
        if c.vim.mode() != VimMode::Normal {
            c.vim.record_text(pasted);
        }
    } else {
        paste();
    }
}

/// The layers around the field, and the field.
#[derive(Clone)]
pub struct Keys {
    pub c: ComposerControllers,
    /// The thread of the clipboard's picture; none: no image.
    pub thread: Option<ThreadId>,
    /// The page's intents (`PickIntent`, `QueueDraftIntent`, `VimToggledIntent`, the draft keys').
    pub tell: Rc<dyn Fn(AnyIntent)>,
    /// Enter, or the key bound to submit; none: Enter breaks the line (the bare area).
    pub submit: Option<Rc<dyn Fn()>>,
    /// The page's keys of an empty draft; none outside the page.
    pub gate: Option<Gate>,
    pub field: Field,
    pub layers: Layers,
    /// The keys the owner of the composer reads first (a sheet's Esc, Ctrl+C, Tab).
    pub owner: Option<TakeKey>,
}

/// Whether two closures are the same one (a page makes them once; a new one is a change).
fn same<T: ?Sized>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Equal when it is the same composer with the same wishes. `tell` is the box's own, not a prop.
impl PartialEq for Keys {
    fn eq(&self, other: &Keys) -> bool {
        self.c == other.c
            && self.thread == other.thread
            && same(&self.submit, &other.submit)
            && self.gate == other.gate
            && self.field == other.field
            && self.layers == other.layers
            && same(&self.owner, &other.owner)
    }
}

impl_widget!(stateless eq Keys);

impl StatelessWidget for Keys {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        // a layer is there while its controller is on: the stack is made again as one of them
        // moves (the field keeps its state by its `GlobalKey`)
        let c = &self.c;
        // the draft is in it: shell mode's `!` takes the placeholder away
        let on: [Rc<dyn Listenable>; 5] = [
            Rc::new(c.draft.clone()),
            Rc::new(c.vim.clone()),
            c.slash.shown().clone(),
            c.mentions.session().clone(),
            c.remote.listenable(),
        ];
        let on = <dyn Listenable>::merge(on.map(Some));
        let me = self.clone();
        ListenableBuilder::new(Rc::new(on), move |_, _| {
            // the mode shows in the caret
            let shape = if me.c.vim.enabled() {
                match me.c.vim.mode() {
                    VimMode::Insert => CursorShape::Bar,
                    VimMode::Normal => CursorShape::Block,
                    VimMode::Replace => CursorShape::Underline,
                }
            } else {
                CursorShape::TerminalDefault
            };
            me.stack(shape)
        })
        .into()
    }
}

impl Keys {
    /// Vim is on and in Normal mode, and this composer has Vim's keys.
    fn normal(&self) -> bool {
        self.layers.vim && self.c.vim.enabled() && self.c.vim.mode() == VimMode::Normal
    }

    fn area(&self, shape: CursorShape) -> AnyWidget {
        let c = &self.c;
        let on_paste = {
            let c = c.clone();
            move |pasted: &str| {
                // a real paste lets what a burst holds go in first and ends the burst's window
                c.burst.flush(&Typing { c: c.clone() }, &c.text);
                c.burst.clear_after_explicit_paste();
                if c.history.searching() {
                    c.history.paste(pasted);
                } else if c.vim.searching().is_some() {
                    c.vim.query().insert(pasted);
                } else {
                    paste_into(&c, &c.text, pasted);
                }
                true
            }
        };
        let mut area = TextArea::new()
            .controller(c.text.clone())
            .focus_node(c.node.clone())
            .cursor_shape(shape)
            .min_lines(1)
            .max_lines(self.field.max_lines)
            .autofocus(self.field.autofocus)
            // Normal mode: the caret, a selection and Ctrl+C work, plain characters are not
            // input and go up to the Shortcuts of `VimKeys`
            .read_only(self.normal())
            // the oracle draws the selection reversed
            .selection_style(Style::new().attrs(Attrs::REVERSE))
            .placeholder_style(Style::new().attrs(Attrs::DIM))
            .on_paste(on_paste);
        // shell mode shows no placeholder
        if let Some(words) = self.field.placeholder.filter(|_| !c.draft.shell()) {
            area = area.placeholder(words);
        }
        let area: AnyWidget = IgnorePointer::new()
            .ignoring(self.field.passive)
            .child(area)
            .into();
        area.with_key(c.field.key())
    }

    /// The layers, nearest the field (asked first) outwards as they are wrapped.
    fn stack(&self, shape: CursorShape) -> AnyWidget {
        let (c, l) = (&self.c, self.layers);
        let mut w = self.area(shape);
        if let Some(owner) = self.owner.clone() {
            w = EditingKeys::new(yielding(move |text, key, here| owner(text, key, here)), w)
                .controller(c.text.clone())
                .into();
        }
        if l.global {
            w = GlobalKeys {
                c: c.clone(),
                thread: self.thread.clone(),
                tell: self.tell.clone(),
                child: w,
            }
            .into();
        }
        // the page's keys of an empty draft come before the burst: it holds a first char back (`?`
        // and the banner's digits are keys of the page before they are typing, as the oracle's
        // chat asks them before the composer)
        if let Some(gate) = &self.gate {
            w = DraftKeys {
                c: c.clone(),
                gate: gate.clone(),
                tell: self.tell.clone(),
                child: w,
            }
            .into();
        }
        if l.burst {
            w = BurstKeys {
                text: c.text.clone(),
                burst: c.burst.clone(),
                host: Rc::new(Typing { c: c.clone() }),
                child: w,
            }
            .into();
        }
        if l.remote && !c.remote.is_empty() {
            w = RemoteImageKeys {
                text: c.text.clone(),
                remote: c.remote.clone(),
                child: w,
            }
            .into();
        }
        let normal = self.normal();
        // an operator waits for its motion: Up and Down are the motion's, not the history's
        if l.history && !c.vim.is_operator_pending() {
            let (move_up, move_down) = if normal {
                (VIM_NORMAL_MOVE_UP, VIM_NORMAL_MOVE_DOWN)
            } else {
                (EDITOR_MOVE_UP, EDITOR_MOVE_DOWN)
            };
            w = HistoryKeys {
                history: c.history.clone(),
                move_up,
                move_down,
                child: w,
            }
            .into();
        }
        if l.popups && (c.slash.is_open() || c.mentions.is_open()) {
            w = PopupKeys {
                text: c.text.clone(),
                slash: c.slash.clone(),
                mentions: c.mentions.clone(),
                tell: self.tell.clone(),
            }
            .over(w);
        }
        if l.vim && c.vim.enabled() {
            w = VimKeys {
                vim: c.vim.clone(),
                child: w,
            }
            .into();
        }
        w = EditKeys {
            c: c.clone(),
            submit: self.submit.clone(),
            tell: self.tell.clone(),
            child: w,
        }
        .into();
        // Normal mode's keys would be shadowed by the chords' prefixes
        if l.chords && !normal {
            w = EditorChords {
                host: Rc::new(c.draft.clone()),
                child: w,
            }
            .into();
        }
        // what comes from outside (the clipboard's picture, the editor's text, the history file)
        match &self.thread {
            Some(thread) => ComposerEffects {
                thread: thread.clone(),
                text: c.text.clone(),
                draft: Rc::new(c.draft.clone()),
                clipboard: c.clipboard.clone(),
                history: c.history.clone(),
                asks: c.draft.asks(),
                child: w,
            }
            .into(),
            None => w,
        }
    }
}

// ----------------------------------------------------------------------- the composer --

/// The prompt, the remote image rows, the thumbnails and the field.
#[derive(Clone, PartialEq)]
pub struct ChatComposer {
    pub keys: Keys,
    /// Input is off: the draft stays and is not drawn, the words stand in its place.
    pub off: Option<&'static str>,
}

impl_widget!(stateless eq ChatComposer);

impl StatelessWidget for ChatComposer {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let table = chat_strings::of(cx);
        if let Some(off) = self.off {
            // the dim `›` and the words, the draft not drawn, no caret
            return rtwk::widgets::Text::new([table.prompt, off].concat())
                .style(tokens.dim())
                .into();
        }
        let words = strings::of(cx);
        let chat = l10n::of(cx).chat;
        let c = self.keys.c.clone();
        let mut keys = self.keys.clone();
        if keys.field.placeholder.is_none() {
            keys.field.placeholder = Some(chat.placeholder);
        }
        let passive = keys.field.passive;
        let remote = c.remote.clone();
        let history = c.history.clone();
        let field: AnyWidget = keys.into();
        let draft = c.draft.clone();
        let mark = ListenableBuilder::new(Rc::new(draft.clone()), move |_, _| {
            if draft.shell() {
                // `Span::from("!").light_red().bold()`
                prompt(words.shell_prompt, tokens.shell().attrs(Attrs::BOLD))
            } else {
                Prompt {
                    label: table.prompt,
                    style: tokens.bold(),
                }
                .into()
            }
        });
        let draft_row = Row::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(mark)
            .child(Expanded::new(1, field));
        // the thumbnails of the local images stand while the history search is not over the draft
        let thumbnails = {
            let (draft, history) = (c.draft, history);
            let changes = <dyn Listenable>::merge([
                Some(Rc::new(draft.clone()) as Rc<dyn Listenable>),
                Some(Rc::new(history.clone()) as Rc<dyn Listenable>),
            ]);
            ListenableBuilder::new(Rc::new(changes), move |_, _| {
                let images: Vec<Thumb> = draft
                    .all()
                    .into_iter()
                    .filter_map(|e| match e.what {
                        What::Image(path) => Some(Thumb {
                            label: e.label.to_string(),
                            path: (*path).clone(),
                        }),
                        _ => None,
                    })
                    .collect();
                if history.searching() || passive {
                    SizedBox::shrink().into()
                } else {
                    AttachmentThumbnails { images }.into()
                }
            })
        };
        let body = Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Min)
            .child(RemoteImagesBar::new(remote))
            // the draft is measured first, then what is left is the thumbnails'
            .child(Flexible::new(1, thumbnails))
            .child(AnyWidget::from(draft_row).with_key(Key::value("draft")));
        Aura { child: body.into() }.into()
    }
}

// ----------------------------------------------------------------------------- the box --

/// The composer in the session page's bottom pane: the options views of the `@`, `$` and `/`
/// popups (in the layout, above the prompt surface, each in the flex-1000 loose slot of its own
/// view; at most one is open), the voice strip, and the prompt surface around the composer, which
/// the page may wrap (the sparkle).
///
/// The box is where the composer's keys and popups reach the page: every intent they raise
/// (`PickIntent`, `QueueDraftIntent`, the draft keys') comes to its state and is asked of the
/// `Actions` above it (`intents::raise`), so `chat.keys.tell` is the box's and the page gives none.
#[derive(Clone)]
pub struct ComposerBox {
    pub chat: ChatComposer,
    pub voice: AnyWidget,
    /// What the page puts around the prompt surface.
    pub around: Option<Rc<dyn Fn(AnyWidget) -> AnyWidget>>,
}

impl PartialEq for ComposerBox {
    fn eq(&self, other: &ComposerBox) -> bool {
        self.chat == other.chat && self.voice == other.voice && same(&self.around, &other.around)
    }
}

impl_widget!(stateful eq ComposerBox);

impl ComposerBox {
    /// Mounts this box as a column child. It is inflexible, so it asks for the whole axis: an open
    /// popup takes the rows above the draft before the hints under it do, and the pane clips what
    /// does not fit at its end.
    pub fn slot(self) -> AnyWidget {
        AnyWidget::from(self).with_key(Key::value("composer-box"))
    }
}

/// Nothing to keep: the state only turns what the keys raise into the page's `Actions`.
pub struct BoxState;

impl StatefulWidget for ComposerBox {
    type State = BoxState;

    fn create_state(&self) -> BoxState {
        BoxState
    }
}

impl State for BoxState {
    type Widget = ComposerBox;
    type Msg = AnyIntent;

    fn update(&mut self, intent: AnyIntent, _: &ComposerBox, cx: &mut Cx<'_, Self>) -> Rebuild {
        Actions::maybe_invoke(cx, &intent);
        Rebuild::No
    }

    fn build(&self, w: &ComposerBox, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let tell: Rc<dyn Fn(AnyIntent)> = cx.local_sender();
        let mut chat = w.chat.clone();
        chat.keys.tell = tell.clone();
        let keys = &chat.keys;
        let (mentions, slash, passive) = (
            keys.c.mentions.clone(),
            keys.c.slash.clone(),
            keys.field.passive,
        );
        let surface = BoxWidget::new()
            .style(tokens.prompt_surface(cx, false))
            .padding(EdgeInsets::only(0, 1, 1, 1))
            .child(ambient::reserve(chat));
        let surface: AnyWidget = match &w.around {
            Some(around) => around(surface.into()),
            None => surface.into(),
        };
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .overflow_intended(true);
        if !passive {
            column = column
                .child(MentionOptions { mentions }.widget())
                .child(SlashOptions { slash, tell }.widget());
        }
        column
            .child(w.voice.clone())
            .child(surface.with_key(Key::value("composer")))
            .into()
    }
}
