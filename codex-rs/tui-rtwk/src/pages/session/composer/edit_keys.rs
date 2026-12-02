//! The keys of the draft itself: three `EditingKeys` layers, each asked in its place of the stack
//! (box_.rs), and the editor's chords' host.
//!
//! - [`GlobalKeys`], nearest the field, before every other layer: the keys that hold in every
//!   mode (`clear_for_ctrl_c`, the Vim toggle, the clipboard's picture). They end what a burst
//!   holds first, as the oracle does before a key that changes the draft.
//! - [`EditKeys`], after the popups, history and Vim: the Composer context's keys (`submit`,
//!   `queue`, Tab), undo and redo of the plain draft, shell mode's `!` exit, the kill ring and
//!   yank, newline, skill punctuation, and Emacs/remapped aliases not built into rtwk's field.
//!   Ordinary caret moves and deletes go straight to `TextArea`, whose `AtomStops` (`caret_stops`)
//!   steps over draft atoms whole.
//! - [`DraftKeys`], the page's, after the global keys and before the burst (which holds a first
//!   char back): the page's keys that the field takes before any `Shortcuts` above it can see
//!   them, so they cannot go up by themselves. Plain characters it takes as text (`?` on an
//!   empty draft, a banner's digit) and keys it eats as its own (`←`, `Shift+←`, `PageUp` and
//!   `PageDown`, `Ctrl+Home`, `Ctrl+End`) are raised directly via [`KeyCx::invoke`], and the
//!   nearest enabled `Action` in the page's `Actions` above runs them. What the field does NOT
//!   take (Tab, Esc, Ctrl+D at the end of the text, Alt+<, Alt+>) is not here: it goes up as a
//!   key does in Flutter, to the page's `Shortcuts` and `Actions` (`chat_keys.rs`,
//!   `action_table.rs`), whose actions ask the draft themselves.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Rebuild;
use rtwk::State;
use rtwk::StatefulWidget;
use rtwk::StatelessWidget;
use rtwk::binding::AppBinding;
use rtwk::editing::EditingKeys;
use rtwk::editing::KeyCx;
use rtwk::editing::TextEditingController;
use rtwk::focus::FocusManager;
use rtwk::focus::Intent;
use rtwk::focus::KeyCombo;
use rtwk::focus::KeyPress;
use rtwk::focus::KeyRepeat;
use rtwk::foundation::Listenable;
use rtwk::foundation::Listening;
use rtwk::impl_widget;
use rtwk::provider::Provider;

use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::ActionId;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::*;
use codex_tui_core::keymap::fixed::CLEAR_FOR_CTRL_C;
use codex_tui_core::keymap::fixed::ENTER;
use codex_tui_core::keymap::fixed::FIELD_DELETE_BACKWARD;
use codex_tui_core::keymap::fixed::FIELD_DELETE_FORWARD;
use codex_tui_core::keymap::fixed::FIELD_DOWN;
use codex_tui_core::keymap::fixed::FIELD_LEFT;
use codex_tui_core::keymap::fixed::FIELD_LINE_END;
use codex_tui_core::keymap::fixed::FIELD_LINE_START;
use codex_tui_core::keymap::fixed::FIELD_RIGHT;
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

use crate::keymap::at_most_shift;
use crate::keymap::c0_ctrl_h;
use crate::keymap::holds_ctrl_or_alt;
use crate::keymap::keymap;
use crate::keymap::press::yielding;
use crate::keymap::press_for;
use crate::keymap::pressed;
use crate::keymap::pressed_fixed;
use crate::keymap::types_plain_text;
use crate::keymap::unmodified;
use crate::pages::session::banners::BannerController;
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

use super::chords::ChordHost;
use super::controllers::ComposerControllers;
use super::draft::DraftController;

/// Raised via `KeyCx::invoke` by `EditKeys` / `RestrictedKeys` when Enter (or the submit key)
/// submits the draft; handled by `Keys`'s `Actions` above the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SubmitDraftIntent;

impl Intent for SubmitDraftIntent {}

// ------------------------------------------------------------------ editor actions --

/// The 16 editor action ids shared by `EditKeys`, `EditorChords`, and Vim Insert/Replace.
const EDITOR_ACTION_IDS: &[ActionId] = &[
    EDITOR_DELETE_BACKWARD,
    EDITOR_DELETE_FORWARD,
    EDITOR_DELETE_BACKWARD_WORD,
    EDITOR_DELETE_FORWARD_WORD,
    EDITOR_KILL_LINE_START,
    EDITOR_KILL_WHOLE_LINE,
    EDITOR_KILL_LINE_END,
    EDITOR_YANK,
    EDITOR_MOVE_LEFT,
    EDITOR_MOVE_RIGHT,
    EDITOR_MOVE_UP,
    EDITOR_MOVE_DOWN,
    EDITOR_MOVE_WORD_LEFT,
    EDITOR_MOVE_WORD_RIGHT,
    EDITOR_MOVE_LINE_START,
    EDITOR_MOVE_LINE_END,
];

fn editor_action_for_id(id: ActionId, across_lines: bool) -> Option<EditorAction> {
    match id {
        EDITOR_DELETE_BACKWARD => Some(EditorAction::DeleteBackward),
        EDITOR_DELETE_FORWARD => Some(EditorAction::DeleteForward),
        EDITOR_DELETE_BACKWARD_WORD => Some(EditorAction::DeleteBackwardWord),
        EDITOR_DELETE_FORWARD_WORD => Some(EditorAction::DeleteForwardWord),
        EDITOR_KILL_LINE_START => Some(EditorAction::KillLineStart),
        EDITOR_KILL_WHOLE_LINE => Some(EditorAction::KillLine),
        EDITOR_KILL_LINE_END => Some(EditorAction::KillLineEnd),
        EDITOR_YANK => Some(EditorAction::Yank),
        EDITOR_MOVE_LEFT => Some(EditorAction::MoveLeft),
        EDITOR_MOVE_RIGHT => Some(EditorAction::MoveRight),
        EDITOR_MOVE_UP => Some(EditorAction::MoveUp),
        EDITOR_MOVE_DOWN => Some(EditorAction::MoveDown),
        EDITOR_MOVE_WORD_LEFT => Some(EditorAction::MoveWordLeft),
        EDITOR_MOVE_WORD_RIGHT => Some(EditorAction::MoveWordRight),
        EDITOR_MOVE_LINE_START => Some(EditorAction::MoveLineStart {
            move_up_at_bol: across_lines,
        }),
        EDITOR_MOVE_LINE_END => Some(EditorAction::MoveLineEnd {
            move_down_at_eol: across_lines,
        }),
        _ => None,
    }
}

/// Resolves `key` against `km` into one of the 16 editor actions, with cross-line BOL/EOL motion
/// enabled when Ctrl or Alt is held (Ctrl+A / Ctrl+E cross lines; Home / End stay on their line).
pub(super) fn editor_action(km: &Keymap, key: &KeyPress) -> Option<EditorAction> {
    let across = holds_ctrl_or_alt(key);
    let c0 = c0_ctrl_h(key);
    EDITOR_ACTION_IDS
        .iter()
        .copied()
        .find(|&id| pressed(km, id, key) || c0.as_ref().is_some_and(|c0| pressed(km, id, c0)))
        .and_then(|id| editor_action_for_id(id, across))
}

/// The keymap as shipped: default editor keys whose bindings the user removed are swallowed so
/// `TextArea`'s built-in defaults do not revive them.
static DEFAULTS: LazyLock<Keymap> = LazyLock::new(Keymap::defaults);

// ------------------------------------------------------------------ chord host --

/// A completed chord runs the same draft / field edit its single key does.
impl ChordHost for DraftController {
    fn run(&self, action: ActionId) {
        if action == EDITOR_INSERT_NEWLINE {
            self.newline();
        } else if let Some(edit) = editor_action_for_id(action, false) {
            self.apply_editor_action(edit);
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
    pub child: AnyWidget,
}

impl_widget!(stateless GlobalKeys);

impl StatelessWidget for GlobalKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let binding = AppBinding::maybe_of(cx);
        let (c, thread) = (self.c.clone(), self.thread.clone());
        EditingKeys::new(
            yielding(move |_, key, kcx| {
                let now = || {
                    binding
                        .as_ref()
                        .map_or(std::time::Duration::ZERO, |b| b.clock().now())
                };
                global_key(&c, thread.as_ref(), &km, key, now, kcx)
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
    kcx: KeyCx<'_>,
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
        kcx.invoke(VimToggledIntent(on));
        return true;
    }
    // a plain-text composer attaches no image, and the user may bind the key to Copy
    if let Some(thread) = thread
        && !c.draft.is_plain()
        && pressed(km, PASTE_IMAGE, key)
        && !pressed(km, GLOBAL_COPY, key)
    {
        // the host is asked by `ComposerEffects`, which hears the clipboard controller
        if c.clipboard.ask(thread, now()).is_some() {
            if c.text.text().is_empty()
                && !c.draft.shell()
                && let Some(bang) = c.burst.take_held_bang()
            {
                c.clipboard.hold(bang);
            } else {
                c.burst.flush(&c.draft, &c.text);
            }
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

/// The Composer context's keys, undo and redo, shell `!` exit, and the kill ring / yank, after
/// the layers that precede them (popups, history, Vim, burst). Ordinary caret moves and deletes
/// pass through to `TextArea` with `AtomStops`.
#[derive(Clone)]
pub struct EditKeys {
    pub c: ComposerControllers,
    /// Enter, or the key bound to `composer.submit`, submits via `SubmitDraftIntent`. False:
    /// Enter is the field's, a line break (the bare area).
    pub submits: bool,
    pub child: AnyWidget,
}

impl_widget!(stateless EditKeys);

impl StatelessWidget for EditKeys {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let km = keymap(cx);
        let focus = cx.focus_manager();
        let (c, submits) = (self.c.clone(), self.submits);
        EditingKeys::new(
            yielding(move |_, key, kcx| edit_key(&c, &km, &focus, key, submits, kcx)),
            self.child.clone(),
        )
        .controller(self.c.text.clone())
        .into()
    }
}

fn edit_key(
    c: &ComposerControllers,
    km: &Keymap,
    focus: &FocusManager,
    key: &KeyPress,
    submits: bool,
    kcx: KeyCx<'_>,
) -> bool {
    if let Some(took) = composer_key(c, km, focus, key, submits, kcx) {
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
        // When `km` binds `key` to the same action rtwk's `TextArea` runs natively with
        // `AtomStops`, pass through to the field — except Backspace at offset 0 in shell mode,
        // which exits shell mode.
        let exiting_shell = action == EditorAction::DeleteBackward
            && c.draft.text_selection_at_start()
            && c.draft.shell();
        if !exiting_shell && rtwk_native_action(key) == Some(action) {
            return false;
        }
        if c.vim.enabled() {
            c.vim.direct(|| c.draft.apply_editor_action(action));
        } else {
            c.draft.apply_editor_action(action);
        }
        return true;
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
    // A key the user unbound from a default editor action is swallowed so `TextArea`'s built-in
    // default does not revive it.
    let c0 = c0_ctrl_h(key);
    EDITOR_ACTION_IDS.iter().any(|&id| {
        pressed(&DEFAULTS, id, key) || c0.as_ref().is_some_and(|c0| pressed(&DEFAULTS, id, c0))
    })
}

/// The `EditorAction` that rtwk's `TextArea` (`editing_key` + `row_key`) runs natively for `key`
/// with `AtomStops`, when its semantics match Codex's editor action. `None` for keys rtwk does not
/// bind or where Codex adds behavior (kill ring, yank, cross-line Ctrl+A/Ctrl+E, C0 Ctrl+H).
fn rtwk_native_action(key: &KeyPress) -> Option<EditorAction> {
    // Ctrl+H from non-kitty terminals arrives as Ctrl+Backspace, which rtwk treats as word-delete.
    if c0_ctrl_h(key).is_some() {
        return None;
    }
    if unmodified(key) {
        if pressed_fixed(FIELD_LEFT, key) {
            return Some(EditorAction::MoveLeft);
        }
        if pressed_fixed(FIELD_RIGHT, key) {
            return Some(EditorAction::MoveRight);
        }
        if pressed_fixed(FIELD_UP, key) {
            return Some(EditorAction::MoveUp);
        }
        if pressed_fixed(FIELD_DOWN, key) {
            return Some(EditorAction::MoveDown);
        }
        if pressed_fixed(FIELD_LINE_START, key) {
            return Some(EditorAction::MoveLineStart {
                move_up_at_bol: false,
            });
        }
        if pressed_fixed(FIELD_LINE_END, key) {
            return Some(EditorAction::MoveLineEnd {
                move_down_at_eol: false,
            });
        }
    }
    if at_most_shift(key) {
        if pressed_fixed(FIELD_DELETE_BACKWARD, key) {
            return Some(EditorAction::DeleteBackward);
        }
        if pressed_fixed(FIELD_DELETE_FORWARD, key) {
            return Some(EditorAction::DeleteForward);
        }
    }
    static NATIVE_COMBOS: LazyLock<Vec<(KeyCombo, EditorAction)>> = LazyLock::new(|| {
        [
            ("ctrl+d", EditorAction::DeleteForward),
            ("alt+b", EditorAction::MoveWordLeft),
            ("ctrl+left", EditorAction::MoveWordLeft),
            ("alt+left", EditorAction::MoveWordLeft),
            ("alt+f", EditorAction::MoveWordRight),
            ("ctrl+right", EditorAction::MoveWordRight),
            ("alt+right", EditorAction::MoveWordRight),
        ]
        .into_iter()
        .filter_map(|(spec, action)| KeyCombo::parse(spec).ok().map(|combo| (combo, action)))
        .collect()
    });
    NATIVE_COMBOS
        .iter()
        .find(|(combo, _)| combo.accepts_press(key))
        .map(|(_, action)| *action)
}

/// The Composer-context actions a key may be: Enter and Tab are the field's and the page's own, so
/// a key bound elsewhere reaches them via `KeyCx::invoke`, and an unbound Tab is nothing (the
/// oracle's `handle_key_event_without_popup`). `None`: not one of them.
fn composer_key(
    c: &ComposerControllers,
    km: &Keymap,
    focus: &FocusManager,
    key: &KeyPress,
    submits: bool,
    kcx: KeyCx<'_>,
) -> Option<bool> {
    let plain = |id: ActionId| pressed(km, id, key) && unmodified(key);
    if pressed(km, COMPOSER_SUBMIT, key) {
        // without a submit the key is the field's (Enter breaks the line)
        if !submits {
            return None;
        }
        // a held Enter repeat never submits a draft or jumps back from scrollback (only reported
        // repeats: deliberate consecutive Enters in tests arrive 0 ms apart, inside `repeat_gap`)
        if focus.key_repeat() == KeyRepeat::Reported {
            return Some(true);
        }
        kcx.invoke(SubmitDraftIntent);
        return Some(true);
    }
    if pressed(km, COMPOSER_QUEUE, key) {
        // a plain draft has no queue: the key submits
        if submits && c.draft.is_plain() {
            kcx.invoke(SubmitDraftIntent);
            return Some(true);
        }
        if plain(TAB) {
            return Some(false);
        }
        kcx.invoke(QueueDraftIntent);
        return Some(true);
    }
    // Let Tab bubble when the shortcut guide or another global/chat/pager keymap action claims it.
    if plain(TAB) {
        return Some(!crate::keymap::guide::ShortcutGuideKeys::tab_claimed_outside_queue(km));
    }
    None
}

// -------------------------------------------------------------------------- draft keys --

/// What the page tells the draft's keys about the world around the composer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Gate {
    /// A turn is running: banner digits and the banner's Esc yield to it.
    pub running: bool,
    /// Questions wait or messages are queued: `chat.edit_queued_message` wins over the field's
    /// selection.
    pub edit_queued: bool,
    /// Enter queues the draft: the session has not started (the oracle's `queue_submissions`), so
    /// a paste burst's window does not turn it into a newline.
    pub queues: bool,
}

/// The page's keys of a draft (`DraftKeys`, mod.rs): intents are raised directly via
/// [`KeyCx::invoke`] to the page's `Actions`.
#[derive(Clone, PartialEq)]
pub struct DraftKeys {
    pub c: ComposerControllers,
    pub gate: Gate,
    pub child: AnyWidget,
}

impl_widget!(stateful eq DraftKeys);

/// Tracks whether focus returned to the composer from another view so held-key repeats from
/// dismissing that view are swallowed until the first fresh press arrives.
///
/// Kept as an encapsulated internal `Cell<bool>` (read only inside the key callback, never
/// listened to by `build`) until rtwk suppresses cross-focus `KeyKind::Repeat` in `EditingKeys`.
#[derive(Clone)]
struct FreshKeyGate(Rc<Cell<bool>>);

impl FreshKeyGate {
    fn new(awaiting: bool) -> Self {
        Self(Rc::new(Cell::new(awaiting)))
    }

    fn set_awaiting(&self, awaiting: bool) {
        self.0.set(awaiting);
    }

    fn suppress(&self, repeat: KeyRepeat) -> bool {
        if repeat.is_repeat() {
            self.0.get()
        } else {
            self.0.set(false);
            false
        }
    }
}

pub struct DraftKeysState {
    focus: Option<Listening>,
    fresh: FreshKeyGate,
}

impl StatefulWidget for DraftKeys {
    type State = DraftKeysState;

    fn create_state(&self) -> DraftKeysState {
        DraftKeysState {
            focus: None,
            fresh: FreshKeyGate::new(!self.c.node.has_primary_focus()),
        }
    }
}

impl State for DraftKeysState {
    type Widget = DraftKeys;
    type Msg = ();

    fn init_state(&mut self, w: &DraftKeys, cx: &mut Cx<'_, Self>) {
        let node: Rc<dyn Listenable> = Rc::new(w.c.node.clone());
        self.focus = Some(Listening::new(cx, node, ()));
    }

    fn did_update_widget(&mut self, old: &DraftKeys, w: &DraftKeys, _: &mut Cx<'_, Self>) {
        if old.c.node != w.c.node
            && let Some(listening) = &mut self.focus
        {
            let node: Rc<dyn Listenable> = Rc::new(w.c.node.clone());
            listening.set(&node);
            self.fresh.set_awaiting(!w.c.node.has_primary_focus());
        }
    }

    fn dispose(&mut self) {
        if let Some(listening) = self.focus.take() {
            listening.cancel();
        }
    }

    fn update(&mut self, (): (), w: &DraftKeys, _: &mut Cx<'_, Self>) -> Rebuild {
        if let Some(listening) = &self.focus {
            listening.handled();
        }
        if !w.c.node.has_primary_focus() {
            self.fresh.set_awaiting(true);
        }
        Rebuild::No
    }

    fn build(&self, w: &DraftKeys, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let km = keymap(cx);
        let focus = cx.focus_manager();
        let banner = Provider::<BannerController>::maybe_of(cx, false);
        let overlay = OverlayController::of(cx);
        let (c, gate) = (w.c.clone(), w.gate);
        let fresh = self.fresh.clone();
        EditingKeys::new(
            yielding(move |_, key, kcx| {
                draft_key(
                    &c,
                    gate,
                    &km,
                    &focus,
                    &fresh,
                    banner.as_deref(),
                    &overlay,
                    key,
                    kcx,
                )
            }),
            w.child.clone(),
        )
        .controller(w.c.text.clone())
        .into()
    }
}

#[allow(clippy::too_many_arguments)]
fn draft_key(
    c: &ComposerControllers,
    gate: Gate,
    km: &Keymap,
    focus: &FocusManager,
    fresh: &FreshKeyGate,
    banner: Option<&BannerController>,
    overlay: &OverlayController,
    key: &KeyPress,
    kcx: KeyCx<'_>,
) -> bool {
    if fresh.suppress(focus.key_repeat()) {
        return true;
    }
    page_key(c, gate, km, focus, banner, overlay, key, kcx)
}

#[allow(clippy::too_many_arguments)]
fn page_key(
    c: &ComposerControllers,
    gate: Gate,
    km: &Keymap,
    focus: &FocusManager,
    banner: Option<&BannerController>,
    overlay: &OverlayController,
    key: &KeyPress,
    kcx: KeyCx<'_>,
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
            kcx.invoke(ScrollIntent(Scroll::Page(pages)));
            return true;
        }
    }
    // Ctrl+Home and Ctrl+End: the field takes them for its caret's ends
    if pressed_fixed(TRANSCRIPT_TOP, key) {
        kcx.invoke(ScrollIntent(Scroll::Top));
        return true;
    }
    if pressed_fixed(TRANSCRIPT_LATEST, key) {
        kcx.invoke(ScrollIntent(Scroll::Latest));
        return true;
    }
    let burst = c.burst.in_burst();
    // banner rows: an empty draft, no paste, no turn, no modifier (its Esc is the page's ladder)
    if let Some(banner) = banner
        && empty
        && !burst
        && unmodified(key)
        && banner.keys().backend.is_some()
        && !gate.running
    {
        let keys = banner.keys();
        if let Some(row) = key
            .text()
            .and_then(|digit| digit.parse::<usize>().ok())
            .filter(|n| (1..=keys.actions).contains(n))
        {
            if focus.key_repeat().is_repeat() {
                return true;
            }
            banner.options.set(row - 1);
            kcx.invoke(BannerIntent(Banner::Pick(row - 1)));
            return true;
        }
    }
    // the queue's pop, before the field's shift-selection
    if gate.edit_queued
        && overlay.value() == Overlay::None
        && !burst
        && pressed(km, CHAT_EDIT_QUEUED_MESSAGE, key)
    {
        kcx.invoke(EditQueuedIntent);
        return true;
    }
    // keys that arrive as a paste belong to the burst detector, not to shortcuts
    if !empty || burst || holds_ctrl_or_alt(key) || wants_search_key(c, km, key) {
        return false;
    }
    if pressed_fixed(OPEN_SHORTCUTS, key) {
        // Only reported repeats: rapid `? ?` toggles arrive 10 ms apart in `KEY_PACE_MS` tests,
        // inside rtwk's 60 ms `repeat_gap`.
        if focus.key_repeat() == KeyRepeat::Reported {
            return true;
        }
        kcx.invoke(ShortcutsIntent);
        return true;
    }
    // plain Left only: Shift+Left is the queue's
    if pressed_fixed(OPEN_AGENTS_FROM_LEFT, key)
        && unmodified(key)
        && agents_key_available(c, km)
        && !pressed(km, CHAT_EDIT_QUEUED_MESSAGE, key)
    {
        if focus.key_repeat().is_repeat() {
            return true;
        }
        kcx.invoke(AgentsIntent);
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
