//! The two retained chats share the workspace. The model's active thread
//! owns input while the other pane keeps its transcript and draft mounted.

use std::rc::Rc;
use std::sync::Arc;

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::keymap::actions::{
    GLOBAL_CLOSE_SIDEBAR_TAB, GLOBAL_EQUALIZE_PANE_WIDTHS, GLOBAL_FOCUS_MAIN_COMPOSER,
    GLOBAL_FOCUS_PANE_LEFT, GLOBAL_FOCUS_PANE_RIGHT, GLOBAL_FOCUS_SIDEBAR_CONTENT,
    GLOBAL_FOCUS_SIDEBAR_TABS, GLOBAL_HIDE_PANE, GLOBAL_MAXIMIZE_PANE_WIDTH,
    GLOBAL_MINIMIZE_PANE_WIDTH, GLOBAL_MOVE_DIVIDER_LEFT, GLOBAL_MOVE_DIVIDER_RIGHT,
    GLOBAL_RESIZE_PANES, GLOBAL_SIDEBAR_DOWN, GLOBAL_SIDEBAR_UP, GLOBAL_TOGGLE_PANE_ZOOM,
};
use codex_tui_core::keymap::{ActionId, Keymap};
use codex_tui_core::threads::{ThreadModel, UserMessage};
use rtwk::binding::InputListener;
use rtwk::controls::Button;
use rtwk::focus::{
    Actions, AnyIntent, CallbackAction, Focus, FocusNode, FocusScope, Intent, KeyCombo, KeyPress,
    Shortcuts,
};
use rtwk::foundation::Listening;
use rtwk::gestures::{AbsorbPointer, Listener, MouseTracker, PointerEvent};
use rtwk::input::InputEvent;
use rtwk::layout::{
    BorderType, BoxWidget, Column, CrossAxisAlignment, Expanded, MainAxisSize, Offstage,
    Positioned, Row, SizedBox, SplitController, SplitPane, SplitView, Stack, StackFit,
};
use rtwk::overlay::{Dialog, DialogHandle, DialogOptions, close_dialog, show_dialog};
use rtwk::prelude::HitTestBehavior;
use rtwk::provider::{Provider, read, select};
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{
    AnyWidget, Cx, GlobalKey, Handler, Key, LayoutBuilder, Rebuild, Sender, State, StatefulWidget,
    StatelessWidget, Str, impl_widget,
};

use crate::app::{UiApp, view::Hs};
use crate::features;
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::thread_scope::thread_scope;

use super::action_table::when;
use super::intents::WorkspaceIntent;
use super::side_tabs::{self, record_first_prompt, tab_name};

mod chooser;
use super::{Presentation, session_page::SessionPage};
pub(crate) use features::DocumentOpen as Open;

const SPLIT_AT: i32 = 100;
const PARENT_MIN: i32 = 63;
const CHILD_MIN: i32 = 36;

macro_rules! dock_intents {
    ($($vis:vis struct $name:ident $(($($fvis:vis $field:ty),*))?;)*) => {
        $(
            #[derive(Clone, Debug, PartialEq)]
            $vis struct $name $(($($fvis $field),*))?;
            impl Intent for $name {}
        )*
    };
}

dock_intents! {
    struct ResizeStepIntent(i32);
    struct FinishResizeIntent;
    struct ConsumeResizeKeyIntent;
    pub(super) struct StepTabIntent(pub(super) i32);
    pub(super) struct ActivateTabIntent;
    pub(super) struct DismissChooserIntent;
    pub(super) struct HideFromChooserIntent;
    pub(super) struct ConsumeChooserKeyIntent;
    struct ConfirmSwitchFocusIntent;
    struct ConfirmCancelIntent;
}

#[derive(Clone)]
pub(super) struct Pane {
    pub(super) model: Rc<ThreadModel>,
    pub(super) ui: Rc<ThreadUi>,
    temporary: bool,
}

impl PartialEq for Pane {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.model, &other.model)
            && Rc::ptr_eq(&self.ui, &other.ui)
            && self.temporary == other.temporary
    }
}

#[derive(Clone)]
struct ThreadRef(Rc<ThreadModel>);

impl PartialEq for ThreadRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
struct DockModels {
    parent: Pane,
    child: Option<Pane>,
    open: Rc<[Pane]>,
}

impl DockModels {
    fn thread_ref(&self, id: &ThreadId) -> Option<ThreadRef> {
        if self.parent.model.id() == id {
            return Some(ThreadRef(self.parent.model.clone()));
        }
        if let Some(child) = &self.child
            && child.model.id() == id
        {
            return Some(ThreadRef(child.model.clone()));
        }
        self.open
            .iter()
            .find(|pane| pane.model.id() == id)
            .map(|pane| ThreadRef(pane.model.clone()))
    }

    fn open_child(&self, id: &ThreadId) -> Option<&Pane> {
        self.open.iter().find(|pane| pane.model.id() == id)
    }

    fn name(&self, id: &ThreadId, saved: Option<&features::SavedChats>) -> Option<Str> {
        self.open_child(id)
            .and_then(|pane| tab_name(&pane.model, &pane.ui))
            .or_else(|| saved_name(saved, id))
    }
}

fn saved_name(saved: Option<&features::SavedChats>, id: &ThreadId) -> Option<Str> {
    match saved {
        Some(features::SavedChats::Ready(rows)) => rows
            .iter()
            .find(|row| &row.id == id)
            .and_then(|row| row.name.as_deref().or_else(|| row.preview.lines().next()))
            .filter(|name| !name.trim().is_empty())
            .map(Str::copy),
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct TabPanes {
    open: Rc<[Pane]>,
    fingerprints: Vec<(ThreadId, Option<Str>)>,
}

impl TabPanes {
    fn from_models(models: &DockModels) -> Self {
        let fingerprints = models
            .open
            .iter()
            .map(|pane| (pane.model.id().clone(), tab_name(&pane.model, &pane.ui)))
            .collect();
        Self {
            open: models.open.clone(),
            fingerprints,
        }
    }

    fn open_name(&self, id: &ThreadId) -> Option<Str> {
        self.fingerprints
            .iter()
            .find(|(tid, _)| tid == id)
            .and_then(|(_, name)| name.clone())
    }
}

impl PartialEq for TabPanes {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprints == other.fingerprints
            && self.open.len() == other.open.len()
            && self
                .open
                .iter()
                .zip(other.open.iter())
                .all(|(a, b)| Rc::ptr_eq(&a.ui, &b.ui) && a.temporary == b.temporary)
    }
}

struct PaneModelScope {
    id: ThreadId,
    child: AnyWidget,
}

impl StatelessWidget for PaneModelScope {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let id = self.id.clone();
        let model = select::<DockModels, Option<ThreadRef>, _>(cx, move |m| m.thread_ref(&id));
        match model {
            Some(model) => Provider::value_shared(model.0)
                .child(self.child.clone())
                .into(),
            None => self.child.clone(),
        }
    }
}

impl_widget!(stateless PaneModelScope);

#[derive(Clone)]
pub(super) struct PaneRef {
    pub(super) id: ThreadId,
    pub(super) ui: Rc<ThreadUi>,
    temporary: bool,
    pub(super) has_turn_history: bool,
}

impl PartialEq for PaneRef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && Rc::ptr_eq(&self.ui, &other.ui)
            && self.temporary == other.temporary
            && self.has_turn_history == other.has_turn_history
    }
}

pub(super) fn composer_node(ui: &ThreadUi) -> FocusNode {
    ui.composer.node.clone()
}

#[derive(Clone, PartialEq)]
pub(super) struct DockSpec {
    pub(super) parent: PaneRef,
    pub(super) child: Option<PaneRef>,
    pub(super) children: Rc<[ThreadId]>,
    open_ids: Rc<[ThreadId]>,
    active: ThreadId,
    pub(super) saved: Option<features::SavedChats>,
    pub(super) cwd: Rc<str>,
}

impl DockSpec {
    fn on_child(&self) -> bool {
        self.child
            .as_ref()
            .is_some_and(|child| child.id == self.active)
    }

    fn active_pane(&self) -> &PaneRef {
        self.child
            .as_ref()
            .filter(|pane| pane.id == self.active)
            .unwrap_or(&self.parent)
    }

    fn has_open_child(&self, id: &ThreadId) -> bool {
        self.open_ids.contains(id)
    }

    fn has_saved(&self, id: &ThreadId) -> bool {
        matches!(&self.saved, Some(features::SavedChats::Ready(rows)) if rows.iter().any(|row| &row.id == id))
    }

    pub(super) fn name(&self, tabs: &TabPanes, id: &ThreadId) -> Option<Str> {
        tabs.open_name(id)
            .or_else(|| saved_name(self.saved.as_ref(), id))
    }
}

pub(super) struct Dock {
    spec: DockSpec,
    models: Rc<DockModels>,
}

impl Dock {
    pub(super) fn of(app: &UiApp) -> Option<Self> {
        let settings = app.core.tui();
        if !settings.transcript_owned || !settings.workspace_enabled {
            return None;
        }
        let active = app.core.session().active.as_ref()?;
        let side = &app.core.features().side;
        let (parent, child) = if let Some(link) = side.link(active) {
            (&link.parent, Some(active))
        } else {
            (active, side.side_of(active))
        };
        let pane = |id: &ThreadId| {
            let model = app.core.thread(id)?.clone();
            let ui = app.ui.thread_ui.get(Some(id));
            let temporary = features::side_is_temporary(app.core.features(), id);
            Some(Pane {
                model,
                ui,
                temporary,
            })
        };
        let pane_ref = |p: &Pane| PaneRef {
            id: p.model.id().clone(),
            ui: p.ui.clone(),
            temporary: p.temporary,
            has_turn_history: p.model.has_turn_history(),
        };
        let parent_pane = pane(parent)?;
        let child_pane = child.and_then(pane);
        let children = side.children_of(parent);
        let open: Rc<[Pane]> = children.iter().filter_map(pane).collect();
        let open_ids: Rc<[ThreadId]> = open.iter().map(|p| p.model.id().clone()).collect();
        let cwd = Rc::from(
            parent_pane
                .model
                .screen_slots()
                .chat
                .cwd
                .as_deref()
                .unwrap_or("."),
        );
        let spec = DockSpec {
            parent: pane_ref(&parent_pane),
            child: child_pane.as_ref().map(pane_ref),
            children: Rc::from(children),
            open_ids,
            active: active.clone(),
            saved: side.saved(parent).cloned(),
            cwd,
        };
        let models = Rc::new(DockModels {
            parent: parent_pane,
            child: child_pane,
            open,
        });
        Some(Self { spec, models })
    }

    pub(super) fn keyed(self) -> AnyWidget {
        let parent = self.spec.parent.id.clone();
        let models = self.models;
        let dock = self.spec;
        thread_scope(
            &parent,
            Provider::value_shared(models).child(LayoutBuilder::new(move |_, room| {
                DockFrame {
                    dock: dock.clone(),
                    width: room.max_width,
                }
                .into()
            })),
        )
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct DockFrame {
    dock: DockSpec,
    width: i32,
}

fn initial_fractions(preferred_width: Option<u8>) -> [f64; 2] {
    match preferred_width {
        Some(percent) => {
            let side = f64::from(percent.clamp(1, 99));
            [100.0 - side, side]
        }
        None => [2.0, 1.0],
    }
}

pub(super) struct DockState {
    split: SplitController,
    split_initialized: bool,
    split_listener: Option<Listening>,
    known_fractions: Vec<f64>,
    tabs_focus: FocusNode,
    chooser: Option<Rc<chooser::ChooserControls>>,
    parent_key: GlobalKey,
    child_key: GlobalKey,
    hidden: bool,
    zoom: Option<ThreadId>,
    resize: Option<Resize>,
    resize_focus: FocusNode,
    close_pending: Option<PendingClose>,
    docs: Vec<features::DocumentTab>,
    viewed_doc: Option<u64>,
    doc_next: u64,
    resized: Option<Sender<i32>>,
}

#[derive(Clone, Copy)]
enum Resize {
    Keyboard(i32),
    Pointer(i32),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Msg {
    FocusParent,
    FocusChild,
    FocusSidebarContent,
    Hide,
    Zoom,
    FocusTabs,
    DismissChooser,
    Choose(chooser::SideChoice, bool),
    Archive(ThreadId),
    OpenDocument(Arc<Open>),
    SelectDocument(u64),
    CloseDocument(u64),
    /// A link tapped in a Markdown document: opened as one of a transcript is.
    OpenLink(ThreadId, String),
    SelectTab(ThreadId),
    StepTab(i32),
    StepFocusedTab(i32),
    CloseSelected,
    CloseTab(ThreadId),
    CloseDecision(Arc<CloseProof>, bool),
    Step(i32),
    Nudge(i32),
    Share(u8),
    Resize,
    FinishResize,
    SplitMoved,
    SplitReleased,
    Ignore,
}

#[derive(Debug, PartialEq)]
pub struct CloseProof {
    thread: ThreadId,
    archive: bool,
    draft: UserMessage,
    shell: bool,
    running: bool,
}

impl CloseProof {
    fn capture(models: &DockModels, thread: ThreadId, archive: bool) -> Option<Self> {
        let pane = models.open_child(&thread)?;
        if pane.ui.composer.burst.in_burst() || (archive && pane.temporary) {
            return None;
        }
        Some(Self {
            thread,
            archive,
            draft: pane.ui.composer.draft.message(&[]),
            shell: pane.ui.composer.draft.shell(),
            running: pane.model.task_running(),
        })
    }

    fn losses(&self, models: &DockModels, cx: &mut Cx<'_, DockState>) -> Vec<&'static str> {
        let words = super::strings::of(cx);
        let mut losses = Vec::new();
        if self.running {
            losses.push(words.side_close_turn);
        }
        if self.shell
            || !self.draft.text.is_empty()
            || !self.draft.images.is_empty()
            || !self.draft.remote_images.is_empty()
        {
            losses.push(words.side_close_draft);
        }
        if models
            .open_child(&self.thread)
            .is_some_and(|pane| pane.temporary)
        {
            losses.push(words.side_close_history);
        }
        if self.archive {
            losses.push(words.side_archive_history);
        }
        losses
    }

    fn is_current(&self, models: &DockModels) -> bool {
        Self::capture(models, self.thread.clone(), self.archive).is_some_and(|current| {
            self.draft == current.draft
                && self.shell == current.shell
                && (self.running || !current.running)
        })
    }

    fn commit(&self, dock: &DockSpec, cx: &mut Cx<'_, DockState>) {
        let parent = dock.parent.id.clone();
        if self.archive {
            features::archive_side(cx, parent, self.thread.clone());
        } else {
            features::close_side(cx, parent, self.thread.clone());
        }
    }
}

struct PendingClose {
    proof: Arc<CloseProof>,
    dialog: DialogHandle<()>,
}

const ACTIONS: &[(ActionId, Msg)] = &[
    (GLOBAL_FOCUS_MAIN_COMPOSER, Msg::FocusParent),
    (GLOBAL_FOCUS_PANE_LEFT, Msg::FocusParent),
    (GLOBAL_FOCUS_SIDEBAR_CONTENT, Msg::FocusSidebarContent),
    (GLOBAL_FOCUS_SIDEBAR_TABS, Msg::FocusTabs),
    (GLOBAL_SIDEBAR_UP, Msg::StepFocusedTab(-1)),
    (GLOBAL_SIDEBAR_DOWN, Msg::StepFocusedTab(1)),
    (GLOBAL_FOCUS_PANE_RIGHT, Msg::FocusChild),
    (GLOBAL_HIDE_PANE, Msg::Hide),
    (GLOBAL_TOGGLE_PANE_ZOOM, Msg::Zoom),
    (GLOBAL_CLOSE_SIDEBAR_TAB, Msg::CloseSelected),
    (GLOBAL_MOVE_DIVIDER_LEFT, Msg::Nudge(-1)),
    (GLOBAL_MOVE_DIVIDER_RIGHT, Msg::Nudge(1)),
    (GLOBAL_MINIMIZE_PANE_WIDTH, Msg::Share(0)),
    (GLOBAL_MAXIMIZE_PANE_WIDTH, Msg::Share(100)),
    (GLOBAL_EQUALIZE_PANE_WIDTHS, Msg::Share(50)),
    (GLOBAL_RESIZE_PANES, Msg::Resize),
];

/// Leave workspace prefixes to the native ancestor Shortcuts.
pub(super) fn claims_key(keymap: &Keymap, key: &KeyPress) -> bool {
    ACTIONS.iter().any(|&(action, _)| {
        crate::keymap::pressed(keymap, action, key)
            || crate::keymap::chords_of(keymap, action)
                .iter()
                .any(|(prefix, _)| prefix.accepts_press(key))
    })
}

pub(super) fn single(keymap: &Keymap, key: &KeyPress) -> Option<Msg> {
    ACTIONS
        .iter()
        .find_map(|(id, msg)| crate::keymap::pressed(keymap, *id, key).then(|| msg.clone()))
}

pub(super) fn chords(keymap: &Keymap) -> Vec<(KeyCombo, KeyCombo, Msg)> {
    ACTIONS
        .iter()
        .flat_map(|(id, msg)| {
            crate::keymap::chords_of(keymap, *id)
                .into_iter()
                .map(move |(prefix, completion)| (prefix, completion, msg.clone()))
        })
        .collect()
}

#[derive(Clone, PartialEq)]
struct Commands {
    send: Handler<Msg>,
    tabs_focus: FocusNode,
    side_surface_open: bool,
    archivable_child: Option<ThreadId>,
}

pub(super) fn take<S>(cx: &mut Cx<'_, S>, message: Msg) {
    if let Some(commands) = Provider::<Commands>::maybe_of(cx, false) {
        cx.emit(&commands.send, message);
    }
}

/// A link of a transcript names a file: the dock opens it as a document tab when this chat has a
/// dock. False: no dock, and the link goes where links went.
pub(crate) fn open_document<S>(cx: &mut Cx<'_, S>, thread: ThreadId, destination: &str) -> bool {
    let Some(commands) = Provider::<Commands>::maybe_of(cx, false) else {
        return false;
    };
    let Some(open) = Open::link(thread, destination) else {
        return false;
    };
    cx.emit(&commands.send, Msg::OpenDocument(Arc::new(open)));
    true
}

/// A document tab as the dock's content: Esc closes it and a link of its Markdown opens as one of
/// a transcript does. Keyed per tab so `FocusScope::autofocus` hands focus into the tab on mount
/// and tab switch without a dummy focus widget.
fn document<S: State<Msg = Msg>>(
    cx: &mut Cx<'_, S>,
    tab: &features::DocumentTab,
    cwd: &str,
) -> AnyWidget {
    let view = features::document_view(cx, tab, cwd, Msg::CloseDocument(tab.id), Msg::OpenLink);
    let focus = tab.focus.clone();
    AnyWidget::from(
        FocusScope::new(view)
            .autofocus()
            .on_focus_change(cx.callback(move |_, focused: bool| {
                if focused && !focus.has_focus() {
                    focus.request_focus();
                }
            })),
    )
    .with_key(Key::value(("doc-scope", tab.id)))
}

pub(super) fn interrupt_side<S>(cx: &mut Cx<'_, S>) -> bool {
    let Some(commands) = Provider::<Commands>::maybe_of(cx, false) else {
        return false;
    };
    let Some(child) = &commands.archivable_child else {
        return false;
    };
    cx.emit(&commands.send, Msg::Archive(child.clone()));
    true
}

pub(super) fn tabs_focused<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<Commands>::maybe_of(cx, false)
        .is_some_and(|commands| commands.tabs_focus.has_primary_focus() || commands.side_surface_open)
}

impl StatefulWidget for DockFrame {
    type State = DockState;

    fn create_state(&self) -> DockState {
        DockState {
            split: SplitController::new(),
            split_initialized: false,
            split_listener: None,
            known_fractions: Vec::new(),
            tabs_focus: FocusNode::new(),
            chooser: None,
            parent_key: GlobalKey::new(),
            child_key: GlobalKey::new(),
            hidden: false,
            zoom: None,
            resize: None,
            resize_focus: FocusNode::new(),
            close_pending: None,
            docs: Vec::new(),
            viewed_doc: None,
            doc_next: 0,
            resized: None,
        }
    }
}

impl_widget!(stateful eq DockFrame);

impl DockState {
    fn sync_first_prompts(cx: &mut Cx<'_, Self>) {
        let models = read::<DockModels, _>(cx);
        for pane in models.open.iter() {
            record_first_prompt(&pane.model, &pane.ui);
        }
    }

    fn wide(&self, width: i32) -> bool {
        width >= SPLIT_AT && self.zoom.is_none() && !self.hidden
    }

    fn docked(&self, dock: &DockSpec, width: i32) -> bool {
        self.wide(width)
            && (dock.child.is_some() || self.chooser.is_some() || self.viewed_doc.is_some())
    }

    fn set_viewed_doc(&mut self, next: Option<u64>) {
        if self.viewed_doc != next {
            if let Some(prev) = self.viewed_doc
                && let Some(tab) = self.docs.iter().find(|tab| tab.id == prev)
            {
                tab.park();
            }
            self.viewed_doc = next;
        }
    }

    fn focus(cx: &mut Cx<'_, Self>, pane: &PaneRef, active: &ThreadId) {
        if &pane.id == active {
            composer_node(&pane.ui).request_focus();
            return;
        }
        let hs = read::<Hs, _>(cx);
        cx.emit(&hs.open_thread, pane.id.clone());
    }

    fn open_chooser(&mut self, cx: &mut Cx<'_, Self>, dock: &DockSpec) {
        if let Some(chooser) = &self.chooser {
            chooser.focus.request_focus();
            return;
        }
        self.hidden = false;
        self.zoom = None;
        self.set_viewed_doc(None);
        let chooser =
            Rc::new(chooser::ChooserControls::new(dock.child.as_ref().map(|child| &child.id)));
        if dock.on_child() {
            Self::focus(cx, &dock.parent, &dock.active);
        }
        self.chooser = Some(chooser);
        if dock.parent.has_turn_history {
            features::refresh_saved_side(cx, dock.parent.id.clone());
        }
    }

    fn keyboard_resize(&self) -> bool {
        matches!(self.resize, Some(Resize::Keyboard(_)))
    }

    fn clamped_child_width(width: i32, cells: i32) -> i32 {
        cells.clamp(CHILD_MIN, (width - 1 - PARENT_MIN).max(CHILD_MIN))
    }

    fn set_child_width(&mut self, width: i32, cells: i32) -> i32 {
        let child = Self::clamped_child_width(width, cells);
        self.split
            .set_fractions(&[f64::from(width - 1 - child), f64::from(child)]);
        self.known_fractions = self.split.fractions();
        child
    }

    fn child_width(&self, width: i32) -> i32 {
        // SplitView updates its fractions before its next layout publishes the measured sizes.
        let fractions = self.split.fractions();
        if fractions.len() == 2 && width > 1 {
            let exact = f64::from(width - 1) * fractions[1];
            #[allow(clippy::cast_possible_truncation)]
            let cells = exact.round() as i32;
            Self::clamped_child_width(width, cells)
        } else {
            self.split.sizes().get(1).copied().unwrap_or(CHILD_MIN)
        }
    }

    fn save_width(&self, width: i32, before: i32, cells: i32, cx: &mut Cx<'_, Self>) {
        if before != cells && width > 0 {
            let percent = ((cells * 100 + width / 2) / width).clamp(1, 99);
            let percent = u8::try_from(percent).unwrap_or(99);
            features::save_sidebar_width(cx, percent);
        }
    }

    fn on_split_moved(&mut self, cx: &mut Cx<'_, Self>) -> Rebuild {
        let current = self.split.fractions();
        if current == self.known_fractions {
            return Rebuild::No;
        }
        let prev = std::mem::replace(&mut self.known_fractions, current);
        if self.resize.is_none()
            && let [left, right] = self.split.sizes().as_slice()
        {
            let width = left + right + 1;
            let before = if prev.len() == 2 && width > 1 {
                #[allow(clippy::cast_possible_truncation)]
                let cells = (f64::from(width - 1) * prev[1]).round() as i32;
                Self::clamped_child_width(width, cells)
            } else {
                *right
            };
            self.resize = Some(Resize::Pointer(before));
            if let Some(tracker) = MouseTracker::of(cx) {
                tracker.when_released(cx.send(Msg::SplitReleased));
            }
        }
        Rebuild::No
    }

    fn on_resized(&mut self, width: i32, dock: &DockSpec, cx: &mut Cx<'_, Self>) -> Rebuild {
        let mut changed = false;
        if let Some(Resize::Keyboard(_)) = self.resize.take() {
            Self::focus(cx, dock.active_pane(), &dock.active);
            changed = true;
        }
        if width < SPLIT_AT && self.chooser.take().is_some() {
            Self::focus(cx, dock.active_pane(), &dock.active);
            changed = true;
        }
        if changed { Rebuild::Yes } else { Rebuild::No }
    }

    fn pane(
        &self,
        dock: &DockSpec,
        cx: &mut Cx<'_, Self>,
        pane: &PaneRef,
        key: &GlobalKey,
        focused: bool,
        activate: Msg,
    ) -> AnyWidget {
        let resizing = self.keyboard_resize() && ((activate == Msg::FocusChild) == dock.on_child());
        let chat = SessionPage {
            ui: pane.ui.clone(),
            presentation: if focused {
                Presentation::Focused
            } else {
                Presentation::Passive
            },
        }
        .scoped();
        let controls = Commands {
            send: cx.map(|msg: Msg| msg),
            tabs_focus: self.tabs_focus.clone(),
            side_surface_open: self.chooser.is_some() || self.viewed_doc.is_some(),
            archivable_child: (activate == Msg::FocusChild && !pane.temporary)
                .then(|| pane.id.clone()),
        };
        let chat = PaneModelScope {
            id: pane.id.clone(),
            child: Provider::value(controls).child(chat).into(),
        };
        let hint: AnyWidget = if resizing {
            let label = crate::oracle_strings::commands::SIDE_PANE_RESIZE_H_L_SHIFT_10_COLS;
            Positioned::new(BoxWidget::new().child(Text::line(format!("  {label}"))))
                .left(0)
                .right(0)
                .bottom(0)
                .into()
        } else {
            SizedBox::shrink().into()
        };
        let body = Stack::new().fit(StackFit::Expand).child(chat).child(hint);
        let scope = FocusScope::new(body)
            .descendants_are_focusable(focused)
            .can_request_focus(focused);
        AnyWidget::from(
            Listener::new()
                .behavior(HitTestBehavior::Translucent)
                .on_pointer_down(cx.map(move |event: PointerEvent| {
                    if !focused && event.button == 0 {
                        activate.clone()
                    } else {
                        Msg::Ignore
                    }
                }))
                .child(scope),
        )
        .with_key(key.key())
    }

    fn workspace_actions(&self, cx: &mut Cx<'_, Self>, child: AnyWidget) -> AnyWidget {
        let resize = self.keyboard_resize();
        let chooser_open = self.chooser.is_some();
        let tabs_focus = self.tabs_focus.clone();
        let tabs_focus_activate = self.tabs_focus.clone();
        Actions::new(child)
            .action(CallbackAction::new(cx.map(|i: WorkspaceIntent| i.0)))
            .action(
                CallbackAction::new(cx.map(|i: ResizeStepIntent| Msg::Step(i.0))).enabled(resize),
            )
            .action(
                CallbackAction::new(cx.map(|_: FinishResizeIntent| Msg::FinishResize))
                    .enabled(resize),
            )
            .action(
                CallbackAction::new(cx.map(|_: ConsumeResizeKeyIntent| Msg::Ignore))
                    .enabled(resize),
            )
            .action(when(
                CallbackAction::new(cx.map(|i: StepTabIntent| Msg::StepTab(i.0))),
                move || tabs_focus.has_primary_focus(),
            ))
            .action(when(
                CallbackAction::new(cx.map(|_: ActivateTabIntent| Msg::FocusChild)),
                move || tabs_focus_activate.has_primary_focus(),
            ))
            .action(
                CallbackAction::new(cx.map(|_: DismissChooserIntent| Msg::DismissChooser))
                    .enabled(chooser_open),
            )
            .action(
                CallbackAction::new(cx.map(|_: HideFromChooserIntent| Msg::Hide))
                    .enabled(chooser_open),
            )
            .action(
                CallbackAction::new(cx.map(|_: ConsumeChooserKeyIntent| Msg::Ignore))
                    .enabled(chooser_open),
            )
            .into()
    }
}

impl State for DockState {
    type Widget = DockFrame;
    type Msg = Msg;

    fn init_state(&mut self, _: &DockFrame, cx: &mut Cx<'_, Self>) {
        self.split_listener = Some(Listening::new(
            cx,
            self.split.listenable(),
            Msg::SplitMoved,
        ));
        self.resized = Some(cx.channel_with(|this: &mut Self, w: &DockFrame, width: i32, cx| {
            this.on_resized(width, &w.dock, cx)
        }));
    }

    fn did_change_dependencies(&mut self, _: &DockFrame, cx: &mut Cx<'_, Self>) {
        Self::sync_first_prompts(cx);
        if !self.split_initialized {
            self.split_initialized = true;
            let preferred = read::<TuiSettings, _>(cx).sidebar_width_percent;
            self.split.set_fractions(&initial_fractions(preferred));
            self.known_fractions = self.split.fractions();
        }
    }

    fn did_update_widget(&mut self, old: &DockFrame, w: &DockFrame, cx: &mut Cx<'_, Self>) {
        if old.dock.open_ids != w.dock.open_ids {
            Self::sync_first_prompts(cx);
        }
        if old.dock.active != w.dock.active && w.dock.on_child() {
            self.hidden = false;
        }
        if old.dock.active != w.dock.active {
            self.zoom = match (&self.zoom, old.dock.on_child(), w.dock.on_child()) {
                (Some(_), true, true) => Some(w.dock.active.clone()),
                _ => None,
            };
        }
        if old.dock.active != w.dock.active && w.dock.on_child() && self.chooser.take().is_some() {
            composer_node(&w.dock.active_pane().ui).request_focus();
        }
        if self.chooser.is_some()
            && !old.dock.parent.has_turn_history
            && w.dock.parent.has_turn_history
        {
            features::refresh_saved_side(cx, w.dock.parent.id.clone());
        }
        // Only removal of the conversation displayed in the dock hides that dock. A
        // completed archive for a previous child leaves any newly selected pane alone.
        if !self.hidden
            && self.chooser.is_none()
            && !w.dock.on_child()
            && let Some(child) = &old.dock.child
            && !w.dock.has_open_child(&child.id)
            && read::<FeatureStates, _>(cx)
                .side
                .is_archived(&child.id)
        {
            self.hidden = true;
        }
        let missing = self
            .close_pending
            .as_ref()
            .is_some_and(|pending| !w.dock.has_open_child(&pending.proof.thread));
        if missing && let Some(pending) = self.close_pending.take() {
            pending.dialog.close(None);
        }
    }

    fn dispose(&mut self) {
        if let Some(pending) = self.close_pending.take() {
            pending.dialog.close(None);
        }
        if let Some(listening) = self.split_listener.take() {
            listening.cancel();
        }
        for doc in self.docs.drain(..) {
            doc.dispose();
        }
        self.split.dispose();
        self.tabs_focus.dispose();
        self.resize_focus.dispose();
    }

    fn update(&mut self, msg: Msg, w: &DockFrame, cx: &mut Cx<'_, Self>) -> Rebuild {
        let width = w.width;
        let dock = &w.dock;
        match msg {
            Msg::SplitMoved => {
                if let Some(listening) = &self.split_listener {
                    listening.handled();
                }
                return self.on_split_moved(cx);
            }
            Msg::SplitReleased => {
                if let Some(Resize::Pointer(before)) = self.resize.take()
                    && let [left, right] = self.split.sizes().as_slice()
                {
                    let width = left + right + 1;
                    if self.wide(width) {
                        let after = self.child_width(width);
                        self.save_width(width, before, after, cx);
                    }
                }
                return Rebuild::No;
            }
            _ => {}
        }
        let msg = match msg {
            Msg::CloseSelected if dock.on_child() => Msg::CloseTab(dock.active.clone()),
            Msg::StepFocusedTab(step)
                if dock.on_child() || self.tabs_focus.has_primary_focus() =>
            {
                Msg::StepTab(step)
            }
            other => other,
        };
        match msg {
            Msg::OpenDocument(open) => {
                self.hidden = false;
                self.zoom = None;
                self.chooser = None;
                let at = self.docs.iter().position(|tab| {
                    tab.source.thread == open.thread && tab.source.path == open.file.path
                });
                let tab = if let Some(at) = at {
                    // A file whose read failed is read again from the start (the oracle drops the
                    // failed document and opens it anew).
                    if features::document_failed(cx, &self.docs[at].source) {
                        self.doc_next += 1;
                        self.docs[at].read_again(self.doc_next);
                    }
                    let tab = &mut self.docs[at];
                    tab.open(open.file.location);
                    tab.clone()
                } else {
                    self.doc_next += 1;
                    let tab = features::DocumentTab::new(self.doc_next, &open);
                    self.docs.push(tab.clone());
                    tab
                };
                self.set_viewed_doc(Some(tab.id));
                tab.focus.request_focus();
            }
            Msg::SelectDocument(id) if self.docs.iter().any(|tab| tab.id == id) => {
                self.hidden = false;
                self.chooser = None;
                self.set_viewed_doc(Some(id));
                if let Some(tab) = self.docs.iter().find(|tab| tab.id == id) {
                    tab.settled.set(false);
                    tab.focus.request_focus();
                }
            }
            Msg::OpenLink(thread, url) => {
                if let Some(open) = Open::link(thread.clone(), &url) {
                    return self.update(Msg::OpenDocument(Arc::new(open)), w, cx);
                }
                features::open_transcript_link(cx, thread, url);
                return Rebuild::No;
            }
            Msg::CloseDocument(id) => {
                let Some(at) = self.docs.iter().position(|tab| tab.id == id) else {
                    return Rebuild::No;
                };
                self.docs.remove(at).dispose();
                if self.viewed_doc == Some(id) {
                    self.viewed_doc = None;
                    Self::focus(cx, dock.active_pane(), &dock.active);
                }
            }
            Msg::FocusParent => {
                self.chooser = None;
                self.set_viewed_doc(None);
                Self::focus(cx, &dock.parent, &dock.active);
            }
            Msg::FocusChild => {
                if let Some(child) = &dock.child {
                    self.chooser = None;
                    self.set_viewed_doc(None);
                    self.hidden = false;
                    Self::focus(cx, child, &dock.active);
                }
            }
            Msg::FocusSidebarContent if dock.on_child() || self.chooser.is_some() => {
                self.hidden = true;
                self.chooser = None;
                self.set_viewed_doc(None);
                Self::focus(cx, &dock.parent, &dock.active);
            }
            Msg::FocusSidebarContent if dock.child.is_some() => {
                self.hidden = false;
                self.set_viewed_doc(None);
                Self::focus(cx, dock.child.as_ref().unwrap_or(&dock.parent), &dock.active);
            }
            Msg::FocusSidebarContent | Msg::FocusTabs if width >= SPLIT_AT => {
                self.open_chooser(cx, dock);
            }
            Msg::DismissChooser if self.chooser.is_some() => {
                self.chooser = None;
                Self::focus(cx, dock.child.as_ref().unwrap_or(&dock.parent), &dock.active);
            }
            Msg::Choose(chooser::SideChoice::Files, _) => return Rebuild::No,
            Msg::Choose(_, true) if cx.key_repeat().is_repeat() => return Rebuild::No,
            Msg::Choose(chooser::SideChoice::File(file), _) if self.chooser.is_some() => {
                // The chooser opens the file itself: the coordinates a link carried stay with it.
                let mut file = *file;
                file.location = None;
                let open = Open::new(dock.parent.id.clone(), file);
                return self.update(Msg::OpenDocument(Arc::new(open)), w, cx);
            }
            Msg::Choose(choice, _)
                if self.chooser.is_some() && !dock.on_child() && dock.parent.has_turn_history =>
            {
                let parent = dock.parent.id.clone();
                match choice {
                    chooser::SideChoice::Create => features::create_side(cx, parent),
                    chooser::SideChoice::Open(child) if dock.has_open_child(&child) => {
                        features::select_side(cx, parent, child);
                    }
                    chooser::SideChoice::Open(child) if dock.has_saved(&child) => {
                        features::open_saved_side(cx, parent, child);
                    }
                    chooser::SideChoice::Retry => features::refresh_saved_side(cx, parent),
                    chooser::SideChoice::Open(_)
                    | chooser::SideChoice::File(_)
                    | chooser::SideChoice::Files => {
                        return Rebuild::No;
                    }
                }
            }
            Msg::SelectTab(child) if dock.has_open_child(&child) => {
                self.hidden = false;
                self.set_viewed_doc(None);
                if child != dock.active {
                    features::select_side(cx, dock.parent.id.clone(), child);
                } else {
                    Self::focus(cx, dock.active_pane(), &dock.active);
                }
            }
            Msg::StepTab(step) => {
                let Some(index) = dock
                    .child
                    .as_ref()
                    .and_then(|child| dock.children.iter().position(|id| id == &child.id))
                else {
                    return Rebuild::No;
                };
                let count = dock.children.len();
                let next = if step < 0 {
                    (index + count - 1) % count
                } else {
                    (index + 1) % count
                };
                if next != index {
                    features::select_side(
                        cx,
                        dock.parent.id.clone(),
                        dock.children[next].clone(),
                    );
                }
            }
            Msg::Hide if dock.on_child() || self.chooser.is_some() => {
                self.hidden = true;
                self.chooser = None;
                self.set_viewed_doc(None);
                Self::focus(cx, &dock.parent, &dock.active);
            }
            Msg::Zoom if !self.hidden && width >= SPLIT_AT => {
                self.zoom = self.zoom.is_none().then(|| dock.active.clone());
            }
            Msg::CloseTab(_) | Msg::Archive(_) if self.close_pending.is_none() => {
                let (target, archive) = match msg {
                    Msg::CloseTab(target) => (target, false),
                    Msg::Archive(target) => (target, true),
                    _ => unreachable!(),
                };
                let models = read::<DockModels, _>(cx);
                let Some(proof) = CloseProof::capture(&models, target, archive) else {
                    return Rebuild::No;
                };
                let losses = proof.losses(&models, cx);
                if losses.is_empty() {
                    proof.commit(dock, cx);
                    return Rebuild::No;
                }
                let proof = Arc::new(proof);
                let dialog = ConfirmClose {
                    name: models.name(&proof.thread, dock.saved.as_ref()),
                    losses,
                    archive,
                    on_decision: {
                        let proof = proof.clone();
                        cx.map(move |accepted| Msg::CloseDecision(proof.clone(), accepted))
                    },
                };
                // `show_dialog::<bool, _>` only yields its result via `Future`, which requires
                // `Cx::spawn` (disallowed by R1 / `clippy.toml` outside `services`), so the modal
                // reports its decision through `on_decision`.
                let result =
                    show_dialog(cx, move |_| dialog.clone().into(), DialogOptions::default());
                self.close_pending = Some(PendingClose {
                    proof,
                    dialog: result.handle(),
                });
            }
            Msg::CloseDecision(proof, accepted)
                if self
                    .close_pending
                    .as_ref()
                    .is_some_and(|pending| Arc::ptr_eq(&pending.proof, &proof)) =>
            {
                self.close_pending = None;
                // A rejected send can bring input back while the dialog owns the keys.
                let models = read::<DockModels, _>(cx);
                if accepted && proof.is_current(&models) {
                    proof.commit(dock, cx);
                }
            }
            Msg::Step(delta) if self.keyboard_resize() => {
                self.set_child_width(width, self.child_width(width) - delta);
            }
            Msg::Nudge(direction) if self.docked(dock, width) && dock.on_child() => {
                let step = (width.saturating_mul(2).saturating_add(50) / 100).max(1);
                let before = self.child_width(width);
                let after = self.set_child_width(width, before - direction * step);
                self.save_width(width, before, after, cx);
            }
            Msg::Share(percent) if self.docked(dock, width) => {
                let side = if dock.on_child() {
                    percent
                } else {
                    100 - percent
                };
                let before = self.child_width(width);
                let after = self.set_child_width(width, ((width - 1) * i32::from(side) + 99) / 100);
                self.save_width(width, before, after, cx);
            }
            Msg::Resize if self.docked(dock, width) && self.resize.is_none() => {
                self.resize = Some(Resize::Keyboard(self.child_width(width)));
                self.resize_focus.request_focus();
            }
            Msg::FinishResize if self.keyboard_resize() => {
                if let Some(Resize::Keyboard(before)) = self.resize.take() {
                    let after = self.child_width(width);
                    self.save_width(width, before, after, cx);
                }
                composer_node(&dock.active_pane().ui).request_focus();
            }
            _ => return Rebuild::No,
        }
        Rebuild::Yes
    }

    fn build(&self, w: &DockFrame, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let dock = &w.dock;
        let tabs = select::<DockModels, TabPanes, _>(cx, TabPanes::from_models);
        let wide = w.width >= SPLIT_AT
            && self.zoom.is_none()
            && !self.hidden
            && (dock.child.is_some() || self.chooser.is_some() || self.viewed_doc.is_some());
        let on_child = dock.on_child();
        let resize = self.keyboard_resize();
        let parent = self.pane(
            dock,
            cx,
            &dock.parent,
            &self.parent_key,
            !on_child,
            Msg::FocusParent,
        );
        let viewing = self
            .viewed_doc
            .and_then(|id| self.docs.iter().find(|tab| tab.id == id))
            .cloned();
        let child = dock.child.as_ref().map(|child| {
            self.pane(
                dock,
                cx,
                child,
                &self.child_key,
                on_child && self.chooser.is_none() && viewing.is_none(),
                Msg::FocusChild,
            )
        });
        let shown: AnyWidget = if wide {
            let docs: Vec<(u64, Str)> = self
                .docs
                .iter()
                .map(|tab| (tab.id, tab.name.clone()))
                .collect();
            let strip = side_tabs::view(
                cx,
                &self.tabs_focus,
                dock.child
                    .as_ref()
                    .map(|child| &child.id)
                    .filter(|_| viewing.is_none()),
                &tabs.open,
                &docs,
                viewing.as_ref().map(|tab| tab.id),
            );
            let content: AnyWidget = match (&self.chooser, child) {
                (_, child) if viewing.is_some() => {
                    let shown = viewing.as_ref().map_or_else(
                        || SizedBox::shrink().into(),
                        |tab| document(cx, tab, &dock.cwd),
                    );
                    match child {
                        Some(child) => Stack::new()
                            .fit(StackFit::Expand)
                            .child(Offstage::new(true, child))
                            .child(shown)
                            .into(),
                        None => shown,
                    }
                }
                (Some(chooser), Some(child)) => {
                    let cwd = dock.cwd.clone();
                    let files = select::<DockModels, Rc<[features::DocumentFile]>, _>(cx, move |m| {
                        Rc::from(features::document_files(&m.parent.model, &cwd))
                    });
                    Stack::new()
                        .fit(StackFit::Expand)
                        .child(Offstage::new(true, child))
                        .child(chooser.view(dock, &tabs, &files, cx))
                        .into()
                }
                (Some(chooser), None) => {
                    let cwd = dock.cwd.clone();
                    let files = select::<DockModels, Rc<[features::DocumentFile]>, _>(cx, move |m| {
                        Rc::from(features::document_files(&m.parent.model, &cwd))
                    });
                    chooser.view(dock, &tabs, &files, cx)
                }
                (None, Some(child)) => child,
                (None, None) => SizedBox::shrink().into(),
            };
            let child = Column::new().child(strip).child(Expanded::new(1, content));
            let mut split = SplitView::new([
                SplitPane::new(parent).min_size(PARENT_MIN),
                SplitPane::new(child).min_size(CHILD_MIN),
            ])
            .controller(&self.split);
            if self.close_pending.is_some() {
                // Keep the gutter but clear its line under the modal's text.
                split = split.kind(BorderType::None);
            }
            split.into()
        } else if let Some(tab) = viewing.as_ref() {
            let mut stack = Stack::new()
                .fit(StackFit::Expand)
                .child(Offstage::new(true, parent));
            if let Some(child) = child {
                stack = stack.child(Offstage::new(true, child));
            }
            stack.child(document(cx, tab, &dock.cwd)).into()
        } else if let Some(child) = child {
            Stack::new()
                .fit(StackFit::Expand)
                .child(Offstage::new(on_child, parent))
                .child(Offstage::new(!on_child, child))
                .into()
        } else {
            parent
        };
        // Every open tab reads its file for as long as it is open, shown or not.
        let shown = self.docs.iter().fold(
            Stack::new().fit(StackFit::Expand).child(shown),
            |stack, tab| {
                stack.child(
                    features::document_watch(tab.source.clone()).with_key(Key::value(tab.id)),
                )
            },
        );
        let resize_step_bindings: Vec<(&'static str, AnyIntent)> = if resize {
            vec![
                ("shift+left", AnyIntent::new(ResizeStepIntent(-10))),
                ("shift+right", AnyIntent::new(ResizeStepIntent(10))),
                ("left", AnyIntent::new(ResizeStepIntent(-1))),
                ("h", AnyIntent::new(ResizeStepIntent(-1))),
                ("right", AnyIntent::new(ResizeStepIntent(1))),
                ("l", AnyIntent::new(ResizeStepIntent(1))),
                ("tab", AnyIntent::new(ConsumeResizeKeyIntent)),
                ("backtab", AnyIntent::new(ConsumeResizeKeyIntent)),
            ]
        } else {
            Vec::new()
        };
        let resize_finish_bindings: Vec<(&'static str, AnyIntent)> = if resize {
            vec![
                ("enter", AnyIntent::new(FinishResizeIntent)),
                ("escape", AnyIntent::new(FinishResizeIntent)),
            ]
        } else {
            Vec::new()
        };
        let focus = Focus::new(AbsorbPointer::new().absorbing(resize).child(shown))
            .focus_node(self.resize_focus.clone())
            .skip_traversal(true);
        let shown = Shortcuts::new(
            resize_finish_bindings,
            Shortcuts::new(resize_step_bindings, focus).debug_label("side-resize"),
        )
        .include_repeats(false)
        .debug_label("side-resize-finish");
        let keys = if resize {
            Vec::new()
        } else {
            let keymap = crate::keymap::keymap(cx);
            let keys = ACTIONS
                .iter()
                .flat_map(|(action, msg)| {
                    let intent = AnyIntent::new(WorkspaceIntent(msg.clone()));
                    crate::keymap::bindings(&keymap, *action, &intent)
                })
                .collect();
            crate::keymap::first_of_each(keys)
        };
        let shown = Shortcuts::new(keys, shown)
            .include_repeats(false)
            .debug_label("workspace-dock");
        let body = self.workspace_actions(cx, shown.into());
        let resized = self.resized.clone();
        InputListener::new(body, move |event| {
            if let InputEvent::Resize { width, .. } = event
                && let Ok(width) = i32::try_from(*width)
                && let Some(tx) = &resized
            {
                let _ = tx.send(width);
            }
            resize && matches!(event, InputEvent::Paste(_))
        })
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct ConfirmClose {
    name: Option<Str>,
    losses: Vec<&'static str>,
    archive: bool,
    on_decision: Handler<bool>,
}

struct ConfirmCloseState {
    on_decision: Option<Handler<bool>>,
    cancel: FocusNode,
    close: FocusNode,
}

impl StatefulWidget for ConfirmClose {
    type State = ConfirmCloseState;

    fn create_state(&self) -> Self::State {
        ConfirmCloseState {
            on_decision: Some(self.on_decision.clone()),
            cancel: FocusNode::new(),
            close: FocusNode::new(),
        }
    }
}

impl_widget!(stateful eq ConfirmClose);

impl ConfirmCloseState {
    fn decide(&mut self, close: bool, cx: &mut Cx<'_, Self>) {
        if let Some(on_decision) = self.on_decision.take() {
            cx.emit(&on_decision, close);
            close_dialog(cx, None::<()>);
        }
    }

    fn button(
        cx: &mut Cx<'_, Self>,
        label: &'static str,
        node: &FocusNode,
        close: bool,
    ) -> AnyWidget {
        let theme = Theme::of(cx);
        Button::new(label)
            .style(theme.primary.clone())
            .focused_style(theme.selection.clone())
            .focus_node(Some(node.clone()))
            .autofocus(!close)
            .on_pressed(cx.map(move |()| close))
            .into()
    }
}

impl State for ConfirmCloseState {
    type Widget = ConfirmClose;
    type Msg = bool;

    fn update(&mut self, close: bool, _: &ConfirmClose, cx: &mut Cx<'_, Self>) -> Rebuild {
        self.decide(close, cx);
        Rebuild::No
    }

    fn dispose_with(&mut self, cx: &mut Cx<'_, Self>) {
        self.cancel.dispose();
        self.close.dispose();
        if let Some(on_decision) = self.on_decision.take() {
            cx.emit(&on_decision, false);
        }
    }

    fn build(&self, w: &ConfirmClose, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let words = super::strings::of(cx);
        let actions = Row::new()
            .main_axis_size(MainAxisSize::Min)
            .child(Self::button(cx, words.side_close_cancel, &self.cancel, false))
            .child(Self::button(
                cx,
                if w.archive {
                    words.side_archive
                } else {
                    words.side_close
                },
                &self.close,
                true,
            ));
        let cancel_switch = self.cancel.clone();
        let close_switch = self.close.clone();
        let actions = Actions::new(
            Shortcuts::new(
                [
                    ("left", AnyIntent::new(ConfirmSwitchFocusIntent)),
                    ("right", AnyIntent::new(ConfirmSwitchFocusIntent)),
                    // Keep Escape on the repeat-consuming layer so repeats do not bubble to
                    // DialogLayer's layer_escape and bypass ConfirmCancelIntent.
                    ("escape", AnyIntent::new(ConfirmCancelIntent)),
                ],
                actions,
            )
            .debug_label("side-confirm-close"),
        )
        .action(CallbackAction::new(cx.callback_with(
            move |_, _: ConfirmSwitchFocusIntent, _| {
                if cancel_switch.has_primary_focus() {
                    close_switch.request_focus();
                } else {
                    cancel_switch.request_focus();
                }
                Rebuild::No
            },
        )))
        .action(CallbackAction::new(cx.callback_with(
            move |this: &mut Self, _: ConfirmCancelIntent, cx| {
                if cx.key_repeat().is_repeat() {
                    return Rebuild::No;
                }
                this.decide(false, cx);
                Rebuild::No
            },
        )));
        let mut body = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        if let Some(name) = &w.name {
            body = body.child(Text::line(name.clone()));
        }
        for loss in &w.losses {
            body = body.child(Text::new(*loss));
        }
        let title = if w.archive {
            words.side_archive_title
        } else {
            words.side_close_title
        };
        Dialog::new(body.child(actions)).title(title).into()
    }
}
