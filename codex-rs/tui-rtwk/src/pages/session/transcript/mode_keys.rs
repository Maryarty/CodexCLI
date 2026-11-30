//! The transcript's modes as key layers (tree §0.2, §1a, §3; person 2026-11-30 §8.1): select, copy,
//! Find reading, activity focus, prompt browsing, a held selection, a click's point, the presets
//! menu and the detailed transcript's close key are each one `EditingKeys` over the composer's
//! field. The composer keeps the focus and its caret (oracle). The layers are a
//! `ListenableBuilder` over what decides the mode (the reader's input, Find, the selection, the
//! activity focus, the overlay): it mounts only the layers whose mode is on now, and the field,
//! under a `GlobalKey` of the composer, keeps its state as they come and go. rtwk asks the nearest
//! `EditingKeys` first, so the table below lists the layers nearest first. What a layer asks of
//! the page (a copy, a prompt to edit, a preset, a workspace key) it raises as an intent
//! (`pages/session/intents.rs`).

use std::rc::Rc;

use rtwk::editing::{EditingKeys, TextEditingController};
use rtwk::focus::{AnyIntent, KeyPress};
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::MouseTracker;
use rtwk::layout::SizedBox;
use rtwk::provider::{Provider, read};
use rtwk::{AnyWidget, Cx, GlobalKey};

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
use crate::widgets::thread_ui::{Input, Overlay, OverlayController, ThreadUi};

use super::copy::{self, CopyJob, CopyOrigin};
use super::select;
use super::selection::{self, Key as SelectionKey};

/// What a layer reads and tells (handles the composer gave; no state of its own).
#[derive(Clone)]
struct Env {
    ui: Rc<ThreadUi>,
    overlay: OverlayController,
    keymap: Rc<Keymap>,
    tell: Rc<dyn Fn(AnyIntent)>,
    mouse: Option<MouseTracker>,
    activation: Option<Rc<PaneActivationGuard>>,
}

impl Env {
    fn out(&self, intent: AnyIntent) {
        (self.tell)(intent);
    }
}

/// One mode's layer: mounted while `on`, it answers `take`.
struct Layer {
    on: fn(&Env) -> bool,
    take: fn(&Env, &KeyPress) -> bool,
}

/// The layers a mode can have, nearest the field first.
const LAYERS: [Layer; 10] = [
    Layer {
        on: |env| env.overlay.value() == Overlay::Presets,
        take: take_presets,
    },
    Layer {
        on: |env| activity_on(&env.ui),
        take: take_activity,
    },
    Layer {
        on: |env| found_on(&env.ui),
        take: take_found,
    },
    Layer {
        on: |env| env.ui.find.reading(),
        take: take_find,
    },
    Layer {
        on: |env| env.ui.input() == Input::Copy,
        take: take_copy,
    },
    Layer {
        on: |env| env.ui.input() == Input::Select,
        take: take_select,
    },
    Layer {
        on: |env| env.ui.modes.browsing(),
        take: take_browse,
    },
    Layer {
        on: |env| !env.ui.find.active(),
        take: take_range,
    },
    Layer {
        on: |env| env.ui.selection.has_pointer_point(),
        take: take_point,
    },
    Layer {
        on: |env| env.ui.may_close_transcript(),
        take: take_close_details,
    },
];

/// The layers over `child` (the composer's field): the workspace's single keys outermost, then the
/// layers of the modes that are on, and nearest the field the first layer (a fresh pane switch
/// key; another key ends the Esc pair). `field` is the composer's `GlobalKey` for the field.
/// What a layer asks of the page it raises as an intent through `tell`. The pane switch key's
/// guard, the pointer's presses and whether the chat is a workspace pane are the composer's to read.
pub fn install<S: rtwk::State>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    keymap: &Rc<Keymap>,
    workspace: bool,
    tell: Rc<dyn Fn(AnyIntent)>,
    field: &GlobalKey,
    child: AnyWidget,
) -> AnyWidget {
    let env = Env {
        ui: ui.clone(),
        overlay: OverlayController::of(cx),
        keymap: keymap.clone(),
        tell,
        mouse: MouseTracker::of(cx),
        activation: Provider::<PaneActivationGuard>::maybe_of(cx, false),
    };
    let mode = <dyn Listenable>::merge(
        [
            ui.modes.listenable() as Rc<dyn Listenable>,
            ui.find.listenable(),
            ui.selection.listenable(),
            ui.selection.point_listenable(),
            ui.select.listenable(),
            ui.activity.listenable(),
            env.overlay.listenable(),
        ]
        .map(Some),
    );
    let field = mount(&env, first, child).with_key(field.key());
    let layers = {
        let env = env.clone();
        ListenableBuilder::new(Rc::new(mode), move |_, field| {
            let field = field.cloned().unwrap_or_else(|| SizedBox::shrink().into());
            LAYERS
                .iter()
                .filter(|layer| (layer.on)(&env))
                .fold(field, |inner, layer| mount(&env, layer.take, inner))
        })
        .child(field)
    };
    if workspace {
        mount(&env, take_workspace, layers.into())
    } else {
        layers.into()
    }
}

/// `take` as a door of the composer's field (not in a read-only field).
fn mount(env: &Env, take: fn(&Env, &KeyPress) -> bool, child: AnyWidget) -> AnyWidget {
    let composer = env.ui.composer.clone();
    let env = env.clone();
    EditingKeys::new(
        yielding(move |_: &TextEditingController, key: &KeyPress, kcx| {
            !kcx.read_only && take(&env, key)
        }),
        child,
    )
    .controller(composer)
    .into()
}

/// The first layer: a fresh pane switch key is noted, and any other key between the two Escs ends
/// the pair; never takes the key.
fn first(env: &Env, key: &KeyPress) -> bool {
    if let Some(activation) = &env.activation {
        activation.fresh(key);
    }
    if !is_escape(key) {
        env.ui.modes.interrupt();
    }
    false
}

/// A workspace pane's single key, after every mode's.
fn take_workspace(env: &Env, key: &KeyPress) -> bool {
    let Some(msg) = side_pane::single(&env.keymap, key) else {
        return false;
    };
    env.out(AnyIntent::new(WorkspaceIntent(msg)));
    true
}

/// The detailed transcript (Ctrl+T) closes on its close key, Esc aside (Esc is the page's ladder).
fn take_close_details(env: &Env, key: &KeyPress) -> bool {
    if is_escape(key) || !pressed(&env.keymap, PAGER_CLOSE_TRANSCRIPT, key) {
        return false;
    }
    let ui = &env.ui;
    ui.modes.switch_details(&ui.follow, ui.find.active(), true);
    true
}

/// The presets menu takes its keys; any other closes it and goes on (`hud::Step::Other`).
fn take_presets(env: &Env, key: &KeyPress) -> bool {
    let step = hud::Step::of(key);
    env.out(AnyIntent::new(PresetsIntent(step)));
    step.is_taken()
}

/// F4: a fold or a cell of the transcript in focus; not while Find's query is edited, nor in the
/// detailed transcript.
fn activity_on(ui: &ThreadUi) -> bool {
    ui.activity.focused() && ui.find.mode() != FindMode::Editing && !ui.modes.detailed()
}

/// A key not the focused cell's own lets go of it and goes on (`handle_disclosure_key`).
fn take_activity(env: &Env, key: &KeyPress) -> bool {
    matches!(
        env.ui.activity.key(&env.keymap, key),
        Some(super::activity_focus::Step::Taken)
    )
}

/// Esc Esc: the prompts are browsed; another key ends browsing and goes on to the composer.
fn take_browse(env: &Env, key: &KeyPress) -> bool {
    // a prefix of `open_transcript` goes on to the leader layer
    let opens = chords_of(&env.keymap, GLOBAL_OPEN_TRANSCRIPT);
    if opens.iter().any(|(prefix, _)| prefix.accepts_press(key)) {
        return false;
    }
    match browse::key(&env.keymap, key) {
        Some(step) => {
            env.out(AnyIntent::new(BrowseIntent(step)));
            true
        }
        None => {
            env.out(AnyIntent::new(BrowseIntent(Browse::Leave)));
            false
        }
    }
}

/// A held selection (mouse range, Shift+arrows): its arrows extend it (and begin it), its copy keys
/// and Esc come before the field's.
fn take_range(env: &Env, key: &KeyPress) -> bool {
    let ui = &env.ui;
    if ui.select.extend(key, &ui.selection) {
        return true;
    }
    if ui.select.active() || !(ui.selection.held() || ui.select.extending()) {
        return false;
    }
    selection::key(key).is_some_and(|taken| {
        env.out(AnyIntent::new(SelectionIntent(taken)));
        true
    })
}

/// A click's point: Enter keeps it (no copy, no send), Esc clears it, another key lets it go.
fn take_point(env: &Env, key: &KeyPress) -> bool {
    let ui = &env.ui;
    let presses = env.mouse.as_ref().map_or(0, MouseTracker::presses);
    if env.mouse.is_none() || !ui.selection.owns_pointer_point(presses) {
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

/// Find holds a match (paused): the selection's copy keys and Esc, whatever the composer holds.
fn found_on(ui: &ThreadUi) -> bool {
    ui.find.paused() && !ui.select.active()
}

fn take_found(env: &Env, key: &KeyPress) -> bool {
    selection::key(key).is_some_and(|taken| {
        env.out(AnyIntent::new(SelectionIntent(taken)));
        true
    })
}

/// `leader [`: the caret over the transcript; a key of the mode ends here (`handle_select_mode_key`).
fn take_select(env: &Env, key: &KeyPress) -> bool {
    let ui = &env.ui;
    let host = |step: select::Step| match step {
        select::Step::Copy => env.out(AnyIntent::new(SelectionIntent(SelectionKey::Copy))),
        select::Step::CopyAndFollow => {
            env.out(AnyIntent::new(SelectionIntent(SelectionKey::CopyAndFollow)));
            ui.modes.hold(Input::Plain);
        }
        select::Step::Exit => ui.modes.hold(Input::Plain),
        select::Step::Moved | select::Step::Find => {}
    };
    ui.select
        .take(&env.keymap, key, &ui.selection, &ui.find, &host)
}

/// F3 once a match is read: the reader's keys (the query's field has its own layer).
fn take_find(env: &Env, key: &KeyPress) -> bool {
    let ui = &env.ui;
    finder::key(ui.find.mode(), key).is_some_and(|taken| ui.find.take(taken))
}

/// `/copy`: the mode's keys while it is on (`handle_copy_mode_key`).
fn take_copy(env: &Env, key: &KeyPress) -> bool {
    let ui = &env.ui;
    let Some(step) = ui.copy.key(key) else {
        return false;
    };
    match step {
        copy::Step::Moved => {}
        copy::Step::Copy => {
            // the target is what the area selects: `copying` keeps its own source for the copy
            ui.copy.copying();
            env.out(AnyIntent::new(SelectionIntent(SelectionKey::CopyAndFollow)));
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
