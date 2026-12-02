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

use std::ops::Range;
use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Handler;
use rtwk::Key;
use rtwk::LayoutBuilder;
use rtwk::StatelessWidget;
use rtwk::binding::AppBinding;
use rtwk::editing::EditingKeys;
use rtwk::editing::TakeKey;
use rtwk::editing::TextArea;
use rtwk::editing::TextEditingController;
use rtwk::focus::Action;
use rtwk::focus::ActionCx;
use rtwk::focus::Actions;
use rtwk::focus::FocusNode;
use rtwk::focus::KeyPress;
use rtwk::foundation::Listenable;
use rtwk::foundation::ListenableBuilder;
use rtwk::gestures::IgnorePointer;
use rtwk::gestures::Listener;
use rtwk::gestures::PointerEvent;
use rtwk::hooks::HookBuilder;
use rtwk::impl_widget;
use rtwk::layout::BoxConstraints;
use rtwk::layout::BoxWidget;
use rtwk::layout::ConstrainedBox;
use rtwk::layout::UNBOUNDED;
use rtwk::layout::Column;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::EdgeInsets;
use rtwk::layout::Expanded;
use rtwk::layout::Flexible;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Padding;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::scroll::ScrollController;
use rtwk::style::Attrs;
use rtwk::style::CursorShape;
use rtwk::style::Style;
use rtwk::widgets::Text;

use codex_tui_core::commands::{CommandFlags, ServiceTierCommand};
use codex_tui_core::data::links::web_destination;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::fixed::{ENTER, FIELD_DELETE_BACKWARD, FIELD_DELETE_FORWARD, TAB};
use codex_tui_core::kit::history::SearchStatus;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::screens::composer::restricted::Restricted;

use crate::app::theme::Tokens;
use crate::keymap::holds_ctrl_or_alt;
use crate::keymap::press::yielding;
use crate::keymap::pressed_fixed;
use crate::l10n::strings as l10n;
use crate::pages::session::composer::strings;
use crate::pages::session::composer::variants::prompt;
use crate::pages::session::footer::Aura;
use crate::pages::session::footer::Prompt;
use crate::pages::session::footer::Sparkle;
use crate::pages::session::reading::{At, ModeKeys};
use crate::pages::session::strings as chat_strings;
use crate::pages::session::thread_ui::ThreadUi;
use crate::sheets::pets::ambient;
use codex_tui_core::keymap::actions::EDITOR_MOVE_DOWN;
use codex_tui_core::keymap::actions::EDITOR_MOVE_UP;
use codex_tui_core::keymap::actions::VIM_NORMAL_MOVE_DOWN;
use codex_tui_core::keymap::actions::VIM_NORMAL_MOVE_UP;

use super::chords::EditorChords;
use super::controllers::ComposerControllers;
use super::draft::AtomStops;
use super::draft::DraftController;
use super::draft::What;
use super::edit_keys::DraftKeys;
use super::edit_keys::EditKeys;
use super::edit_keys::Gate;
use super::edit_keys::GlobalKeys;
use super::edit_keys::SubmitDraftIntent;
use super::effects::Asking;
use super::effects::ComposerEffects;
use super::history::HistoryKeys;
use super::history::HistoryLink;
use super::images::AttachmentThumbnails;
use super::images::RemoteImageKeys;
use super::images::RemoteImagesBar;
use super::images::Thumb;
use super::images::remote_window;
use super::paste::BurstHost;
use super::paste::BurstKeys;
use super::paste::PasteTab;
use super::popups::PopupKeys;
use super::popups::options::MentionOptions;
use super::popups::options::SlashOptions;
use super::restricted::RestrictedKeys;
use super::vim::VimKeys;
use crate::pages::session::transcript::TranscriptModes;
use crate::pages::session::transcript::find::Phase;
use crate::widgets::composer_sparkle::SparkleController;
use rtwk::provider::Provider;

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
    /// A paste becomes a placeholder, a quote or an attached image, as the draft takes it; none:
    /// it goes in as it is (the bare area).
    pub placeholders: bool,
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
        placeholders: true,
    };

    /// An answer inside a question sheet: the history walk and search of the chat's messages, but
    /// no popups and no image rows.
    pub const PLAIN: Layers = Layers {
        global: true,
        remote: false,
        history: true,
        popups: false,
        burst: true,
        vim: true,
        chords: true,
        placeholders: true,
    };

    /// A draft that cannot be sent (`Restricted`): no walk, no popups, no image rows; the rest
    /// of the chat's.
    pub const RESTRICTED: Layers = Layers {
        remote: false,
        history: false,
        popups: false,
        ..Layers::CHAT
    };

    /// The bare area of the debug menu: the editor and nothing of the chat but the keys that hold
    /// in every mode (Vim's toggle, which the harness binds).
    pub const BARE: Layers = Layers {
        global: true,
        remote: false,
        history: false,
        popups: false,
        burst: true,
        vim: true,
        chords: true,
        placeholders: false,
    };
}

/// What a burst, and the keys that type, do to the draft: the draft's paste, as one step of
/// Vim's history, recorded for `.` while Vim is inserting.
struct Typing {
    c: ComposerControllers,
    queues: bool,
    placeholders: bool,
}

impl BurstHost for Typing {
    fn paste(&self, text: &TextEditingController, pasted: &str) {
        paste_into(&self.c, text, pasted, self.placeholders);
        // what the burst held went in as a paste (`handle_paste`): its Enter window is over
        self.c.burst.clear_after_explicit_paste();
    }

    fn typed(&self, text: &TextEditingController, typed: &str) {
        // the layers of Vim's Insert and Replace modes were not asked: the burst took the key
        let vim = &self.c.vim;
        if vim.enabled() && vim.mode() == VimMode::Replace {
            vim.type_text(typed);
            return;
        }
        let mut chars = typed.chars();
        let single = chars.next().filter(|_| chars.next().is_none());
        if !single.is_some_and(|ch| self.c.draft.apply_skill_punctuation(ch)) {
            text.insert(typed);
        }
        if vim.enabled() && vim.mode() != VimMode::Normal {
            vim.record_text(typed);
        }
    }

    fn slash_context(&self, text: &TextEditingController) -> bool {
        self.c.draft.slash_context(text)
    }

    fn typing(&self) -> bool {
        self.c.vim.types_text()
    }

    fn queues(&self) -> bool {
        self.queues
    }

    fn holds_skill_punctuation(&self, ch: char) -> bool {
        !(self.c.vim.enabled() && self.c.vim.mode() == VimMode::Replace)
            && self.c.draft.has_skill_punctuation(ch)
    }
}

/// What a paste burst holds goes into the draft now (the model gives a message back, a real paste
/// comes): typed text first, as the oracle does before any other edit.
pub fn flush_burst(c: &ComposerControllers) {
    c.burst.flush(
        &Typing {
            c: c.clone(),
            queues: false,
            placeholders: true,
        },
        &c.text,
    );
}

/// A paste as the draft takes it (a placeholder, a quote, an image), or as plain text.
fn paste_into(
    c: &ComposerControllers,
    text: &TextEditingController,
    pasted: &str,
    placeholders: bool,
) {
    let draft = &c.draft;
    draft.take_skill_space();
    let paste = || {
        if placeholders && draft.paste(pasted) {
            return;
        }
        if c.vim.enabled() && c.vim.mode() == VimMode::Replace {
            c.vim.paste_text(pasted);
        } else {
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

/// The page's reader-mode keys wrapped under the composer's own layers.
#[derive(Clone)]
pub struct ModeWrap {
    pub ui: Rc<ThreadUi>,
    pub workspace: bool,
}

impl PartialEq for ModeWrap {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.workspace == other.workspace
    }
}

/// The layers around the field, and the field.
#[derive(Clone)]
pub struct Keys {
    pub c: ComposerControllers,
    /// The thread of the clipboard's picture; none: no image.
    pub thread: Option<ThreadId>,
    /// Enter, or the key bound to submit; none: Enter breaks the line (the bare area).
    pub submit: Option<Handler<()>>,
    /// The page's keys of an empty draft; none outside the page.
    pub gate: Option<Gate>,
    pub field: Field,
    pub layers: Layers,
    /// The keys the owner of the composer reads first (a sheet's Esc, Ctrl+C, Tab).
    pub owner: Option<TakeKey>,
    /// What the page lays over the keys before every layer but the owner's: the keys of the
    /// reader's modes (Find, select, copy ...), which come first while one is on.
    pub under: Option<ModeWrap>,
    /// Why the draft may only be edited and a few commands run (`restricted.rs`); none: whole.
    pub restricted: Option<Restricted>,
}

/// Whether two `TakeKey` closures are the same one (made once per state).
fn same_take(a: &Option<TakeKey>, b: &Option<TakeKey>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Equal when it is the same composer with the same wishes.
impl PartialEq for Keys {
    fn eq(&self, other: &Keys) -> bool {
        self.c == other.c
            && self.thread == other.thread
            && self.submit == other.submit
            && self.gate == other.gate
            && self.field == other.field
            && self.layers == other.layers
            && same_take(&self.owner, &other.owner)
            && self.under == other.under
            && self.restricted == other.restricted
    }
}

/// Forwards `SubmitDraftIntent` (invoked by `EditKeys` / `RestrictedKeys`) to `Keys::submit`.
struct SubmitAction(Handler<()>);

impl Action<SubmitDraftIntent> for SubmitAction {
    fn invoke(&self, _: &SubmitDraftIntent, cx: &mut ActionCx<'_>) {
        cx.emit(&self.0, ());
    }
}

impl_widget!(stateless eq Keys);

impl StatelessWidget for Keys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        // a layer is there while its controller is on: the stack is made again as one of them
        // moves (the field keeps its state by its `GlobalKey`)
        let c = &self.c;
        let tokens = Tokens::of(cx);
        let owns_scroll = Provider::<OwnsRightMargin>::maybe_of(cx, true).is_some();
        let sparkle = Provider::<SparkleController>::maybe_of(cx, true).map(|s| (*s).clone());
        // the draft is in it: shell mode's `!` takes the placeholder away; history and highlights
        // rebuild the range styler when a search match or highlight changes
        let on: [Rc<dyn Listenable>; 6] = [
            Rc::new(c.draft.clone()),
            Rc::new(c.vim.clone()),
            c.slash.shown().clone(),
            c.mentions.session().clone(),
            Rc::new(c.history.clone()),
            c.highlights.clone(),
        ];
        let on = <dyn Listenable>::merge(on.map(Some));
        let me = self.clone();
        let body: AnyWidget = ListenableBuilder::new(Rc::new(on), move |_, _| {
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
            me.stack(shape, sparkle.clone(), &tokens, owns_scroll)
        })
        .into();
        match &self.submit {
            Some(submit) => Actions::new(body).action(SubmitAction(submit.clone())).into(),
            None => body,
        }
    }
}

/// The user is typing: the draft says when (the approvals wait for the pause, the oracle's
/// `APPROVAL_PROMPT_TYPING_IDLE_DELAY`) of the keys that reach the field of `text`, the draft's or
/// a search query's. It takes no key.
#[derive(Clone)]
pub struct TypingNote {
    pub draft: DraftController,
    pub text: TextEditingController,
    pub child: AnyWidget,
}

impl PartialEq for TypingNote {
    fn eq(&self, other: &Self) -> bool {
        // the draft goes with its text
        self.text == other.text && self.child == other.child
    }
}

impl_widget!(stateless eq TypingNote);

impl StatelessWidget for TypingNote {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let Some(clock) = AppBinding::maybe_of(cx).map(|binding| binding.clock()) else {
            return self.child.clone();
        };
        let draft = self.draft.clone();
        EditingKeys::new(
            move |_, key, _| {
                if counts_as_typing(key) {
                    draft.keyed(clock.now());
                }
                false
            },
            self.child.clone(),
        )
        .controller(self.text.clone())
        .into()
    }
}

/// Whether the oracle counts the key as typing (characters, Backspace, Delete, Enter and Tab
/// without Ctrl or Alt).
fn counts_as_typing(key: &KeyPress) -> bool {
    !holds_ctrl_or_alt(key)
        && (key.text().is_some()
            || pressed_fixed(FIELD_DELETE_BACKWARD, key)
            || pressed_fixed(FIELD_DELETE_FORWARD, key)
            || pressed_fixed(ENTER, key)
            || pressed_fixed(TAB, key))
}

impl Keys {
    /// Vim is on and in Normal mode, and this composer has Vim's keys.
    fn normal(&self) -> bool {
        self.layers.vim && self.c.vim.enabled() && self.c.vim.mode() == VimMode::Normal
    }

    fn area(
        &self,
        shape: CursorShape,
        sparkle: Option<SparkleController>,
        tokens: &Tokens,
        owns_scroll: bool,
    ) -> AnyWidget {
        let c = &self.c;
        let on_paste = {
            let c = c.clone();
            // an offline draft shows what Enter would run at once
            let expand = self.restricted.is_some_and(Restricted::expands_on_paste);
            let placeholders = self.layers.placeholders;
            move |pasted: &str| {
                // a real paste lets what a burst holds go in first and ends the burst's window
                flush_burst(&c);
                c.burst.clear_after_explicit_paste();
                if c.history.searching() {
                    c.history.paste(pasted);
                } else if c.vim.searching().is_some() {
                    c.vim.query().insert(pasted);
                } else {
                    if let Some(sparkle) = &sparkle {
                        let current = c.text.text();
                        sparkle.pasted(
                            pasted,
                            &current,
                            c.text.selection().extent_offset,
                            current.is_empty() && !c.draft.shell(),
                        );
                    }
                    paste_into(&c, &c.text, pasted, placeholders);
                    if expand {
                        c.draft.expand_pastes();
                    }
                }
                true
            }
        };
        let draft = c.draft.clone();
        let styler_draft = c.draft.clone();
        let element_style = tokens.info();
        let plugin_style = tokens.accent();
        let highlights = c.highlights.value();
        let search_query = (c.history.searching() && c.history.status() == SearchStatus::Match)
            .then(|| history_search_query(&c.history))
            .filter(|q| !q.is_empty());
        let search_shell = c.draft.shell();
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
            .caret_stops(move |own| Rc::new(AtomStops::new(own, draft.clone())))
            .styled(move |line| {
                style_composer_line(
                    line,
                    &styler_draft,
                    &element_style,
                    &plugin_style,
                    &highlights,
                    search_query.as_deref(),
                    search_shell,
                )
            })
            .on_paste(on_paste);
        if owns_scroll {
            area = area.scroll_controller(c.scroll.clone());
        }
        // shell mode shows no placeholder
        if let Some(words) = self.field.placeholder.filter(|_| !c.draft.shell()) {
            area = area.placeholder(words);
        }
        // rtwk's `caret_stops` applies to keys only, not mouse clicks/double-clicks/drags
        let pointer_draft = c.draft.clone();
        let area: AnyWidget = area.into();
        let area: AnyWidget = HookBuilder::new(move |h| {
            let d = pointer_draft.clone();
            let align = h.callback(move |_: PointerEvent, _| d.align_pointer_selection());
            Listener::new()
                .on_pointer_down(align.clone())
                .on_pointer_move(align.clone())
                .on_pointer_up(align)
                .child(area.clone())
                .into()
        })
        .into();
        let area: AnyWidget = IgnorePointer::new()
            .ignoring(self.field.passive)
            .child(area)
            .into();
        area.with_key(c.field.key())
    }

    /// The layers, nearest the field (asked first) outwards as they are wrapped.
    fn stack(
        &self,
        shape: CursorShape,
        sparkle: Option<SparkleController>,
        tokens: &Tokens,
        owns_scroll: bool,
    ) -> AnyWidget {
        let (c, l) = (&self.c, self.layers);
        let submits = self.submit.is_some();
        let mut w = self.area(shape, sparkle, tokens, owns_scroll);
        w = TypingNote {
            draft: c.draft.clone(),
            text: c.text.clone(),
            child: w,
        }
        .into();
        if let Some(owner) = self.owner.clone() {
            w = EditingKeys::new(yielding(move |text, key, here| owner(text, key, here)), w)
                .controller(c.text.clone())
                .into();
        }
        if let Some(mode) = &self.under {
            w = ModeKeys {
                ui: mode.ui.clone(),
                at: At::Composer,
                workspace: mode.workspace,
                child: w,
            }
            .into();
        }
        if let Some(mode) = self.restricted {
            w = RestrictedKeys {
                c: c.clone(),
                mode,
                submits,
                child: w,
            }
            .into();
        }
        if l.global {
            w = GlobalKeys {
                c: c.clone(),
                thread: self.thread.clone(),
                field: c.text.clone(),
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
                gate: *gate,
                child: w,
            }
            .into();
        }
        let host: Rc<dyn BurstHost> = Rc::new(Typing {
            c: c.clone(),
            queues: self.gate.as_ref().is_some_and(|gate| gate.queues),
            placeholders: l.placeholders,
        });
        // a popup's keys come before the burst's, as the oracle asks the popup first: `/` accepts
        // the highlighted command as text, it is no char for the burst to hold back; only the
        // Tab of a paste is asked before them
        if l.burst {
            w = PasteTab {
                text: c.text.clone(),
                burst: c.burst.clone(),
                host: host.clone(),
                child: w,
            }
            .into();
        }
        if l.popups && (c.slash.is_open() || c.mentions.is_open()) {
            w = PopupKeys {
                text: c.text.clone(),
                slash: c.slash.clone(),
                mentions: c.mentions.clone(),
                running: self.gate.as_ref().is_some_and(|gate| gate.running),
            }
            .over(w);
        }
        if l.burst {
            w = BurstKeys {
                text: c.text.clone(),
                burst: c.burst.clone(),
                host,
                child: w,
            }
            .into();
        }
        if l.remote {
            w = RemoteImageKeys {
                text: c.text.clone(),
                remote: c.remote.clone(),
                vim: l.vim.then(|| c.vim.clone()),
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
                normal,
                child: w,
            }
            .into();
        }
        if l.vim && c.vim.enabled() {
            w = VimKeys {
                vim: c.vim.clone(),
                submits,
                child: w,
            }
            .into();
        }
        w = EditKeys {
            c: c.clone(),
            submits,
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
                c: c.clone(),
                restricted: self.restricted,
                child: w,
            }
            .into(),
            None if l.history => Asking {
                asks: c.history.asks(),
                child: HistoryLink {
                    history: c.history.clone(),
                    child: w,
                }
                .into(),
            }
            .into(),
            None => w,
        }
    }
}

// ----------------------------------------------------------------------- the composer --

/// Marker provided by `ComposerBox` so `ChatComposer` renders the 1-cell overflow-arrow right
/// margin directly inside `draft_row` without double-padding standalone variants.
#[derive(Clone, Copy, PartialEq, Eq)]
struct OwnsRightMargin;

/// The composer's right-margin `↑`/`↓` overflow arrows driven by `TextArea`'s `ScrollController`.
#[derive(Clone, PartialEq)]
struct OverflowArrows {
    scroll: ScrollController,
}

impl_widget!(stateless eq OverflowArrows);

impl StatelessWidget for OverflowArrows {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let dim = Tokens::of(cx).dim();
        let scroll = self.scroll.clone();
        ListenableBuilder::new(Rc::new(self.scroll.clone()), move |_, _| {
            let Ok(pos) = scroll.try_position() else {
                return SizedBox::fixed(1, 1).into();
            };
            let up = pos.pixels() > 0;
            let down = pos.pixels() < pos.max_scroll_extent();
            if !up && !down {
                return SizedBox::fixed(1, 1).into();
            }
            let h = i32::try_from(pos.viewport_dimension()).unwrap_or(1).max(1);
            if h == 1 {
                let glyph = if down { "↓" } else { "↑" };
                return SizedBox::fixed(1, 1)
                    .child(Text::line(glyph).style(dim.clone()))
                    .into();
            }
            let top = if up { "↑" } else { " " };
            let bottom = if down { "↓" } else { " " };
            let mut col = Column::new()
                .main_axis_size(MainAxisSize::Max)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Text::line(top).style(dim.clone()));
            if h > 2 {
                col = col.child(Expanded::new(1, SizedBox::shrink()));
            }
            col = col.child(Text::line(bottom).style(dim.clone()));
            SizedBox::fixed(1, h).child(col).into()
        })
        .into()
    }
}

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
        let right_margin = Provider::<OwnsRightMargin>::maybe_of(cx, true).is_some();
        if let Some(off) = self.off {
            // the dim `›` and the words, the draft not drawn, no caret
            let text = rtwk::widgets::Text::new([table.prompt, off].concat()).style(tokens.dim());
            return if right_margin {
                Padding::new(EdgeInsets::only(0, 0, 1, 0), text).into()
            } else {
                text.into()
            };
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
        let thread = self.keys.thread.clone();
        let draft = c.draft.clone();
        let mark: AnyWidget = ListenableBuilder::new(Rc::new(draft.clone()), move |_, _| {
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
        })
        .into();
        // the thumbnails of the local images stand while the history search is not over the draft
        let thumbnails: AnyWidget = {
            let (draft, history) = (c.draft, history);
            let changes = <dyn Listenable>::merge([
                Some(Rc::new(draft.clone()) as Rc<dyn Listenable>),
                Some(Rc::new(history.clone()) as Rc<dyn Listenable>),
            ]);
            ListenableBuilder::new(Rc::new(changes), move |_, _| -> AnyWidget {
                let thread = thread.clone().unwrap_or_else(|| ThreadId::new(""));
                let images: Vec<Thumb> = draft
                    .all()
                    .into_iter()
                    .filter_map(|e| match e.what {
                        What::Image(path) => Some(Thumb {
                            label: e.label.to_string(),
                            path: (*path).clone(),
                            sequence: e.born,
                        }),
                        _ => None,
                    })
                    .collect();
                if history.searching() || passive {
                    SizedBox::shrink().into()
                } else {
                    AttachmentThumbnails { thread, images }.into()
                }
            })
            .into()
        };
        // how many image rows there are decides what the page leaves the field
        let rows = remote.clone();
        let scroll = c.scroll;
        ListenableBuilder::new(Rc::new(remote.listenable()), move |cx, _| -> AnyWidget {
            let window = remote_window(cx, rows.len());
            let mut keys = keys.clone();
            keys.field.max_lines = window.field_lines;
            let draft_row: AnyWidget = if right_margin {
                let mark = mark.clone();
                let scroll = scroll.clone();
                LayoutBuilder::new(move |_, constraints| {
                    let mut row = Row::new()
                        .cross_axis_alignment(CrossAxisAlignment::Start)
                        .child(mark.clone())
                        .child(Expanded::new(1, keys.clone()));
                    if constraints.max_width > 2 {
                        row = row.child(OverflowArrows {
                            scroll: scroll.clone(),
                        });
                    }
                    row.into()
                })
                .into()
            } else {
                Row::new()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .child(mark.clone())
                    .child(Expanded::new(1, keys))
                    .into()
            };
            let remote_right = i32::from(right_margin);
            let body = Column::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .main_axis_size(MainAxisSize::Min)
                // the rows stand over the field, not over the prompt mark
                .child(Padding::new(
                    EdgeInsets::only(2, 0, remote_right, 0),
                    RemoteImagesBar::new(rows.clone()).max_rows(window.rows_shown),
                ))
                // the draft is measured first, then what is left is the thumbnails'
                .child(Flexible::new(1, thumbnails.clone()))
                .child(draft_row.with_key(Key::value("draft")));
            // the pane leaves the page its transcript: the rest of the rows go to the thumbnails
            ConstrainedBox::new(
                BoxConstraints::new(0, UNBOUNDED, 0, window.height.unwrap_or(UNBOUNDED)),
                body,
            )
            .into()
        })
        .into()
    }
}

// ----------------------------------------------------------------------------- the box --

/// Configuration for wrapping `ComposerBox`'s prompt surface in [`Sparkle`], without needing a
/// placeholder child at the call site.
#[derive(Clone, PartialEq)]
pub struct SparkleSpec {
    pub ui: Rc<ThreadUi>,
    pub focus: FocusNode,
    pub eligible: bool,
    pub flags: CommandFlags,
    pub tiers: Vec<ServiceTierCommand>,
    pub shell: bool,
    pub hidden: bool,
    pub placeholder: &'static str,
}

impl SparkleSpec {
    fn mount(&self, child: AnyWidget) -> Sparkle {
        Sparkle {
            ui: self.ui.clone(),
            focus: self.focus.clone(),
            eligible: self.eligible,
            flags: self.flags,
            tiers: self.tiers.clone(),
            shell: self.shell,
            hidden: self.hidden,
            placeholder: self.placeholder,
            child,
        }
    }
}

/// The composer in the session page's bottom pane: the options views of the `@`, `$` and `/`
/// popups (in the layout, above the prompt surface, each in the flex-1000 loose slot of its own
/// view; at most one is open), the voice strip, and the prompt surface around the composer, which
/// the page may wrap (the sparkle).
///
/// Intents raised by the composer's keys (`PickIntent`, `QueueDraftIntent`, `VimToggledIntent`,
/// the draft keys') go straight to the `Actions` above the field via `KeyCx::invoke`; a tap on a
/// slash row invokes `PickIntent` via `Actions::maybe_invoke`.
#[derive(Clone, PartialEq)]
pub struct ComposerBox {
    pub chat: ChatComposer,
    pub voice: AnyWidget,
    /// Optional sparkle overlay wrapped around the prompt surface.
    pub sparkle: Option<SparkleSpec>,
}

impl_widget!(stateless eq ComposerBox);

impl ComposerBox {
    /// Mounts this box as a column child. It is inflexible, so it asks for the whole axis: an open
    /// popup takes the rows above the draft before the hints under it do, and the pane clips what
    /// does not fit at its end.
    pub fn slot(self) -> AnyWidget {
        AnyWidget::from(self).with_key(Key::value("composer-box"))
    }
}

impl StatelessWidget for ComposerBox {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let chat = self.chat.clone();
        let keys = &chat.keys;
        let (mentions, slash, passive) = (
            keys.c.mentions.clone(),
            keys.c.slash.clone(),
            keys.field.passive,
        );
        let padded = Padding::new(
            EdgeInsets::only(0, 1, 0, 1),
            Provider::value(OwnsRightMargin).child(ambient::reserve(chat)),
        );
        let surface = BoxWidget::new()
            .style(tokens.prompt_surface(cx, false))
            .child(Aura {
                child: padded.into(),
            });
        let surface: AnyWidget = match &self.sparkle {
            Some(spec) => spec.mount(surface.into()).into(),
            None => surface.into(),
        };
        let voice = self.voice.clone();
        let surface = surface.with_key(Key::value("composer"));
        let overlaid = Provider::<crate::pages::session::bottom_pane::OverlayPopups>::maybe_of(
            cx, true,
        )
        .is_some_and(|o| o.0);
        // the popups' rows are kept while Find has the keys and are not drawn (the oracle's
        // composer keeps `ActivePopup` under the footer)
        let column = move |find_open: bool| -> AnyWidget {
            let mut column = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .overflow_intended(true);
            if !passive && !find_open && !overlaid {
                column = column
                    .child(
                        MentionOptions {
                            mentions: mentions.clone(),
                        }
                        .widget(),
                    )
                    .child(
                        SlashOptions {
                            slash: slash.clone(),
                        }
                        .widget(),
                    );
            }
            column.child(voice.clone()).child(surface.clone()).into()
        };
        match Provider::<TranscriptModes>::maybe_of(cx, true).map(|modes| modes.find.phase.clone())
        {
            Some(phase) => ListenableBuilder::new(phase.clone(), move |_, _| {
                column(phase.value() != Phase::Closed)
            })
            .into(),
            None => column(false),
        }
    }
}

// ----------------------------------------------------------------------- range styling --

/// The active history-search query decoded back to raw characters (`↵` -> `\n`, `⇥` -> `\t`).
fn history_search_query(history: &super::history::HistoryController) -> String {
    history
        .query()
        .text()
        .chars()
        .map(|ch| match ch {
            '↵' => '\n',
            '⇥' => '\t',
            ch => ch,
        })
        .collect()
}

/// Computes per-line byte ranges and styles for `TextArea::styled`:
/// 1. Atomic elements (cyan, or magenta for bound `@plugin` mentions),
/// 2. Active custom highlight ranges,
/// 3. History-search match ranges (reversed + bold),
/// 4. OSC 8 web URL hyperlinks (`Style::link`, merged over existing styles).
fn style_composer_line(
    line: &str,
    draft: &DraftController,
    element_style: &Style,
    plugin_style: &Style,
    highlights: &[(Range<usize>, Style)],
    search_query: Option<&str>,
    search_shell: bool,
) -> Vec<(Range<usize>, Style)> {
    if line.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    for (range, is_plugin) in draft.styled_elements(line) {
        ranges.push((
            range,
            if is_plugin {
                plugin_style.clone()
            } else {
                element_style.clone()
            },
        ));
    }
    for (range, style) in highlights {
        let start = range.start.min(line.len());
        let end = range.end.min(line.len());
        if start < end {
            ranges.push((start..end, style.clone()));
        }
    }
    if let Some(query) = search_query {
        let search_style = Style::new().attrs(Attrs::REVERSE | Attrs::BOLD);
        let query = if search_shell {
            query.strip_prefix('!').unwrap_or(query)
        } else {
            query
        };
        for range in case_insensitive_match_ranges(line, query) {
            ranges.push((range, search_style.clone()));
        }
    }
    if line.contains("://") {
        web_link_ranges(line, &mut ranges);
    }
    ranges
}

/// Case-insensitive grapheme-aligned match ranges of `query` in `line`
/// (oracle `history_search.rs::case_insensitive_match_ranges`).
fn case_insensitive_match_ranges(line: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() || line.is_empty() {
        return Vec::new();
    }
    let query_lower: String = query.chars().flat_map(char::to_lowercase).collect();
    if query_lower.is_empty() {
        return Vec::new();
    }
    let mut folded = String::new();
    let mut folded_spans: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for (start, end) in rtwk::render::grapheme_boundaries(line) {
        let original = start..end;
        for lower in line[start..end].chars().flat_map(char::to_lowercase) {
            let folded_start = folded.len();
            folded.push(lower);
            folded_spans.push((folded_start..folded.len(), original.clone()));
        }
    }
    let mut ranges = Vec::new();
    let mut search_from = 0;
    let mut start_span = 0;
    let mut end_span = 0;
    while search_from <= folded.len()
        && let Some(relative_start) = folded[search_from..].find(&query_lower)
    {
        let folded_start = search_from + relative_start;
        let folded_end = folded_start + query_lower.len();
        while start_span < folded_spans.len() && folded_spans[start_span].0.end <= folded_start {
            start_span += 1;
        }
        while end_span < folded_spans.len() && folded_spans[end_span].0.end < folded_end {
            end_span += 1;
        }
        if let (Some(first), Some(last)) = (folded_spans.get(start_span), folded_spans.get(end_span))
        {
            let range = first.1.start..last.1.end;
            if ranges.last() != Some(&range) {
                ranges.push(range);
            }
        }
        search_from = folded_end;
    }
    ranges
}

/// Appends OSC 8 web URL link styles for every valid `http`/`https` URL token in `line`
/// (oracle `terminal_hyperlinks.rs::web_links_in_text`).
fn web_link_ranges(line: &str, out: &mut Vec<(Range<usize>, Style)>) {
    let base = line.as_ptr() as usize;
    for raw_token in line.split_whitespace() {
        let trimmed_start = raw_token
            .find(|ch: char| !is_leading_punctuation(ch))
            .unwrap_or(raw_token.len());
        let trimmed_end = trailing_url_end(&raw_token[trimmed_start..]) + trimmed_start;
        if trimmed_start >= trimmed_end {
            continue;
        }
        let candidate = &raw_token[trimmed_start..trimmed_end];
        let Some(destination) = web_destination(candidate) else {
            continue;
        };
        let start = (raw_token.as_ptr() as usize - base) + trimmed_start;
        let end = start + candidate.len();
        out.push((start..end, Style::new().link(destination)));
    }
}

fn is_leading_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | '.' | ';' | '!' | '\'' | '"'
    )
}

fn trailing_url_end(candidate: &str) -> usize {
    let mut balances = [0isize; 4];
    for ch in candidate.chars() {
        match ch {
            '(' => balances[0] += 1,
            ')' => balances[0] -= 1,
            '[' => balances[1] += 1,
            ']' => balances[1] -= 1,
            '{' => balances[2] += 1,
            '}' => balances[2] -= 1,
            '<' => balances[3] += 1,
            '>' => balances[3] -= 1,
            _ => {}
        }
    }
    let mut end = candidate.len();
    while end > 0 {
        let remaining = &candidate[..end];
        let Some(ch) = remaining.chars().next_back() else {
            break;
        };
        let balance = match ch {
            ')' => Some(&mut balances[0]),
            ']' => Some(&mut balances[1]),
            '}' => Some(&mut balances[2]),
            '>' => Some(&mut balances[3]),
            _ => None,
        };
        let trim = if let Some(balance) = balance {
            let unmatched = *balance < 0;
            *balance += 1;
            unmatched
        } else {
            matches!(ch, ',' | '.' | ';' | '!' | '\'' | '"')
                || ch == '?'
                    && match remaining.chars().rev().nth(1) {
                        Some(')') => balances[0] < 0,
                        Some(']') => balances[1] < 0,
                        Some('}') => balances[2] < 0,
                        Some('>') => balances[3] < 0,
                        _ => false,
                    }
        };
        if !trim {
            break;
        }
        end -= ch.len_utf8();
    }
    end
}
