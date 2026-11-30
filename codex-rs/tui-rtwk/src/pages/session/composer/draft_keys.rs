//! Draft-level keys of the composer (`EditingKeys` layer nearest the `TextArea`, tree §1b, §3).
//!
//! Replaces the draft half of `session/input.rs`:
//! - `PageUp`/`PageDown` (`TRANSCRIPT_PAGE_*`), `Ctrl+Home`/`Ctrl+End`, `Alt+<`/`Alt+>` → `Page` /
//!   `Beginning` / `Latest` (before the field moves its caret).
//! - Inline banner digits `1..=n` and `DISMISS` (Esc) on an empty draft with no turn running.
//! - `CHAT_EDIT_QUEUED_MESSAGE` (Shift+Left) when queued messages, rejected steers or waiting
//!   questions exist (before the field's shift-selection).
//! - `Ctrl+D` (`QUIT_ON_EMPTY`), `?` (`OPEN_SHORTCUTS`) and plain `←` (`OPEN_AGENTS_FROM_LEFT`)
//!   on an empty draft when no paste burst is active and Vim allows.
//! - Enter repeat suppression on an empty draft when scrolled away + `PaneActivationGuard` repeat
//!   suppression via `InputListener::with_raw_key_repeats` (rtwk's `KeyPress` erases
//!   `KeyKind::Repeat`, so repeat filtering sits here right beside the draft's `EditingKeys`).

use std::rc::Rc;

use rtwk::binding::InputListener;
use rtwk::editing::{EditingKeys, KeyCx, TextEditingController};
use rtwk::focus::{FocusNode, KeyPress};
use rtwk::provider::Provider;
use rtwk::{AnyWidget, Cx, Handler};
use rtwk_core::input::{InputEvent, KeyKind};

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{CHAT_EDIT_QUEUED_MESSAGE, COMPOSER_SUBMIT};
use codex_tui_core::keymap::fixed;

use crate::keymap::press::PaneActivationGuard;
use crate::keymap::{holds_ctrl_or_alt, pressed, pressed_fixed, unmodified};
use crate::pages::session::banners::{BannerGate, BannerId};
use crate::pages::session::transcript::{self, activity_focus, select as caret};
use crate::widgets::thread_ui::{Input, ThreadUi};

use super::vim;

/// Actions raised by [`DraftKeys`] to the session page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DraftAction {
    /// PageUp (-1) or PageDown (1) on the transcript.
    Page(i8),
    /// Jump to the transcript's first row (`Ctrl+Home`, `Alt+<`).
    Beginning,
    /// Jump to the transcript's latest row (`Ctrl+End`, `Alt+>`).
    Latest,
    /// Choose row `row` of the shown inline banner.
    BannerPick(BannerId, usize),
    /// Dismiss the shown inline banner via Esc.
    BannerDismiss(BannerId),
    /// Pop the newest queued message or open waiting questions.
    EditQueued,
    /// `Ctrl+D` on an empty draft.
    CtrlD,
    /// `?` on an empty draft: toggle the shortcut overlay.
    Shortcuts,
    /// Plain `←` on an empty draft: open the agents page.
    Agents,
}

/// Live props handed to [`DraftKeys`] by the session page's build (no `Cell` memo on `ChatState`).
#[derive(Clone)]
pub struct DraftKeysConfig {
    pub banner: BannerGate,
    /// A turn is running: banner digits and banner Esc yield to the turn.
    pub running: bool,
    /// The shortcut overlay is open: Esc closes the overlay instead of dismissing a banner.
    pub overlay: bool,
    /// Questions wait (editor closed) or messages/steers are queued: `CHAT_EDIT_QUEUED_MESSAGE`
    /// wins over the field's selection.
    pub edit_queued: bool,
    pub on_action: Handler<DraftAction>,
}

impl PartialEq for DraftKeysConfig {
    fn eq(&self, other: &DraftKeysConfig) -> bool {
        self.running == other.running
            && self.overlay == other.overlay
            && self.edit_queued == other.edit_queued
            && self.on_action == other.on_action
    }
}

/// Wraps `child` (the `TextArea`) in the `DraftKeys` `EditingKeys` layer — mounted nearest to
/// `TextArea` so draft keys run before Codex editing and the field's own keys, after any active
/// mode layer — plus the `InputListener::with_raw_key_repeats` filter for Enter repeats on an empty
/// draft and `PaneActivationGuard`.
pub fn wrap<S: 'static>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    node: &FocusNode,
    keymap: &Rc<Keymap>,
    config: &DraftKeysConfig,
    tell: Rc<dyn Fn(DraftAction)>,
    child: AnyWidget,
) -> AnyWidget {
    let ui_keys = ui.clone();
    let keymap_keys = keymap.clone();
    let banner = config.banner.clone();
    let running = config.running;
    let overlay = config.overlay;
    let edit_queued = config.edit_queued;
    let activation = Provider::<PaneActivationGuard>::maybe_of(cx, false);
    let activation_keys = activation.clone();

    let editing = EditingKeys::new(
        crate::keymap::press::yielding(move |c, key, kcx| {
            take_key(
                &ui_keys,
                &keymap_keys,
                &banner,
                running,
                overlay,
                edit_queued,
                activation_keys.as_deref(),
                c,
                key,
                kcx,
                |action| tell(action),
            )
        }),
        child,
    )
    .controller(ui.composer.clone());

    let ui_rep = ui.clone();
    let node_rep = node.clone();
    let menu = config.banner.quick_menu.clone();
    let submit_on_enter = crate::keymap::press_for(fixed::ENTER)
        .is_some_and(|key| pressed(keymap, COMPOSER_SUBMIT, &key));
    InputListener::with_raw_key_repeats(editing, move |event| {
        let InputEvent::Key(key) = event else {
            return false;
        };
        if activation
            .as_ref()
            .is_some_and(|guard| guard.suppresses(key))
            && node_rep.has_primary_focus()
        {
            return true;
        }
        key.kind == KeyKind::Repeat
            && submit_on_enter
            && crate::keymap::event_is_fixed(fixed::ENTER, key)
            && node_rep.has_primary_focus()
            && ui_rep.follow.away()
            && ui_rep.input() == Input::Plain
            && !ui_rep.modes.browsing()
            && !ui_rep.selection.held()
            && !activity_focus::of(&ui_rep.find).focused()
            && !menu.get()
            && ui_rep.composer.text().is_empty()
            && !ui_rep.draft.shell()
            && ui_rep.draft.remote_count() == 0
            && !ui_rep.draft.in_burst()
            && !ui_rep.draft.searching()
    })
    .into()
}

#[allow(clippy::too_many_arguments)]
fn take_key(
    ui: &ThreadUi,
    keymap: &Keymap,
    banner: &BannerGate,
    running: bool,
    overlay: bool,
    edit_queued: bool,
    activation: Option<&PaneActivationGuard>,
    c: &TextEditingController,
    key: &KeyPress,
    kcx: KeyCx,
    mut emit: impl FnMut(DraftAction),
) -> bool {
    if let Some(activation) = activation {
        activation.fresh(key);
    }
    if kcx.read_only || ui.draft.searching() {
        return false;
    }
    if let Some(pages) = transcript::follow::pager_key(key, c) {
        emit(DraftAction::Page(pages));
        return true;
    }
    // Ctrl+Home, Ctrl+End and their Alt twins jump the transcript wherever the caret is
    // (`JumpTarget::from_key`; the field would move its caret to the text's ends).
    if let Some(jump) = jump_of(key) {
        emit(jump);
        return true;
    }
    let caret = caret::of(&ui.find);
    if !ui.find.active() && !caret.active() && (ui.selection.held() || caret.extending()) {
        caret.end_extension();
        ui.selection.controller().clear();
    }
    // Banner numbers and Esc: only on an empty composer, off a paste, with no turn running and no
    // modifier (`handle_inline_banner_key`).
    if c.text().is_empty()
        && !ui.draft.in_burst()
        && !vim::mode(&ui.draft).searching
        && unmodified(key)
        && let Some(shown) = banner.keys.get().backend
        && !running
    {
        let keys = banner.keys.get();
        if pressed_fixed(fixed::DISMISS, key) && keys.dismissible && !overlay {
            emit(DraftAction::BannerDismiss(shown));
            return true;
        }
        if let Some(row) = key
            .text()
            .and_then(|digit| digit.parse::<usize>().ok())
            .filter(|n| (1..=keys.actions).contains(n))
        {
            banner.options.set(row - 1);
            emit(DraftAction::BannerPick(shown, row - 1));
            return true;
        }
    }
    // Edit-queued key goes to waiting questions or the queue before the field's own keys
    // (`handle_question_key`, the queue's pop).
    if edit_queued && !ui.draft.in_burst() && pressed(keymap, CHAT_EDIT_QUEUED_MESSAGE, key) {
        emit(DraftAction::EditQueued);
        return true;
    }
    // Ctrl+D on an empty composer quits (`on_ctrl_d`); the field would treat it as delete-forward.
    if c.text().is_empty() && !ui.draft.in_burst() && pressed_fixed(fixed::QUIT_ON_EMPTY, key) {
        emit(DraftAction::CtrlD);
        return true;
    }
    // Keys held as a paste belong to the burst detector, not shortcuts (`is_in_paste_burst`).
    if !c.text().is_empty() || ui.draft.in_burst() || holds_ctrl_or_alt(key) {
        return false;
    }
    // Normal mode's search keys come first (`wants_vim_search_key`: `?` searches backward).
    if vim::wants_search_key(&ui.draft, keymap, key) {
        return false;
    }
    if pressed_fixed(fixed::OPEN_SHORTCUTS, key) {
        emit(DraftAction::Shortcuts);
        return true;
    }
    if pressed_fixed(fixed::OPEN_AGENTS_FROM_LEFT, key)
        // Plain Left only (`key_hint::plain(KeyCode::Left)`): Shift+Left is edit-queued.
        && unmodified(key)
        && vim::agents_key_available(&ui.draft, keymap)
        && !pressed(keymap, CHAT_EDIT_QUEUED_MESSAGE, key)
    {
        emit(DraftAction::Agents);
        return true;
    }
    false
}

fn jump_of(key: &KeyPress) -> Option<DraftAction> {
    if pressed_fixed(fixed::TRANSCRIPT_TOP, key) || pressed_fixed(fixed::TRANSCRIPT_TOP_ALT, key) {
        Some(DraftAction::Beginning)
    } else if pressed_fixed(fixed::TRANSCRIPT_LATEST, key)
        || pressed_fixed(fixed::TRANSCRIPT_LATEST_ALT, key)
    {
        Some(DraftAction::Latest)
    } else {
        None
    }
}
