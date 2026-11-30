//! The transcript's modes as key layers (tree §0.2, §3; person 2026-11-30 §8.1): select, copy,
//! Find reading, activity focus, prompt browsing, a held selection, the presets menu and the
//! detailed transcript's close key are each one `EditingKeys` over the composer's field. The
//! composer keeps the focus and its caret (oracle). Each layer is always mounted and answers only
//! while its mode is on (mounting one would remount the composer); a mode's state is its
//! controller in `ThreadUi`. rtwk asks the nearest `EditingKeys` first, so the composer mounts
//! these innermost, before its draft and editing keys. What a layer asks of the page (a copy, a
//! prompt to edit, a preset, a workspace key) it raises as an intent (`pages/session/intents.rs`).

use std::rc::Rc;

use rtwk::editing::{EditingKeys, KeyCx, TextEditingController};
use rtwk::focus::{AnyIntent, KeyPress};
use rtwk::gestures::MouseTracker;
use rtwk::provider::{Provider, read};
use rtwk::{AnyWidget, Cx};

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::{GLOBAL_OPEN_TRANSCRIPT, PAGER_CLOSE_TRANSCRIPT};
use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::app::view::Hs;
use crate::keymap::press::{PaneActivationGuard, is_escape, yielding};
use crate::keymap::{chords_of, pressed};
use crate::pages::session::backtrack;
use crate::pages::session::intents::{
    BrowseIntent, PresetsIntent, SelectionIntent, WorkspaceIntent,
};
use crate::pages::session::live::browse::{self, Browse};
use crate::pages::session::side_pane;
use crate::sheets::select::hud;
use crate::widgets::finder::{self, Mode as FindMode};
use crate::widgets::thread_ui::{Input, Overlay, ThreadUi};

use super::copy::{self, CopyJob, CopyOrigin};
use super::select;
use super::selection::{self, Key as SelectionKey};

type Take = dyn Fn(&ThreadUi, &Keymap, &KeyPress, &dyn Fn(AnyIntent)) -> bool;

/// The layers over `child` (the composer's field), outermost first: the workspace's single keys,
/// the detailed transcript's close key, a click's point, a held selection, browsing, select mode,
/// copy mode, Find reading, Find's held match, activity focus, the presets menu, and the first
/// layer (a fresh pane switch key; another key ends the Esc pair). What a layer asks of the page
/// it raises as an intent through `tell`. The pane switch key's guard, the pointer's presses and
/// whether the chat is a workspace pane are the composer's to read.
pub fn install<S: rtwk::State>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    keymap: &Rc<Keymap>,
    workspace: bool,
    tell: Rc<dyn Fn(AnyIntent)>,
    child: AnyWidget,
) -> AnyWidget {
    let presets_layer: Rc<Take> = Rc::new(take_presets);
    let workspace_layer: Rc<Take> =
        Rc::new(move |_, keymap, key, out| workspace && take_workspace(keymap, key, out));
    let mouse = MouseTracker::of(cx);
    let point_layer: Rc<Take> = Rc::new(move |ui, _, key, _| {
        mouse
            .as_ref()
            .is_some_and(|mouse| take_point(ui, mouse.presses(), key))
    });
    let activation = Provider::<PaneActivationGuard>::maybe_of(cx, false);
    let first: Rc<Take> = Rc::new(move |ui, _, key, _| {
        if let Some(activation) = &activation {
            activation.fresh(key);
        }
        // any other input between the two Escs ends the pair
        if !is_escape(key) {
            ui.modes.interrupt();
        }
        false
    });
    // rtwk asks the nearest layer first, so the field's keys are asked in the order `first`,
    // presets, activity, Find's held match, Find reading, copy, select, browsing, a held range,
    // a click's point, the detailed close key, the workspace's single keys
    let layers: [Rc<Take>; 12] = [
        workspace_layer,
        Rc::new(take_close_details),
        point_layer,
        Rc::new(take_range),
        Rc::new(take_browse),
        Rc::new(take_select),
        Rc::new(take_copy),
        Rc::new(take_find),
        Rc::new(take_found),
        Rc::new(take_activity),
        presets_layer,
        first,
    ];
    let mut widget = child;
    for take in layers.into_iter().rev() {
        let (ui, keymap, tell) = (ui.clone(), keymap.clone(), tell.clone());
        let composer = ui.composer.clone();
        widget = EditingKeys::new(
            yielding(
                move |_: &TextEditingController, key: &KeyPress, kcx: KeyCx| {
                    !kcx.read_only && take(&ui, &keymap, key, &|out| tell(out))
                },
            ),
            widget,
        )
        .controller(composer)
        .into();
    }
    widget
}

/// A workspace pane's single key, after every mode's.
fn take_workspace(keymap: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    let Some(msg) = side_pane::single(keymap, key) else {
        return false;
    };
    out(AnyIntent::new(WorkspaceIntent(msg)));
    true
}

/// The detailed transcript (Ctrl+T) closes on its close key, Esc aside (Esc is the page's ladder).
fn take_close_details(
    ui: &ThreadUi,
    keymap: &Keymap,
    key: &KeyPress,
    _: &dyn Fn(AnyIntent),
) -> bool {
    if !ui.may_close_transcript() || is_escape(key) || !pressed(keymap, PAGER_CLOSE_TRANSCRIPT, key)
    {
        return false;
    }
    ui.modes.switch_details(&ui.follow, ui.find.active(), true);
    true
}

/// The presets menu takes its keys; any other closes it and goes on (`hud::Step::Other`).
fn take_presets(ui: &ThreadUi, _: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    if ui.overlay.value() != Overlay::Presets {
        return false;
    }
    let step = hud::Step::of(key);
    out(AnyIntent::new(PresetsIntent(step)));
    step.is_taken()
}

/// F4: a fold or a cell of the transcript in focus: the keys of a list; a key not its own lets
/// go of it and goes on (`handle_disclosure_key`). Not while Find's query is edited.
fn take_activity(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, _: &dyn Fn(AnyIntent)) -> bool {
    if ui.find.mode() == FindMode::Editing || ui.modes.detailed() {
        return false;
    }
    matches!(
        ui.activity.key(keymap, key),
        Some(super::activity_focus::Step::Taken)
    )
}

/// Esc Esc: the prompts are browsed; another key ends browsing and goes on to the composer.
fn take_browse(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    if !ui.modes.browsing() {
        return false;
    }
    // a prefix of `open_transcript` goes on to the leader layer
    let opens = chords_of(keymap, GLOBAL_OPEN_TRANSCRIPT);
    if opens.iter().any(|(prefix, _)| prefix.accepts_press(key)) {
        return false;
    }
    match browse::key(keymap, key) {
        Some(step) => {
            out(AnyIntent::new(BrowseIntent(step)));
            true
        }
        None => {
            out(AnyIntent::new(BrowseIntent(Browse::Leave)));
            false
        }
    }
}

/// A held selection (mouse range, Shift+arrows): its arrows extend it, its copy keys and Esc
/// come before the field's.
fn take_range(ui: &ThreadUi, _: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    if !ui.find.active() && ui.select.extend(key, &ui.selection) {
        return true;
    }
    if ui.select.active() || !(ui.selection.held() || ui.select.extending()) {
        return false;
    }
    selection::key(key).is_some_and(|taken| {
        out(AnyIntent::new(SelectionIntent(taken)));
        true
    })
}

/// A click's point: Enter keeps it (no copy, no send), Esc clears it, another key lets it go.
fn take_point(ui: &ThreadUi, presses: u64, key: &KeyPress) -> bool {
    if !ui.selection.owns_pointer_point(presses) {
        return false;
    }
    let step = selection::key(key);
    if step != Some(SelectionKey::CopyAndFollow) {
        ui.selection.clear_pointer_point();
    }
    matches!(
        step,
        Some(SelectionKey::CopyAndFollow | SelectionKey::Clear)
    )
}

/// A match Find holds (paused): the selection's copy keys and Esc, whatever the composer holds.
fn take_found(ui: &ThreadUi, _: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    if !ui.find.paused() || ui.select.active() {
        return false;
    }
    selection::key(key).is_some_and(|taken| {
        out(AnyIntent::new(SelectionIntent(taken)));
        true
    })
}

/// `leader [`: the caret over the transcript; a key of the mode ends here (`handle_select_mode_key`).
fn take_select(ui: &ThreadUi, keymap: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    let host = |step: select::Step| match step {
        select::Step::Copy => out(AnyIntent::new(SelectionIntent(SelectionKey::Copy))),
        select::Step::CopyAndFollow => {
            out(AnyIntent::new(SelectionIntent(SelectionKey::CopyAndFollow)));
            ui.modes.hold(Input::Plain);
        }
        select::Step::Exit => ui.modes.hold(Input::Plain),
        select::Step::Moved | select::Step::Find => {}
    };
    ui.select.take(keymap, key, &ui.selection, &ui.find, &host)
}

/// F3 once a match is read: the reader's keys (the query's field has its own layer).
fn take_find(ui: &ThreadUi, _: &Keymap, key: &KeyPress, _: &dyn Fn(AnyIntent)) -> bool {
    if !ui.find.reading() {
        return false;
    }
    finder::key(ui.find.mode(), key).is_some_and(|taken| ui.find.take(taken))
}

/// `/copy`: the mode's keys while it is on (`handle_copy_mode_key`).
fn take_copy(ui: &ThreadUi, _: &Keymap, key: &KeyPress, out: &dyn Fn(AnyIntent)) -> bool {
    if !ui.copy.active() || ui.find.active() {
        return false;
    }
    let Some(step) = ui.copy.key(key) else {
        return false;
    };
    match step {
        copy::Step::Moved => {}
        copy::Step::Copy => {
            // the target is what the area selects: `copying` keeps its own source for the copy
            ui.copy.copying();
            out(AnyIntent::new(SelectionIntent(SelectionKey::CopyAndFollow)));
            ui.modes.hold(Input::Plain);
        }
        copy::Step::Exit => {
            ui.copy.end(&ui.selection);
            if let Some(follow) = ui.copy.reader() {
                follow.jump_to_latest();
            }
            ui.modes.hold(Input::Plain);
        }
        copy::Step::Page(pages) => ui.follow.page(i64::from(pages)),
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
    let job = ui.copy.shape(CopyJob::selected(
        text,
        true,
        &read::<TuiSettings, _>(cx),
        origin,
    ));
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
