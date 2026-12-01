//! What the page's intents do (`session_page.rs` binds them): plain functions over the thread's
//! controllers and the app's providers. Esc's ladder, Ctrl+C and Ctrl+D, the transcript's
//! scroll, the overlay and the banner; the chat's key actions are in `chat_keys.rs`, the presets
//! menu's in `page_actions/presets.rs`.

use std::rc::Rc;

use rtwk::focus::KeyRepeat;
use rtwk::navigation::{Navigator, PageRoute};
use rtwk::provider::read;
use rtwk::{Cx, State};

use codex_tui_core::app::Intent as AppIntent;
use codex_tui_core::commands::{SlashCommand, Target};
use codex_tui_core::keymap::actions::{CHAT_INTERRUPT_TURN, PAGER_CLOSE_TRANSCRIPT};
use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::backtrack::{EscStep, Targets};
use codex_tui_core::screens::select::reasoning::Direction;
use codex_tui_core::screens::{ScreenIntent, ScreenThreadIntent, chat};
use codex_tui_core::threads::{DueCommand, Note, NoteKey, Ran, ThreadModel, Toggle};

use crate::app::debug::menu::DebugMenu;
use crate::app::view::Hs;
use crate::features::{self, PageKey};
use crate::pages::session::actions::reasoning_shortcut;
use crate::pages::session::backtrack;
use crate::pages::session::banners::BannerController;
use crate::pages::session::composer::{clear_sent, submission};
use crate::pages::session::composer_slot::{self, send};
use crate::pages::session::intents::{Banner, Scroll};
use crate::pages::session::live::browse::{self, Browse};
use crate::pages::session::open::open;
use crate::pages::session::session_page::St;
use crate::pages::session::side_pane;
use crate::pages::session::thread_ui::{Overlay, OverlayController, ThreadUi};
use crate::pages::session::transcript::TranscriptModes;
use crate::sheets::select::hud::Step as PresetStep;

mod presets;
pub(super) use presets::presets;
pub(in crate::pages::session) use super::reading::{copy, selection};

pub(super) fn hs<S: 'static>(cx: &mut Cx<'_, S>) -> Rc<Hs> {
    read::<Hs, _>(cx)
}

/// Ctrl+C: during the provisional chat it clears or quits; else the side conversation ends, a
/// feature takes it, the turn stops, or the app quits (`on_ctrl_c`).
pub(super) fn ctrl_c<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    if cx.key_repeat().is_repeat() {
        return;
    }
    let hs = hs(cx);
    if send::provisional(cx) {
        if ui.composer.text.text().is_empty() {
            cx.emit(&hs.quit, ());
        } else {
            clear_sent(ui);
            ui.composer.draft.clear_confirmed();
        }
        return;
    }
    ui.modes.interrupt();
    let draft = ui.composer.draft.message(&[]);
    if draft.text.is_empty()
        && draft.images.is_empty()
        && draft.remote_images.is_empty()
        && !ui.composer.draft.shell()
        && side_pane::interrupt_side(cx)
    {
        return;
    }
    if feature_takes(PageKey::Interrupt, ui, cx, &hs) {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    if thread.can_interrupt() {
        cx.emit(&hs.interrupt, thread.id().clone());
    } else {
        cx.emit(&hs.quit, ());
    }
}

/// Ctrl+D: a feature takes it, or the app quits on an empty draft while nothing runs.
pub(super) fn ctrl_d<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    if send::provisional(cx) {
        if ui.composer.text.text().is_empty() {
            cx.emit(&hs.quit, ());
        }
        return;
    }
    if feature_takes(PageKey::Quit, ui, cx, &hs) {
        return;
    }
    if ui.composer.text.text().is_empty() && !read::<ThreadModel, _>(cx).is_running() {
        cx.emit(&hs.quit, ());
    }
}

/// A feature that owns the thread shown takes Ctrl+C or Ctrl+D first (`maybe_return_from_side`).
fn feature_takes<S: 'static>(key: PageKey, ui: &ThreadUi, cx: &mut Cx<'_, S>, hs: &Hs) -> bool {
    let thread = read::<ThreadModel, _>(cx).id().clone();
    match features::run_key(key, &thread, &submission(ui), cx) {
        Some(intent) => {
            cx.emit(&hs.intent, AppIntent::Feature(intent));
            true
        }
        None => false,
    }
}

/// Esc, the page's ladder: the overlay, a banner that can be dismissed, the confirmed startup
/// draft, browsing, the detailed transcript's backtrack, the reader's way back, a running turn, a
/// page over another, the backtrack's priming. The questions' editor and the locks take Esc
/// themselves.
pub(super) fn escape<S: 'static>(s: &St, cx: &mut Cx<'_, S>) {
    // Only reported repeats are ignored here: `Esc Esc` backtrack double-taps can arrive within
    // rtwk's 60 ms `repeat_gap` (e.g. two kitty press reports in one read or `KEY_PACE_MS = 10`).
    if cx.key_repeat() == KeyRepeat::Reported {
        return;
    }
    let (ui, overlay) = (&s.ui, &s.overlay);
    let (modes, hs) = (&ui.modes, hs(cx));
    // Esc on an empty shell prompt leaves shell mode, before anything else of the ladder
    if ui.composer.text.text().is_empty() && ui.composer.draft.set_shell(false) {
        return;
    }
    if overlay.value() != Overlay::None {
        overlay.set_value(Overlay::None);
        return;
    }
    if dismissible(s, cx) {
        banner(&s.banner, cx, Banner::Dismiss);
        return;
    }
    // Esc cancels the confirmed startup draft: the text stays (`cancel_startup_submission`)
    if ui.composer.draft.clear_confirmed() || send::provisional(cx) {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    if modes.browsing() {
        modes.leave_browsing();
        return;
    }
    // the detailed transcript with an empty composer: Esc browses the prompts; with none to
    // browse the transcript closes and the chat says so
    if modes.detailed() && ui.composer.text.text().is_empty() {
        let targets = Targets::of(thread.transcript(), thread.can_load_history());
        if modes.esc(Some(thread.id()), targets) == EscStep::NoPrevious {
            modes.close();
            no_previous(&thread, cx, &hs);
        }
        return;
    }
    let keymap = crate::keymap::keymap(cx);
    let esc_is = |id| {
        crate::keymap::press_for(fixed::ESCAPE)
            .is_some_and(|esc| crate::keymap::pressed(&keymap, id, &esc))
    };
    if may_close_transcript(ui, &s.ui.reader) && esc_is(PAGER_CLOSE_TRANSCRIPT) {
        modes.close();
        return;
    }
    // Esc is the reader's way back before it is the chat's (`handle_scroll_key`)
    let empty = ui.composer.text.text().is_empty();
    let editing = thread.screen_slots().backtrack.editing();
    let away = ui.follow.away();
    if away && (!empty || thread.can_interrupt() || editing) {
        ui.follow.jump_to_latest();
        if !empty || thread.can_interrupt() {
            return;
        }
    }
    if thread.can_interrupt() {
        if esc_is(CHAT_INTERRUPT_TURN) {
            interrupt(&thread, cx, &hs);
        }
        return;
    }
    // the chat as a page over another (a debug entry) goes back
    if Navigator::maybe_pop(cx) {
        return;
    }
    // the first Esc primes, the second opens the detailed transcript with the newest prompt
    // marked (`handle_backtrack_esc_key`); while an edit is under way no other starts
    if !editing {
        let targets = Targets::of(thread.transcript(), thread.can_load_history());
        match modes.chat_esc(Some(thread.id()), empty, targets) {
            EscStep::Primed { .. } => {
                if away {
                    ui.follow.jump_to_latest();
                }
            }
            EscStep::NoPrevious => {
                if away {
                    ui.follow.jump_to_latest();
                }
                no_previous(&thread, cx, &hs);
            }
            _ => {
                if away && !modes.browsing() {
                    ui.follow.jump_to_latest();
                }
            }
        }
    }
}

/// A banner stands that Esc dismisses: the draft is empty (no paste on its way) and no turn runs
/// (`dismissible` is the banner's own say).
fn dismissible<S: 'static>(s: &St, cx: &mut Cx<'_, S>) -> bool {
    let keys = s.banner.keys();
    let c = &s.ui.composer;
    keys.backend.is_some()
        && keys.dismissible
        && c.text.text().is_empty()
        && !c.burst.in_burst()
        && !read::<ThreadModel, _>(cx).task_running()
}

/// The detailed transcript (Ctrl+T) is open with no other mode of the reader on it: its close
/// key (and Esc) closes it.
pub(super) fn may_close_transcript(ui: &ThreadUi, modes: &TranscriptModes) -> bool {
    ui.modes.detailed()
        && !ui.modes.browsing()
        && modes.mode.value() == crate::pages::session::transcript::Mode::Reading
        && !modes.area.has_selection()
}

fn no_previous<S: 'static>(thread: &ThreadModel, cx: &mut Cx<'_, S>, hs: &Hs) {
    let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::NoPreviousMessage);
    cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
}

/// Interrupting with steers waiting sends them together.
fn interrupt<S: 'static>(thread: &ThreadModel, cx: &mut Cx<'_, S>, hs: &Hs) {
    if !thread.can_interrupt() {
        return;
    }
    let waiting = !thread.pending_steers().is_empty()
        || (thread.screen_slots().chat.review_mode() && !thread.rejected_steers().is_empty());
    if waiting {
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::InterruptForSteers);
        cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
    } else {
        cx.emit(&hs.interrupt, thread.id().clone());
    }
}

/// A configured interrupt binding other than the physical Escape.
pub(super) fn interrupt_turn<S: 'static>(cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    interrupt(&read::<ThreadModel, _>(cx), cx, &hs);
}

pub(super) fn debug_menu<S: 'static>(cx: &mut Cx<'_, S>) {
    drop(Navigator::of(cx).push::<()>(PageRoute::<()>::new(|_| DebugMenu.into())));
}

pub(super) fn scroll<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, to: Scroll) {
    if ui.reader.mode.value() == crate::pages::session::transcript::Mode::Find {
        ui.reader.clear_retained();
        ui.follow.release();
    }
    match to {
        Scroll::Page(pages) => ui.follow.page(i64::from(pages)),
        Scroll::Top => crate::pages::session::transcript::history::to_beginning(cx, &ui.follow),
        // the way to the latest lets the range go
        Scroll::Latest => {
            ui.reader.let_go();
            ui.follow.jump_to_latest();
        }
    }
}

pub(super) fn queue<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    send::queue_draft(ui, cx, &hs);
}

/// A command picked in the popup. A page's own handler has no `Actions` above it to ask for the
/// `/presets` menu: it opens it here, as `due` does.
pub(super) fn pick<S: State>(
    ui: &ThreadUi,
    overlay: &OverlayController,
    cx: &mut Cx<'_, S>,
    text: &Rc<str>,
) {
    let hs = hs(cx);
    if let Some(Ran::Dispatched(d)) = send::picked(text, ui, cx, &hs)
        && d.command == Some(SlashCommand::Presets)
    {
        presets(ui, overlay, cx, PresetStep::Open);
    }
}

/// The edit-queued key: the questions' editor opens when questions wait, else the newest queued
/// message comes back to the composer.
pub(super) fn edit_queued<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let hs = hs(cx);
    composer_slot::edit_queued(ui, cx, &hs);
}

/// `←` on an empty composer (or a read-only / provider-locked thread): the agents page.
pub(super) fn agents<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let keymap = read::<codex_tui_core::keymap::Keymap, _>(cx);
    if !crate::pages::session::composer::edit_keys::agents_key_available(&ui.composer, &keymap) {
        return;
    }
    let thread = read::<ThreadModel, _>(cx);
    let blocked = thread.read_only() || composer_slot::lock_of(&thread).is_some();
    if ui.composer.text.text().is_empty() || blocked {
        if blocked {
            ui.modes.close();
        }
        open(cx, Target::Agents);
    }
}

/// The Vim toggle key was pressed: the chat says which way it went.
pub(super) fn vim_toggled<S: 'static>(cx: &mut Cx<'_, S>, on: bool) {
    let hs = hs(cx);
    let thread = super::thread_address(&read::<ThreadModel, _>(cx));
    let note = Note::from(NoteKey::Toggled(Toggle::Vim, on));
    cx.emit(
        &hs.screen,
        ScreenIntent::from(chat::Intent::Note { thread, note }),
    );
}

/// `?`: the shortcut overlay above the composer.
pub(super) fn toggle_shortcuts(overlay: &OverlayController) {
    let next = if overlay.value().is_shortcuts() {
        Overlay::None
    } else {
        Overlay::Shortcuts(crate::sheets::dialogs::ShortcutView::List)
    };
    overlay.set_value(next);
}

/// Tab / free F-key: switches the open shortcut overlay between List and Keyboard.
pub(super) fn toggle_shortcut_view(overlay: &OverlayController) {
    if let Some(view) = overlay.value().shortcut_view() {
        overlay.set_value(Overlay::Shortcuts(view.other()));
    }
}

pub(super) fn reasoning<S: 'static>(cx: &mut Cx<'_, S>, direction: Direction) {
    let hs = hs(cx);
    reasoning_shortcut(cx, &hs, direction);
}

pub(super) fn banner<S: 'static>(controller: &BannerController, cx: &mut Cx<'_, S>, key: Banner) {
    let hs = hs(cx);
    let Some(shown) = controller.keys().backend else {
        return;
    };
    match key {
        Banner::Pick(row) => shown.pick(row, &hs, cx),
        Banner::Dismiss => shown.dismiss(controller, &hs, cx),
    }
}

/// `change_host`: the empty conversation moves to the next backend (not under the overlay).
pub(super) fn change_host<S: 'static>(overlay: &OverlayController, cx: &mut Cx<'_, S>) {
    if !overlay.value().is_shortcuts() {
        let hs = hs(cx);
        cx.emit(&hs.cycle, ());
    }
}

/// A key of the pager, in a page that only reads: the transcript scrolls.
pub(super) fn pager<S: 'static>(
    ui: &ThreadUi,
    cx: &mut Cx<'_, S>,
    msg: &crate::pages::session::transcript::pager::Msg,
) {
    use crate::pages::session::transcript::pager::Msg;
    if ui.reader.mode.value() == crate::pages::session::transcript::Mode::Find
        && matches!(
            msg,
            Msg::HalfPages(_) | Msg::Rows(_) | Msg::Top | Msg::Bottom
        )
    {
        ui.reader.clear_retained();
        ui.follow.release();
    }
    match msg {
        // the ends are the chat's Ctrl+Home and Ctrl+End: older pages are waited for
        Msg::Top => scroll(ui, cx, Scroll::Top),
        Msg::Bottom => scroll(ui, cx, Scroll::Latest),
        _ => browse::pager(msg, &ui.modes, &ui.follow),
    }
}

/// What a key of prompt browsing does; Enter's prompt is edited by the thread.
pub(super) fn browse<S: 'static>(ui: &ThreadUi, cx: &mut Cx<'_, S>, step: Browse) {
    let hs = hs(cx);
    let thread = read::<ThreadModel, _>(cx);
    let targets = Targets::of(thread.transcript(), thread.can_load_history());
    browse::take(&step, &ui.modes, &ui.follow, targets.count);
    if step == Browse::Confirm
        && let Some(chosen) = ui.modes.confirm(Some(thread.id()), targets.count)
    {
        ui.modes.close();
        if let Some(intent) = backtrack::edit_intent(cx, &thread, &chosen) {
            cx.emit(&hs.thread_screen, (thread.id().clone(), intent));
        }
    }
}

/// A command the queue waits for runs through the dispatch a typed line does, and the thread is
/// told what it opened (`Edge::Due`, once, in the page that is in front).
pub(super) fn due(s: &St, cx: &mut Cx<'_, St>, due: &DueCommand) {
    let ui = &s.ui;
    let hs = hs(cx);
    if read::<ThreadModel, _>(cx).due_command() != Some(due) {
        return;
    }
    if let Some(ran) = crate::pages::session::composer::queue::run_due(due, ui, cx, &hs) {
        // `/presets` from the queue opens the menu in the page's own overlay (a typed one asks
        // the page's `Actions`, which a handler of the page has no ancestor of)
        if matches!(&ran, Ran::Dispatched(d) if d.command == Some(SlashCommand::Presets)) {
            presets(ui, &s.overlay, cx, PresetStep::Open);
        }
        let intent = ScreenThreadIntent::Chat(chat::ThreadIntent::QueueEvent(due.report(ran)));
        cx.emit(
            &hs.thread_screen,
            (due.operation().thread().clone(), intent),
        );
    }
}

/// The page is in front again (a sheet over it closed): the queue reconsiders what waits (a
/// command that ran a sheet held it), and a startup draft Enter confirmed goes on.
pub(super) fn front<S: State>(ui: &ThreadUi, cx: &mut Cx<'_, S>) {
    let (hs, thread) = (hs(cx), read::<ThreadModel, _>(cx));
    if !thread.queue().is_empty() {
        let resume = ScreenThreadIntent::Chat(chat::ThreadIntent::QueueResume);
        cx.emit(&hs.thread_screen, (thread.id().clone(), resume));
    }
    send::startup_ready(ui, cx, &hs);
}
