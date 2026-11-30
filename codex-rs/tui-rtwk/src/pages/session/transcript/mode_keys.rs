//! The transcript's modes as key layers (tree §0.2, §3; person 2026-11-30 §8.1): select, copy,
//! Find reading, activity focus, prompt browsing, a held selection, the presets menu and the
//! detailed transcript's close key are each one `EditingKeys` over the composer's field. The
//! composer keeps the focus and its caret (oracle). Each layer is always mounted and answers only
//! while its mode is on (mounting one would remount the composer); a mode's state is its
//! controller in `ThreadUi`. rtwk asks the nearest `EditingKeys` first, so the composer mounts
//! these innermost (`Composer::mode_keys`), before its draft and editing keys.

use std::cell::Cell;
use std::rc::Rc;

use rtwk::editing::{EditingKeys, KeyCx, TextEditingController};
use rtwk::focus::KeyPress;
use rtwk::provider::read;
use rtwk::{AnyWidget, Cx, Handler};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::PAGER_CLOSE_TRANSCRIPT;
use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::app::view::Hs;
use crate::keymap::press::{is_escape, yielding};
use crate::keymap::pressed;
use crate::pages::session::backtrack;
use crate::pages::session::live::browse::{self, Browse};
use crate::sheets::select::hud;
use crate::widgets::finder;
use crate::widgets::thread_ui::{Input, ThreadUi};

use super::copy::{self, CopyJob, CopyOrigin};
use super::select;
use super::selection::{self, Key as SelectionKey};

/// What a mode's key asks of the page: what needs the app (a copy, an edit of a prompt, a
/// preset). The rest a layer does on its controller.
#[derive(Clone, Debug, PartialEq)]
pub enum ModeOut {
    /// A key of the selection (held range, select mode's copy and exit, copy mode's Enter).
    Selection(SelectionKey),
    /// A key of prompt browsing.
    Browse(Browse),
    /// A key of the open presets menu.
    Presets(hud::Step),
}

/// What the page hands the layers: where their asks go, and whether the presets menu is open
/// (the page's overlay state, mirrored when it changes).
#[derive(Clone)]
pub struct ModeKeysConfig {
    pub on_out: Handler<ModeOut>,
    pub presets: Rc<Cell<bool>>,
}

impl PartialEq for ModeKeysConfig {
    fn eq(&self, other: &ModeKeysConfig) -> bool {
        self.on_out == other.on_out && Rc::ptr_eq(&self.presets, &other.presets)
    }
}

type Take = dyn Fn(&ThreadUi, &Keymap, &KeyPress, &dyn Fn(ModeOut)) -> bool;

/// The layers over `child` (the composer's field), outermost first: the detailed transcript's
/// close key, presets, activity focus, browsing, a held selection, select mode, Find reading,
/// copy mode (which takes every key while on).
pub fn install(
    ui: &Rc<ThreadUi>,
    keymap: &Rc<Keymap>,
    presets: Rc<Cell<bool>>,
    tell: Rc<dyn Fn(ModeOut)>,
    child: AnyWidget,
) -> AnyWidget {
    let presets_layer: Rc<Take> = Rc::new(move |ui, _, key, out| take_presets(ui, &presets, key, out));
    let layers: [Rc<Take>; 8] = [
        Rc::new(take_close_details),
        presets_layer,
        Rc::new(take_activity),
        Rc::new(take_browse),
        Rc::new(take_range),
        Rc::new(take_select),
        Rc::new(take_find),
        Rc::new(take_copy),
    ];
    let mut widget = child;
    for take in layers.into_iter().rev() {
        let (ui, keymap, tell) = (ui.clone(), keymap.clone(), tell.clone());
        let composer = ui.composer.clone();
        widget = EditingKeys::new(
            yielding(move |_: &TextEditingController, key: &KeyPress, kcx: KeyCx| {
                !kcx.read_only && take(&ui, &keymap, key, &|out| tell(out))
            }),
            widget,
        )
        .controller(composer)
        .into();
    }
    widget
}

/// The detailed transcript (Ctrl+T) closes on its close key, Esc aside (Esc is the page's ladder).
fn take_close_details(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, _: &dyn Fn(ModeOut)) -> bool {
    if !ui.may_close_transcript() || is_escape(key) || !pressed(keymap, PAGER_CLOSE_TRANSCRIPT, key) {
        return false;
    }
    ui.modes.switch_details(&ui.follow, ui.find.active(), true);
    true
}

/// The presets menu takes its keys; any other closes it and goes on (`hud::Step::Other`).
fn take_presets(ui: &ThreadUi, open: &Cell<bool>, key: &KeyPress, out: &dyn Fn(ModeOut)) -> bool {
    let _ = ui;
    if !open.get() {
        return false;
    }
    let step = hud::Step::of(key);
    out(ModeOut::Presets(step));
    step.is_taken()
}

/// F4: a fold of the transcript has the focus; a key not its own lets go and goes on.
fn take_activity(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, _: &dyn Fn(ModeOut)) -> bool {
    if !ui.activity.focused() || ui.modes.detailed() {
        return false;
    }
    match ui.activity.key(keymap, key) {
        Some(super::activity_focus::Step::Taken) => true,
        Some(super::activity_focus::Step::Left) | None => {
            ui.activity.leave();
            false
        }
    }
}

/// Esc Esc: the prompts are browsed; another key ends browsing and goes on to the composer.
fn take_browse(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, out: &dyn Fn(ModeOut)) -> bool {
    if !ui.modes.browsing() {
        return false;
    }
    match browse::key(keymap, key) {
        Some(step) => {
            out(ModeOut::Browse(step));
            true
        }
        None => {
            out(ModeOut::Browse(Browse::Leave));
            false
        }
    }
}

/// A held selection (mouse range, Shift+arrows): its copy keys and Esc come before the field's.
fn take_range(ui: &ThreadUi, _: &Keymap, key: &KeyPress, out: &dyn Fn(ModeOut)) -> bool {
    if ui.select.active() || ui.copy.active() {
        return false;
    }
    let paused = ui.find.paused();
    if !(ui.selection.held() || paused) || (ui.find.active() && !paused) {
        return false;
    }
    match selection::key(key) {
        Some(taken) => {
            out(ModeOut::Selection(taken));
            true
        }
        None => false,
    }
}

/// `leader [`: the caret over the transcript.
fn take_select(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, out: &dyn Fn(ModeOut)) -> bool {
    if !ui.select.active() || ui.find.active() {
        return false;
    }
    let host = |step: select::Step| match step {
        select::Step::Copy => out(ModeOut::Selection(SelectionKey::Copy)),
        select::Step::CopyAndFollow => out(ModeOut::Selection(SelectionKey::CopyAndFollow)),
        select::Step::Moved | select::Step::Exit | select::Step::Find => {}
    };
    if ui.select.take(keymap, key, &ui.selection, &ui.find, &host) {
        return true;
    }
    ui.select.extending() && ui.select.extend(key, &ui.selection)
}

/// F3 once a match is read: the reader's keys (the query's field has its own layer).
fn take_find(ui: &ThreadUi, _: &Keymap, key: &KeyPress, _: &dyn Fn(ModeOut)) -> bool {
    if !ui.find.reading() {
        return false;
    }
    finder::key(ui.find.mode(), key).is_some_and(|taken| ui.find.take(taken))
}

/// `/copy`: every key is the mode's while it is on.
fn take_copy(ui: &ThreadUi, _: &Keymap, key: &KeyPress, out: &dyn Fn(ModeOut)) -> bool {
    if !ui.copy.active() || ui.find.active() {
        return false;
    }
    match ui.copy.key(key) {
        Some(copy::Step::Copy) => out(ModeOut::Selection(SelectionKey::CopyAndFollow)),
        Some(copy::Step::Exit) => ui.copy.end(&ui.selection),
        Some(copy::Step::Page(pages)) => ui.follow.page(i64::from(pages)),
        Some(copy::Step::Moved) | None => {}
    }
    true
}

/// What a selection key does (oracle `handle_selection_key`): copy what is selected (or what
/// copy mode kept), and go back to the last row once it is delivered; Esc lets it go.
pub fn selected<S>(ui: &ThreadUi, hs: &Hs, cx: &mut Cx<'_, S>, key: SelectionKey) {
    let selection = ui.selection.controller();
    if key == SelectionKey::Clear {
        ui.select.end_extension();
        selection.clear();
        return;
    }
    let mut text = selection.text();
    if text.is_empty()
        && let Some(kept) = ui.copy.kept()
    {
        text = kept;
    }
    if text.is_empty() {
        return;
    }
    let origin = CopyOrigin::capture(&ui.selection, &ui.follow, &ui.find, &ui.select, cx);
    let job = ui
        .copy
        .shape(CopyJob::selected(text, true, &read::<TuiSettings, _>(cx), origin));
    let job = if key == SelectionKey::CopyAndFollow {
        job.following()
    } else {
        job
    };
    cx.emit(&hs.copy, job);
}

/// What a key of prompt browsing does; Enter's prompt is edited by the thread.
pub fn browsed<S>(ui: &ThreadUi, hs: &Hs, cx: &mut Cx<'_, S>, step: Browse) {
    if matches!(step, Browse::Cancel | Browse::Leave) {
        ui.modes.cancel_browsing(&ui.follow);
        return;
    }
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

/// Whether the transcript takes keys in a mode of its own now (the field's keys wait).
pub fn moded(ui: &ThreadUi) -> bool {
    ui.input() != Input::Plain || ui.modes.browsing() || ui.activity.focused()
}
