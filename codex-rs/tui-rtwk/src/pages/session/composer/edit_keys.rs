//! The keys of the draft itself: three `EditingKeys` layers, each asked in its place of the stack
//! (box_.rs), and the editor's chords' host.
//!
//! - [`GlobalKeys`], nearest the field, before every other layer: the keys that hold in every
//!   mode (`clear_for_ctrl_c`, the Vim toggle, the clipboard's picture). They end what a burst
//!   holds first, as the oracle does before a key that changes the draft.
//! - [`EditKeys`], after the popups, history and Vim: the Composer context's keys (`submit`,
//!   `queue`, Tab), undo and redo of the plain draft, and the Editor context's actions, which the
//!   draft does whole-element (`DraftController::do_editor`). A key the user remapped away from
//!   an editor action is swallowed, so the field's own default for it does not come back.
//! - [`DraftKeys`], the page's, after the global keys and before the burst (which holds a first
//!   char back): the page's keys that the field takes before any `Shortcuts` above it can see
//!   them, so they cannot go up by themselves. Plain characters it takes as text (`?` on an
//!   empty draft, a banner's digit) and keys it eats as its own (`←`, `Shift+←`, `PageUp` and
//!   `PageDown`, which move its caret by rows and to the text's ends, `Ctrl+Home`, `Ctrl+End`) are raised as intents through `tell` (`intents::raise`, the box's relay), the
//!   page's `Actions` decide. TEMPORARY: row G43 of rtwk-gaps.md, it goes when
//!   `KeyCx::invoke(intent)` lands (the field calls `Actions::maybe_invoke` from its context
//!   after a handler, and this layer, `tell` and the box's relay are gone). What the field does
//!   NOT take (Tab, Esc, Ctrl+D at the end of the text, Alt+<, Alt+>) is not here: it goes up as a key does in Flutter, to the page's `Shortcuts` and
//!   `Actions` (`chat_keys.rs`, `action_table.rs`), whose actions ask the draft themselves. It
//!   asks nothing of the layers after it: a history or Vim search types in its own field, and
//!   the popups' keys are none of the page's. The banner's Esc is the page's ladder's (a step
//!   of `page_actions::escape`); only its digits are here, which the field would type.
//!
//! The editor's action table here is the one meaning of "which key is which edit" in the
//! composer; Vim's Insert and Replace carry the same actions through the draft
//! (`VimDraft::editor`).

use std::rc::Rc;
use std::sync::LazyLock;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::StatelessWidget;
use rtwk::binding::AppBinding;
use rtwk::binding::InputListener;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextEditingController;
use rtwk::focus::AnyIntent;
use rtwk::focus::KeyPress;
use rtwk::impl_widget;
use rtwk::provider::Provider;
use rtwk_core::input::InputEvent;
use rtwk_core::input::KeyKind;

use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::*;
use codex_tui_core::keymap::fixed::CLEAR_FOR_CTRL_C;
use codex_tui_core::keymap::fixed::ENTER;
use codex_tui_core::keymap::fixed::FIELD_DOWN;
use codex_tui_core::keymap::fixed::FIELD_UP;
use codex_tui_core::keymap::fixed::OPEN_AGENTS_FROM_LEFT;
use codex_tui_core::keymap::fixed::OPEN_SHORTCUTS;
use codex_tui_core::keymap::fixed::PASTE_IMAGE;
use codex_tui_core::keymap::fixed::SHELL_PREFIX;
use codex_tui_core::keymap::fixed::TAB;
use codex_tui_core::keymap::fixed::TRANSCRIPT_LATEST;
use codex_tui_core::keymap::fixed::TRANSCRIPT_PAGE_DOWN;
use codex_tui_core::keymap::fixed::TRANSCRIPT_PAGE_UP;
use codex_tui_core::keymap::fixed::TRANSCRIPT_TOP;
use codex_tui_core::kit::vim::EditorAction;
use codex_tui_core::kit::vim::VimMode;
use codex_tui_core::kit::vim::VimPending;

use crate::keymap::c0_ctrl_h;
use crate::keymap::event_is_fixed;
use crate::keymap::holds_ctrl_or_alt;
use crate::keymap::keymap;
use crate::keymap::press::PaneActivationGuard;
use crate::keymap::press::yielding;
use crate::keymap::press_for;
use crate::keymap::pressed;
use crate::keymap::pressed_fixed;
use crate::keymap::types_plain_text;
use crate::keymap::unmodified;
use crate::pages::session::banners::BannerGate;
use crate::pages::session::intents::AgentsIntent;
use crate::pages::session::intents::Banner;
use crate::pages::session::intents::BannerIntent;
use crate::pages::session::intents::EditQueuedIntent;
use crate::pages::session::intents::QueueDraftIntent;
use crate::pages::session::intents::Scroll;
use crate::pages::session::intents::ScrollIntent;
use crate::pages::session::intents::ShortcutsIntent;
use crate::pages::session::intents::VimToggledIntent;
use crate::pages::session::thread_ui::Overlay;
use crate::pages::session::thread_ui::OverlayController;
use crate::pages::session::thread_ui::ThreadUi;
use crate::pages::session::transcript::TranscriptModes;

use super::chords::ChordHost;
use super::controllers::ComposerControllers;
use super::draft::DraftController;

// ---------------------------------------------------------------- the editor's actions --

/// The editor's actions the draft carries out, by the keymap action that names them.
#[rustfmt::skip]
const EDITOR: &[(ActionId, EditorAction)] = &[
    (EDITOR_DELETE_BACKWARD, EditorAction::DeleteBackward),
    (EDITOR_DELETE_FORWARD, EditorAction::DeleteForward),
    (EDITOR_DELETE_BACKWARD_WORD, EditorAction::DeleteBackwardWord),
    (EDITOR_DELETE_FORWARD_WORD, EditorAction::DeleteForwardWord),
    (EDITOR_KILL_LINE_START, EditorAction::KillLineStart),
    (EDITOR_KILL_WHOLE_LINE, EditorAction::KillLine),
    (EDITOR_KILL_LINE_END, EditorAction::KillLineEnd),
    (EDITOR_YANK, EditorAction::Yank),
    (EDITOR_MOVE_LEFT, EditorAction::MoveLeft),
    (EDITOR_MOVE_RIGHT, EditorAction::MoveRight),
    (EDITOR_MOVE_UP, EditorAction::MoveUp),
    (EDITOR_MOVE_DOWN, EditorAction::MoveDown),
    (EDITOR_MOVE_WORD_LEFT, EditorAction::MoveWordLeft),
    (EDITOR_MOVE_WORD_RIGHT, EditorAction::MoveWordRight),
    (EDITOR_MOVE_LINE_START, EditorAction::MoveLineStart { move_up_at_bol: false }),
    (EDITOR_MOVE_LINE_END, EditorAction::MoveLineEnd { move_down_at_eol: false }),
];

/// The editor's action `key` is, with the line motions' flag: Ctrl+A at the start of a line goes
/// to the line above, Ctrl+E at its end to the line below (the oracle's `textarea`); Home and End
/// stay on their line.
pub fn editor_action(keymap: &Keymap, key: &KeyPress) -> Option<EditorAction> {
    // Home and End carry no Ctrl or Alt: only the emacs keys cross a line's edge
    let across = holds_ctrl_or_alt(key);
    // a terminal without the kitty protocol sends Ctrl+H as Backspace holding Ctrl: the key the
    // oracle reads is `ctrl-h`
    let c0 = c0_ctrl_h(key);
    EDITOR
        .iter()
        .find(|(id, _)| {
            pressed(keymap, *id, key) || c0.as_ref().is_some_and(|c0| pressed(keymap, *id, c0))
        })
        .map(|(_, action)| match action {
            EditorAction::MoveLineStart { .. } => EditorAction::MoveLineStart {
                move_up_at_bol: across,
            },
            EditorAction::MoveLineEnd { .. } => EditorAction::MoveLineEnd {
                move_down_at_eol: across,
            },
            other => *other,
        })
}

/// A completed chord does the same edit its single key does.
impl ChordHost for DraftController {
    fn run(&self, action: ActionId) {
        if action == EDITOR_INSERT_NEWLINE {
            self.newline();
        } else if let Some((_, edit)) = EDITOR.iter().find(|(id, _)| *id == action) {
            self.do_editor(*edit);
        }
    }
}

// ----------------------------------------------------------------------- global keys --

/// Keys that hold in every mode of the draft, asked before the other layers (mounted nearest the
/// field).
#[derive(Clone)]
pub struct GlobalKeys {
    pub c: ComposerControllers,
    /// The thread the clipboard's picture belongs to; none: the draft takes no image.
    pub thread: Option<ThreadId>,
    /// The field below, whose keys these are: the draft's, or Ctrl+R's query.
    pub field: TextEditingController,
    /// The page's word of a Vim toggle (a note in the transcript).
    pub tell: Rc<dyn Fn(AnyIntent)>,
    pub child: AnyWidget,
}

impl_widget!(stateless GlobalKeys);

impl StatelessWidget for GlobalKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let binding = AppBinding::maybe_of(cx);
        let (c, thread, tell) = (self.c.clone(), self.thread.clone(), self.tell.clone());
        EditingKeys::new(
            yielding(move |_, key, _| {
                let now = || {
                    binding
                        .as_ref()
                        .map_or(std::time::Duration::ZERO, |b| b.clock().now())
                };
                global_key(&c, thread.as_ref(), &km, key, now, &*tell)
            }),
            self.child.clone(),
        )
        .controller(self.field.clone())
        .into()
    }
}

fn global_key(
    c: &ComposerControllers,
    thread: Option<&ThreadId>,
    km: &Keymap,
    key: &KeyPress,
    now: impl FnOnce() -> std::time::Duration,
    tell: &dyn Fn(AnyIntent),
) -> bool {
    // `clear_for_ctrl_c`: a draft is cleared, and kept for Up and Ctrl+R, before Ctrl+C
    // interrupts or quits; in every mode
    if pressed(km, CLEAR_FOR_CTRL_C, key) {
        c.burst.flush(&c.draft, &c.text);
        if c.text.text().is_empty() && !c.draft.shell() {
            return false;
        }
        c.history.record(c.draft.entry());
        c.draft.clear();
        c.vim.text_replaced();
        return true;
    }
    if pressed(km, GLOBAL_TOGGLE_VIM_MODE, key) {
        c.burst.flush(&c.draft, &c.text);
        let on = !c.vim.enabled();
        c.vim.set_enabled(on);
        tell(AnyIntent::new(VimToggledIntent(on)));
        return true;
    }
    // a plain-text composer attaches no image, and the user may bind the key to Copy
    if let Some(thread) = thread
        && !c.draft.is_plain()
        && pressed(km, PASTE_IMAGE, key)
        && !pressed(km, GLOBAL_COPY, key)
    {
        // the host is asked by `ComposerEffects`, which hears the clipboard controller
        if c.clipboard.ask(thread, now()).is_some()
            && c.text.text().is_empty()
            && !c.draft.shell()
            && let Some(bang) = c.burst.take_held_bang()
        {
            c.clipboard.hold(bang);
        }
        return true;
    }
    // while a clipboard image read is pending, a leading `!` typed after the read started (and
    // any Enter after it) waits for the image instead of entering shell mode
    let normal = c.vim.enabled() && c.vim.mode() == VimMode::Normal;
    if !c.draft.is_plain() && !normal && !c.history.searching() && c.clipboard.pending().is_some() {
        if !c.draft.shell()
            && c.text.text().is_empty()
            && pressed_fixed(SHELL_PREFIX, key)
            && c.clipboard.hold_bang()
        {
            return true;
        }
        if pressed_fixed(ENTER, key) && unmodified(key) && c.clipboard.hold_newline() {
            return true;
        }
        if !pressed(km, COMPOSER_HISTORY_SEARCH_PREVIOUS, key)
            && let Some(prefix) = c.clipboard.take_prefix()
        {
            c.text.insert(&prefix);
        }
    }
    false
}

// -------------------------------------------------------------------------- edit keys --

/// The Composer context's keys, undo and redo and the editor's actions, after the layers that
/// precede them (popups, history, Vim, burst).
#[derive(Clone)]
pub struct EditKeys {
    pub c: ComposerControllers,
    /// Enter, or the key bound to `composer.submit`: the page sends the draft. None: Enter is the
    /// field's, a line break (the bare area).
    pub submit: Option<Rc<dyn Fn()>>,
    /// The queue key other than Tab goes up as `QueueDraftIntent`.
    pub tell: Rc<dyn Fn(AnyIntent)>,
    pub child: AnyWidget,
}

impl_widget!(stateless EditKeys);

impl StatelessWidget for EditKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let (c, submit, tell) = (self.c.clone(), self.submit.clone(), self.tell.clone());
        EditingKeys::new(
            yielding(move |_, key, _| edit_key(&c, &km, key, submit.as_deref(), &*tell)),
            self.child.clone(),
        )
        .controller(self.c.text.clone())
        .into()
    }
}

/// The keymap as shipped: the editor's keys the field's own `EditingKeys` take whatever the user's
/// keymap says.
static DEFAULTS: LazyLock<Keymap> = LazyLock::new(Keymap::defaults);

fn edit_key(
    c: &ComposerControllers,
    km: &Keymap,
    key: &KeyPress,
    submit: Option<&dyn Fn()>,
    tell: &dyn Fn(AnyIntent),
) -> bool {
    if let Some(took) = composer_key(c, km, key, submit, tell) {
        return took;
    }
    // the draft's own history: typing a word is one step; Vim has its own, and a plain draft none
    let undo = pressed(km, COMPOSER_UNDO, key);
    if (undo || pressed(km, COMPOSER_REDO, key)) && !c.draft.is_plain() && !c.vim.enabled() {
        if undo {
            c.draft.undo();
        } else {
            c.draft.redo();
        }
        // taken even with nothing to undo
        return true;
    }
    if let Some(action) = editor_action(km, key) {
        // a plain Up or Down is the field's: it knows where the wrapped rows are
        if matches!(action, EditorAction::MoveUp | EditorAction::MoveDown)
            && (pressed_fixed(FIELD_UP, key) || pressed_fixed(FIELD_DOWN, key))
        {
            return false;
        }
        return if c.vim.enabled() {
            c.vim.direct(|| c.draft.do_editor(action))
        } else {
            c.draft.do_editor(action)
        };
    }
    if pressed(km, EDITOR_INSERT_NEWLINE, key) {
        c.draft.newline();
        return true;
    }
    if let Some(ch) = key.ch
        && types_plain_text(key)
        && !(c.vim.enabled() && c.vim.mode() == VimMode::Normal)
        && c.draft.apply_skill_punctuation(ch)
    {
        return true;
    }
    // a key the user took away from an editor action is nothing now, not the field's default
    EDITOR.iter().any(|(id, _)| pressed(&DEFAULTS, *id, key))
}

/// The Composer-context actions a key may be: Enter and Tab are the field's and the page's own, so
/// a key bound elsewhere reaches them as calls, and an unbound Tab is nothing (the oracle's
/// `handle_key_event_without_popup`). `None`: not one of them.
fn composer_key(
    c: &ComposerControllers,
    km: &Keymap,
    key: &KeyPress,
    submit: Option<&dyn Fn()>,
    tell: &dyn Fn(AnyIntent),
) -> Option<bool> {
    let plain = |id: ActionId| pressed(km, id, key) && unmodified(key);
    if pressed(km, COMPOSER_SUBMIT, key) {
        // without a submit the key is the field's (Enter breaks the line)
        let submit = submit?;
        submit();
        return Some(true);
    }
    if pressed(km, COMPOSER_QUEUE, key) {
        // a plain draft has no queue: the key submits
        if let Some(submit) = submit.filter(|_| c.draft.is_plain()) {
            submit();
            return Some(true);
        }
        if plain(TAB) {
            return Some(false);
        }
        tell(AnyIntent::new(QueueDraftIntent));
        return Some(true);
    }
    plain(TAB).then_some(true)
}

// -------------------------------------------------------------------------- draft keys --

/// What the page tells the draft's keys about the world around the composer.
#[derive(Clone, Default)]
pub struct Gate {
    /// A turn is running: banner digits and the banner's Esc yield to it.
    pub running: bool,
    /// Questions wait or messages are queued: `chat.edit_queued_message` wins over the field's
    /// selection.
    pub edit_queued: bool,
    /// Enter queues the draft: the session has not started (the oracle's `queue_submissions`), so
    /// a paste burst's window does not turn it into a newline.
    pub queues: bool,
    /// The thread's controllers, read as an Enter repeats: when the reader is scrolled away from
    /// the latest row, in plain input, with nothing selected, the repeat of an empty Enter is not
    /// sent on.
    pub ui: Option<Rc<ThreadUi>>,
}

impl PartialEq for Gate {
    fn eq(&self, other: &Gate) -> bool {
        self.running == other.running
            && self.edit_queued == other.edit_queued
            && self.queues == other.queues
            && match (&self.ui, &other.ui) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// The page's keys of a draft (`DraftKeys`, mod.rs): the intents are raised through `tell`, to
/// the page's `Actions`.
#[derive(Clone)]
pub struct DraftKeys {
    pub c: ComposerControllers,
    pub gate: Gate,
    pub tell: Rc<dyn Fn(AnyIntent)>,
    pub child: AnyWidget,
}

impl_widget!(stateless DraftKeys);

impl StatelessWidget for DraftKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let banner = Provider::<BannerGate>::maybe_of(cx, false);
        let overlay = OverlayController::of(cx);
        let activation = Provider::<PaneActivationGuard>::maybe_of(cx, false);
        let modes = Provider::<TranscriptModes>::maybe_of(cx, false);
        let (c, gate, tell) = (self.c.clone(), self.gate.clone(), self.tell.clone());
        let keys = {
            let (c, gate, km, overlay, activation) = (
                c.clone(),
                gate.clone(),
                km.clone(),
                overlay.clone(),
                activation.clone(),
            );
            yielding(move |_, key, _| {
                if let Some(guard) = &activation {
                    guard.fresh(key);
                }
                page_key(&c, &gate, &km, banner.as_deref(), &overlay, key, &*tell)
            })
        };
        let layer = EditingKeys::new(keys, self.child.clone()).controller(c.text.clone());
        let submit_on_enter =
            press_for(ENTER).is_some_and(|key| pressed(&km, COMPOSER_SUBMIT, &key));
        let node = c.node.clone();
        // rtwk's `KeyPress` erases the repeat of a key, so the repeats are filtered here, beside
        // the layer, on the raw events
        InputListener::with_raw_key_repeats(layer, move |event| {
            let InputEvent::Key(key) = event else {
                return false;
            };
            if activation
                .as_ref()
                .is_some_and(|guard| guard.suppresses(key))
                && node.has_primary_focus()
            {
                return true;
            }
            key.kind == KeyKind::Repeat
                && submit_on_enter
                && event_is_fixed(ENTER, key)
                && node.has_primary_focus()
                && gate.ui.as_ref().is_some_and(|ui| {
                    ui.follow.away()
                        && !ui.modes.browsing()
                        && modes.as_ref().is_none_or(|modes| {
                            !modes.area.has_selection() && !modes.activity.is_active()
                        })
                })
                && overlay.value() != Overlay::Presets
                && c.text.text().is_empty()
                && !c.draft.shell()
                && c.remote.is_empty()
                && !c.burst.in_burst()
        })
        .into()
    }
}

fn page_key(
    c: &ComposerControllers,
    gate: &Gate,
    km: &Keymap,
    banner: Option<&BannerGate>,
    overlay: &OverlayController,
    key: &KeyPress,
    tell: &dyn Fn(AnyIntent),
) -> bool {
    let empty = c.text.text().is_empty();
    // the transcript scrolls wherever the caret is (the field would move it, by rows and to the
    // text's ends), except while a selection is held
    let selection = c.text.selection();
    if unmodified(key) && selection.is_collapsed() {
        let pages = if pressed_fixed(TRANSCRIPT_PAGE_UP, key) {
            Some(-1)
        } else if pressed_fixed(TRANSCRIPT_PAGE_DOWN, key) {
            Some(1)
        } else {
            None
        };
        if let Some(pages) = pages {
            tell(AnyIntent::new(ScrollIntent(Scroll::Page(pages))));
            return true;
        }
    }
    // Ctrl+Home and Ctrl+End: the field takes them for its caret's ends
    if pressed_fixed(TRANSCRIPT_TOP, key) {
        tell(AnyIntent::new(ScrollIntent(Scroll::Top)));
        return true;
    }
    if pressed_fixed(TRANSCRIPT_LATEST, key) {
        tell(AnyIntent::new(ScrollIntent(Scroll::Latest)));
        return true;
    }
    let burst = c.burst.in_burst();
    // banner rows: an empty draft, no paste, no turn, no modifier (its Esc is the page's ladder)
    if let Some(banner) = banner
        && empty
        && !burst
        && unmodified(key)
        && banner.keys.get().backend.is_some()
        && !gate.running
    {
        let keys = banner.keys.get();
        if let Some(row) = key
            .text()
            .and_then(|digit| digit.parse::<usize>().ok())
            .filter(|n| (1..=keys.actions).contains(n))
        {
            banner.options.set(row - 1);
            tell(AnyIntent::new(BannerIntent(Banner::Pick(row - 1))));
            return true;
        }
    }
    // the queue's pop, before the field's shift-selection
    if gate.edit_queued
        && overlay.value() == Overlay::None
        && !burst
        && pressed(km, CHAT_EDIT_QUEUED_MESSAGE, key)
    {
        tell(AnyIntent::new(EditQueuedIntent));
        return true;
    }
    // keys that arrive as a paste belong to the burst detector, not to shortcuts
    if !empty || burst || holds_ctrl_or_alt(key) || wants_search_key(c, km, key) {
        return false;
    }
    if pressed_fixed(OPEN_SHORTCUTS, key) {
        tell(AnyIntent::new(ShortcutsIntent));
        return true;
    }
    // plain Left only: Shift+Left is the queue's
    if pressed_fixed(OPEN_AGENTS_FROM_LEFT, key)
        && unmodified(key)
        && agents_key_available(c, km)
        && !pressed(km, CHAT_EDIT_QUEUED_MESSAGE, key)
    {
        tell(AnyIntent::new(AgentsIntent));
        return true;
    }
    false
}

/// Whether Normal mode takes `key` as one of its search keys (`/`, `?`, `n`, `N` as bound): they
/// come before the page's keys of an empty draft (`?` in Normal mode searches backward).
pub fn wants_search_key(c: &ComposerControllers, km: &Keymap, key: &KeyPress) -> bool {
    c.vim.enabled()
        && c.vim.mode() == VimMode::Normal
        && matches!(c.vim.pending(), VimPending::None | VimPending::Operator(_))
        && [
            VIM_SEARCH_FORWARD,
            VIM_SEARCH_BACKWARD,
            VIM_SEARCH_NEXT,
            VIM_SEARCH_PREVIOUS,
        ]
        .into_iter()
        .any(|id| pressed(km, id, key))
}

/// Whether `←` is the agents shortcut's here: it is the draft's `move_left` (the editor's, or
/// Normal mode's), and no operator waits for its motion. A remap that takes `←` away from
/// `move_left` leaves it to the field.
pub fn agents_key_available(c: &ComposerControllers, km: &Keymap) -> bool {
    let id = if c.vim.enabled() && c.vim.mode() == VimMode::Normal {
        VIM_NORMAL_MOVE_LEFT
    } else {
        EDITOR_MOVE_LEFT
    };
    !matches!(c.vim.pending(), VimPending::Operator(_))
        && press_for(OPEN_AGENTS_FROM_LEFT).is_some_and(|left| pressed(km, id, &left))
}
