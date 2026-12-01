//! The two retained chats share the workspace. The model's active thread
//! owns input while the other pane keeps its transcript and draft mounted.

use std::fmt;
use std::rc::Rc;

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
use rtwk::controls::Pressable;
use rtwk::focus::{
    Action, ActionCx, Actions, AnyIntent, CallbackAction, Focus, FocusNode, FocusScope, Intent,
    KeyCombo, KeyHandler, KeyPress, Shortcuts,
};
use rtwk::gestures::{AbsorbPointer, Listener, PointerEvent};
use rtwk::layout::{
    BorderType, BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, MainAxisSize,
    Offstage, Positioned, Row, SizedBox, SplitController, SplitPane, SplitView, Stack, StackFit,
};
use rtwk::overlay::{Dialog, DialogHandle, DialogOptions, close_dialog, show_dialog};
use rtwk::prelude::HitTestBehavior;
use rtwk::provider::{Provider, read};
use rtwk::semantics::{Semantics, SemanticsRole};
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{
    AnyWidget, Cx, GlobalKey, Handler, Key, LayoutBuilder, Rebuild, State, StatefulWidget, Str,
    impl_widget,
};
use rtwk_core::input::InputEvent;

use crate::app::{UiApp, view::Hs};
use crate::features;
use crate::keymap::press::{PaneActivationGuard, PaneActivationKey};
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::thread_scope::thread_scope;

use super::side_tabs::{self, record_first_prompt, tab_name};

mod chooser;
use super::{Presentation, session_page::SessionPage};
pub(crate) use features::DocumentOpen as Open;

const SPLIT_AT: i32 = 100;
const PARENT_MIN: i32 = 63;
const CHILD_MIN: i32 = 36;

/// Wrapper for [`PaneActivationKey`] so intents carrying an activation key satisfy `Intent: Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Activation(pub(super) PaneActivationKey);

impl fmt::Debug for Activation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Activation")
    }
}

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
    struct FocusParentIntent;
    struct FocusChildIntent;
    struct FocusSidebarContentIntent;
    struct FocusTabsIntent;
    struct StepFocusedTabIntent(i32);
    struct HidePaneIntent;
    struct ToggleZoomIntent;
    struct CloseSelectedTabIntent;
    struct NudgeDividerIntent(i32);
    struct SharePaneIntent(u8);
    struct StartResizeIntent;
    struct ResizeStepIntent(i32);
    struct FinishResizeIntent(Activation);
    pub(super) struct StepTabIntent(pub(super) i32);
    pub(super) struct ActivateTabIntent;
    pub(super) struct DismissChooserIntent(pub(super) Option<Activation>);
    pub(super) struct HideFromChooserIntent(pub(super) Activation);
    pub(super) struct ConsumeChooserKeyIntent;
    struct ConfirmSwitchFocusIntent;
    struct ConfirmAcceptIntent;
    struct ConfirmCancelIntent;
}

impl DismissChooserIntent {
    pub(super) fn with_key(key: PaneActivationKey) -> Self {
        Self(Some(Activation(key)))
    }
}

impl HideFromChooserIntent {
    pub(super) fn with_key(key: PaneActivationKey) -> Self {
        Self(Activation(key))
    }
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

pub(super) fn composer_node(ui: &ThreadUi) -> FocusNode {
    ui.composer.node.clone()
}

#[derive(Clone, PartialEq)]
pub(super) struct Dock {
    parent: Pane,
    child: Option<Pane>,
    open: Rc<[Pane]>,
    children: Rc<[ThreadId]>,
    active: ThreadId,
    preferred_width: Option<u8>,
    saved: Option<features::SavedChats>,
    cwd: Rc<str>,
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
        let pane = |id| {
            Some(Pane {
                model: app.core.thread(id)?.clone(),
                ui: app.ui.thread_ui.get(Some(id)),
                temporary: features::side_is_temporary(app.core.features(), id),
            })
        };
        let children = side.children_of(parent);
        Some(Self {
            parent: pane(parent)?,
            child: child.and_then(pane),
            open: children.iter().filter_map(pane).collect(),
            children: Rc::from(children),
            active: active.clone(),
            preferred_width: settings.sidebar_width_percent,
            saved: side.saved(parent).cloned(),
            cwd: Rc::from(
                app.core
                    .thread(parent)?
                    .screen_slots()
                    .chat
                    .cwd
                    .as_deref()
                    .unwrap_or("."),
            ),
        })
    }

    fn on_child(&self) -> bool {
        self.child
            .as_ref()
            .is_some_and(|child| child.model.id() == &self.active)
    }

    fn active_pane(&self) -> &Pane {
        self.child
            .as_ref()
            .filter(|pane| pane.model.id() == &self.active)
            .unwrap_or(&self.parent)
    }

    fn open_child(&self, id: &ThreadId) -> Option<&Pane> {
        self.open.iter().find(|pane| pane.model.id() == id)
    }

    fn has_saved(&self, id: &ThreadId) -> bool {
        matches!(&self.saved, Some(features::SavedChats::Ready(rows)) if rows.iter().any(|row| &row.id == id))
    }

    fn name(&self, id: &ThreadId) -> Option<Str> {
        self.open_child(id)
            .and_then(|pane| tab_name(&pane.model, &pane.ui))
            .or_else(|| match &self.saved {
                Some(features::SavedChats::Ready(rows)) => rows
                    .iter()
                    .find(|row| &row.id == id)
                    .and_then(|row| row.name.as_deref().or_else(|| row.preview.lines().next()))
                    .filter(|name| !name.trim().is_empty())
                    .map(Str::copy),
                _ => None,
            })
    }

    pub(super) fn keyed(self) -> AnyWidget {
        let parent = self.parent.model.id().clone();
        thread_scope(&parent, self)
    }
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
    docs_rev: u64,
    viewed_doc: Option<u64>,
    doc_next: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum DockCmd {
    At(i32, Msg),
    Resized(i32),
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
    OpenDocument(Rc<Open>),
    SelectDocument(u64),
    CloseDocument(u64),
    /// A link tapped in a Markdown document: opened as one of a transcript is.
    OpenLink(ThreadId, String),
    SelectTab(ThreadId),
    StepTab(i32),
    StepFocusedTab(i32),
    CloseSelected,
    CloseTab(ThreadId),
    CloseDecision(Rc<CloseProof>, bool),
    Step(i32),
    Nudge(i32),
    Share(u8),
    Resize,
    FinishResize,
    DividerDown(i32),
    DividerUp,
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
    fn capture(w: &Dock, thread: ThreadId, archive: bool) -> Option<Self> {
        let pane = w.open_child(&thread)?;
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

    fn losses(&self, w: &Dock, cx: &mut Cx<'_, DockState>) -> Vec<&'static str> {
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
        if w.open_child(&self.thread)
            .is_some_and(|pane| pane.temporary)
        {
            losses.push(words.side_close_history);
        }
        if self.archive {
            losses.push(words.side_archive_history);
        }
        losses
    }

    fn is_current(&self, w: &Dock) -> bool {
        Self::capture(w, self.thread.clone(), self.archive).is_some_and(|current| {
            self.draft == current.draft
                && self.shell == current.shell
                && (self.running || !current.running)
        })
    }

    fn commit(&self, w: &Dock, cx: &mut Cx<'_, DockState>) {
        let parent = w.parent.model.id().clone();
        if self.archive {
            features::archive_side(cx, parent, self.thread.clone());
        } else {
            features::close_side(cx, parent, self.thread.clone());
        }
    }
}

struct PendingClose {
    proof: Rc<CloseProof>,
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

fn workspace_intent(action: ActionId) -> Option<AnyIntent> {
    Some(match action {
        GLOBAL_FOCUS_MAIN_COMPOSER | GLOBAL_FOCUS_PANE_LEFT => AnyIntent::new(FocusParentIntent),
        GLOBAL_FOCUS_SIDEBAR_CONTENT => AnyIntent::new(FocusSidebarContentIntent),
        GLOBAL_FOCUS_SIDEBAR_TABS => AnyIntent::new(FocusTabsIntent),
        GLOBAL_SIDEBAR_UP => AnyIntent::new(StepFocusedTabIntent(-1)),
        GLOBAL_SIDEBAR_DOWN => AnyIntent::new(StepFocusedTabIntent(1)),
        GLOBAL_FOCUS_PANE_RIGHT => AnyIntent::new(FocusChildIntent),
        GLOBAL_HIDE_PANE => AnyIntent::new(HidePaneIntent),
        GLOBAL_TOGGLE_PANE_ZOOM => AnyIntent::new(ToggleZoomIntent),
        GLOBAL_CLOSE_SIDEBAR_TAB => AnyIntent::new(CloseSelectedTabIntent),
        GLOBAL_MOVE_DIVIDER_LEFT => AnyIntent::new(NudgeDividerIntent(-1)),
        GLOBAL_MOVE_DIVIDER_RIGHT => AnyIntent::new(NudgeDividerIntent(1)),
        GLOBAL_MINIMIZE_PANE_WIDTH => AnyIntent::new(SharePaneIntent(0)),
        GLOBAL_MAXIMIZE_PANE_WIDTH => AnyIntent::new(SharePaneIntent(100)),
        GLOBAL_EQUALIZE_PANE_WIDTHS => AnyIntent::new(SharePaneIntent(50)),
        GLOBAL_RESIZE_PANES => AnyIntent::new(StartResizeIntent),
        _ => return None,
    })
}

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
    send: Handler<DockCmd>,
    width: i32,
    tabs_focus: FocusNode,
    side_surface_open: bool,
    archivable_child: Option<ThreadId>,
}

pub(super) fn take<S>(cx: &mut Cx<'_, S>, message: Msg) {
    if let Some(commands) = Provider::<Commands>::maybe_of(cx, false) {
        cx.emit(&commands.send, DockCmd::At(commands.width, message));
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
    cx.emit(
        &commands.send,
        DockCmd::At(commands.width, Msg::OpenDocument(Rc::new(open))),
    );
    true
}

/// Focuses `node` as soon as the sibling document view has mounted it (or switched to another tab).
#[derive(Clone, PartialEq)]
struct DocumentFocus {
    node: FocusNode,
}

struct DocumentFocusState;

impl StatefulWidget for DocumentFocus {
    type State = DocumentFocusState;

    fn create_state(&self) -> Self::State {
        DocumentFocusState
    }
}

impl_widget!(stateful eq DocumentFocus);

impl State for DocumentFocusState {
    type Widget = DocumentFocus;
    type Msg = ();

    fn init_state(&mut self, w: &DocumentFocus, _: &mut Cx<'_, Self>) {
        w.node.request_focus();
    }

    fn did_update_widget(&mut self, old: &DocumentFocus, w: &DocumentFocus, _: &mut Cx<'_, Self>) {
        if old.node != w.node {
            w.node.request_focus();
        }
    }

    fn build(&self, _: &DocumentFocus, _: &mut Cx<'_, Self>) -> AnyWidget {
        SizedBox::shrink().into()
    }
}

/// A document tab as the dock's content: Esc closes it and a link of its Markdown opens as one of
/// a transcript does.
fn document<S: State<Msg = Msg>>(
    cx: &mut Cx<'_, S>,
    tab: &features::DocumentTab,
    cwd: &str,
) -> AnyWidget {
    let view = features::document_view(cx, tab, cwd, Msg::CloseDocument(tab.id), Msg::OpenLink);
    FocusScope::new(
        Stack::new()
            .fit(StackFit::Expand)
            .child(view)
            .child(DocumentFocus {
                node: tab.focus.clone(),
            }),
    )
    .into()
}

pub(super) fn interrupt_side<S>(cx: &mut Cx<'_, S>) -> bool {
    let Some(commands) = Provider::<Commands>::maybe_of(cx, false) else {
        return false;
    };
    let Some(child) = &commands.archivable_child else {
        return false;
    };
    cx.emit(
        &commands.send,
        DockCmd::At(commands.width, Msg::Archive(child.clone())),
    );
    true
}

pub(super) fn tabs_focused<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<Commands>::maybe_of(cx, false)
        .is_some_and(|commands| commands.tabs_focus.has_primary_focus() || commands.side_surface_open)
}

struct When<T, F> {
    on: CallbackAction<T>,
    rule: F,
}

fn when<T: Intent + Clone>(
    on: CallbackAction<T>,
    rule: impl Fn() -> bool + 'static,
) -> impl Action<T> {
    When { on, rule }
}

impl<T: Intent + Clone, F: Fn() -> bool + 'static> Action<T> for When<T, F> {
    fn is_enabled(&self, intent: &T) -> bool {
        self.on.is_enabled(intent) && (self.rule)()
    }

    fn invoke(&self, intent: &T, cx: &mut ActionCx<'_>) {
        self.on.invoke(intent, cx);
    }
}

impl StatefulWidget for Dock {
    type State = DockState;

    fn create_state(&self) -> DockState {
        DockState {
            split: SplitController::new().with_fractions(initial_fractions(self.preferred_width)),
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
            docs_rev: 0,
            viewed_doc: None,
            doc_next: 0,
        }
    }
}

impl_widget!(stateful eq Dock);

impl DockState {
    fn sync_first_prompts(w: &Dock) {
        for pane in w.open.iter() {
            record_first_prompt(&pane.model, &pane.ui);
        }
    }

    fn wide(&self, width: i32) -> bool {
        width >= SPLIT_AT && self.zoom.is_none() && !self.hidden
    }

    fn docked(&self, w: &Dock, width: i32) -> bool {
        self.wide(width)
            && (w.child.is_some() || self.chooser.is_some() || self.viewed_doc.is_some())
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

    fn focus(cx: &mut Cx<'_, Self>, pane: &Pane, active: &ThreadId) {
        let id = pane.model.id();
        if id == active {
            composer_node(&pane.ui).request_focus();
            return;
        }
        let hs = read::<Hs, _>(cx);
        cx.emit(&hs.open_thread, id.clone());
    }

    fn open_chooser(&mut self, cx: &mut Cx<'_, Self>, w: &Dock) {
        if let Some(chooser) = &self.chooser {
            chooser.focus.request_focus();
            return;
        }
        self.hidden = false;
        self.zoom = None;
        self.set_viewed_doc(None);
        let chooser =
            Rc::new(chooser::ChooserControls::new(w.child.as_ref().map(|child| child.model.id())));
        if w.on_child() {
            Self::focus(cx, &w.parent, &w.active);
        }
        self.chooser = Some(chooser);
        if w.parent.model.has_turn_history() {
            features::refresh_saved_side(cx, w.parent.model.id().clone());
        }
    }

    fn keyboard_resize(&self) -> bool {
        matches!(self.resize, Some(Resize::Keyboard(_)))
    }

    fn clamped_child_width(width: i32, cells: i32) -> i32 {
        cells.clamp(CHILD_MIN, (width - 1 - PARENT_MIN).max(CHILD_MIN))
    }

    fn set_child_width(&self, width: i32, cells: i32) -> i32 {
        let child = Self::clamped_child_width(width, cells);
        self.split
            .set_fractions(&[f64::from(width - 1 - child), f64::from(child)]);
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
}

#[derive(Clone)]
struct DockBody {
    width: i32,
    dock: Dock,
    split: SplitController,
    tabs_focus: FocusNode,
    chooser: Option<Rc<chooser::ChooserControls>>,
    parent_key: GlobalKey,
    child_key: GlobalKey,
    hidden: bool,
    zoom: Option<ThreadId>,
    resize: bool,
    resize_focus: FocusNode,
    close_pending: bool,
    docs: Rc<[features::DocumentTab]>,
    docs_rev: u64,
    viewed_doc: Option<u64>,
    on_cmd: Handler<DockCmd>,
}

impl PartialEq for DockBody {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.dock == other.dock
            && self.split == other.split
            && self.tabs_focus == other.tabs_focus
            && match (&self.chooser, &other.chooser) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.parent_key == other.parent_key
            && self.child_key == other.child_key
            && self.hidden == other.hidden
            && self.zoom == other.zoom
            && self.resize == other.resize
            && self.resize_focus == other.resize_focus
            && self.close_pending == other.close_pending
            && self.docs_rev == other.docs_rev
            && self.viewed_doc == other.viewed_doc
            && self.on_cmd == other.on_cmd
    }
}

struct DockBodyState;

impl StatefulWidget for DockBody {
    type State = DockBodyState;

    fn create_state(&self) -> DockBodyState {
        DockBodyState
    }
}

impl_widget!(stateful eq DockBody);

impl DockBodyState {
    fn pane(
        w: &DockBody,
        cx: &mut Cx<'_, Self>,
        pane: &Pane,
        key: &GlobalKey,
        focused: bool,
        activate: Msg,
        resizing: bool,
    ) -> AnyWidget {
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
            send: w.on_cmd.clone(),
            width: w.width,
            tabs_focus: w.tabs_focus.clone(),
            side_surface_open: w.chooser.is_some() || w.viewed_doc.is_some(),
            archivable_child: (activate == Msg::FocusChild && !pane.temporary)
                .then(|| pane.model.id().clone()),
        };
        let chat =
            Provider::value_shared(pane.model.clone()).child(Provider::value(controls).child(chat));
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

    fn workspace_actions(w: &DockBody, cx: &mut Cx<'_, Self>, child: AnyWidget) -> AnyWidget {
        let resize = w.resize;
        let chooser_open = w.chooser.is_some();
        let tabs_focus = w.tabs_focus.clone();
        let tabs_focus_activate = w.tabs_focus.clone();
        let activation = read::<PaneActivationGuard, _>(cx);
        let arm_tab = activation.clone();
        let arm_dismiss = activation.clone();
        let arm_hide = activation.clone();
        let arm_finish = activation;
        Actions::new(child)
            .action(CallbackAction::new(cx.map(|_: FocusParentIntent| Msg::FocusParent)))
            .action(CallbackAction::new(cx.map(|_: FocusChildIntent| Msg::FocusChild)))
            .action(CallbackAction::new(
                cx.map(|_: FocusSidebarContentIntent| Msg::FocusSidebarContent),
            ))
            .action(CallbackAction::new(cx.map(|_: FocusTabsIntent| Msg::FocusTabs)))
            .action(CallbackAction::new(
                cx.map(|i: StepFocusedTabIntent| Msg::StepFocusedTab(i.0)),
            ))
            .action(CallbackAction::new(cx.map(|_: HidePaneIntent| Msg::Hide)))
            .action(CallbackAction::new(cx.map(|_: ToggleZoomIntent| Msg::Zoom)))
            .action(CallbackAction::new(
                cx.map(|_: CloseSelectedTabIntent| Msg::CloseSelected),
            ))
            .action(CallbackAction::new(
                cx.map(|i: NudgeDividerIntent| Msg::Nudge(i.0)),
            ))
            .action(CallbackAction::new(
                cx.map(|i: SharePaneIntent| Msg::Share(i.0)),
            ))
            .action(CallbackAction::new(cx.map(|_: StartResizeIntent| Msg::Resize)))
            .action(
                CallbackAction::new(cx.map(|i: ResizeStepIntent| Msg::Step(i.0))).enabled(resize),
            )
            .action(
                CallbackAction::new(cx.map(move |i: FinishResizeIntent| {
                    arm_finish.arm(i.0.0);
                    Msg::FinishResize
                }))
                .enabled(resize),
            )
            .action(when(
                CallbackAction::new(cx.map(|i: StepTabIntent| Msg::StepTab(i.0))),
                move || tabs_focus.has_primary_focus(),
            ))
            .action(when(
                CallbackAction::new(cx.map(move |_: ActivateTabIntent| {
                    arm_tab.arm(PaneActivationKey::Enter);
                    Msg::FocusChild
                })),
                move || tabs_focus_activate.has_primary_focus(),
            ))
            .action(
                CallbackAction::new(cx.map(move |i: DismissChooserIntent| {
                    if let Some(key) = i.0 {
                        arm_dismiss.arm(key.0);
                    }
                    Msg::DismissChooser
                }))
                .enabled(chooser_open),
            )
            .action(
                CallbackAction::new(cx.map(move |i: HideFromChooserIntent| {
                    arm_hide.arm(i.0.0);
                    Msg::Hide
                }))
                .enabled(chooser_open),
            )
            .action(
                CallbackAction::new(cx.map(|_: ConsumeChooserKeyIntent| Msg::Ignore))
                    .enabled(chooser_open),
            )
            .into()
    }
}

impl State for DockBodyState {
    type Widget = DockBody;
    type Msg = Msg;

    fn update(&mut self, msg: Msg, w: &DockBody, cx: &mut Cx<'_, Self>) -> Rebuild {
        cx.emit(&w.on_cmd, DockCmd::At(w.width, msg));
        Rebuild::No
    }

    fn build(&self, w: &DockBody, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let wide = w.width >= SPLIT_AT
            && w.zoom.is_none()
            && !w.hidden
            && (w.dock.child.is_some() || w.chooser.is_some() || w.viewed_doc.is_some());
        let on_child = w.dock.on_child();
        let resize = w.resize;
        let parent = Self::pane(
            w,
            cx,
            &w.dock.parent,
            &w.parent_key,
            !on_child,
            Msg::FocusParent,
            resize && !on_child,
        );
        let viewing = w
            .viewed_doc
            .and_then(|id| w.docs.iter().find(|tab| tab.id == id))
            .cloned();
        let child = w.dock.child.as_ref().map(|child| {
            Self::pane(
                w,
                cx,
                child,
                &w.child_key,
                on_child && w.chooser.is_none() && viewing.is_none(),
                Msg::FocusChild,
                resize && on_child,
            )
        });
        let shown: AnyWidget = if wide {
            let docs: Vec<(u64, Str)> = w
                .docs
                .iter()
                .map(|tab| (tab.id, tab.name.clone()))
                .collect();
            let strip = side_tabs::view(
                cx,
                &w.tabs_focus,
                w.dock
                    .child
                    .as_ref()
                    .map(|child| child.model.id())
                    .filter(|_| viewing.is_none()),
                &w.dock.open,
                &docs,
                viewing.as_ref().map(|tab| tab.id),
            );
            let content: AnyWidget = match (&w.chooser, child) {
                (_, child) if viewing.is_some() => {
                    let shown = viewing.as_ref().map_or_else(
                        || SizedBox::shrink().into(),
                        |tab| document(cx, tab, &w.dock.cwd),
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
                (Some(chooser), Some(child)) => Stack::new()
                    .fit(StackFit::Expand)
                    .child(Offstage::new(true, child))
                    .child(chooser.view(&w.dock, cx))
                    .into(),
                (Some(chooser), None) => chooser.view(&w.dock, cx),
                (None, Some(child)) => child,
                (None, None) => SizedBox::shrink().into(),
            };
            let child = Column::new().child(strip).child(Expanded::new(1, content));
            let mut split = SplitView::new([
                SplitPane::new(parent).min_size(PARENT_MIN),
                SplitPane::new(child).min_size(CHILD_MIN),
            ])
            .controller(&w.split);
            if w.close_pending {
                // Keep the gutter but clear its line under the modal's text.
                split = split.kind(BorderType::None);
            }
            Listener::new()
                .on_pointer_down(cx.map(|event: PointerEvent| match event.button {
                    0 => Msg::DividerDown(event.x),
                    _ => Msg::Ignore,
                }))
                .on_pointer_up(cx.map(|event: PointerEvent| match event.button {
                    0 => Msg::DividerUp,
                    _ => Msg::Ignore,
                }))
                .child(split)
                .into()
        } else if let Some(tab) = viewing.as_ref() {
            let mut stack = Stack::new()
                .fit(StackFit::Expand)
                .child(Offstage::new(true, parent));
            if let Some(child) = child {
                stack = stack.child(Offstage::new(true, child));
            }
            stack.child(document(cx, tab, &w.dock.cwd)).into()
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
        let shown = w.docs.iter().fold(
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
            ]
        } else {
            Vec::new()
        };
        let resize_finish_bindings: Vec<(&'static str, AnyIntent)> = if resize {
            vec![
                (
                    "enter",
                    AnyIntent::new(FinishResizeIntent(Activation(PaneActivationKey::Enter))),
                ),
                (
                    "escape",
                    AnyIntent::new(FinishResizeIntent(Activation(PaneActivationKey::Escape))),
                ),
            ]
        } else {
            Vec::new()
        };
        let shown = Shortcuts::new(
            resize_finish_bindings,
            Shortcuts::new(
                resize_step_bindings,
                AbsorbPointer::new().absorbing(resize).child(shown),
            )
            .debug_label("side-resize"),
        )
        .include_repeats(false)
        .debug_label("side-resize-finish");
        let mut focus = Focus::new(shown)
            .focus_node(w.resize_focus.clone())
            .skip_traversal(true);
        if resize {
            focus = focus.on_key(KeyHandler::all(cx.map(|_: KeyPress| Msg::Ignore)));
        }
        let keymap = crate::keymap::keymap(cx);
        let keys = ACTIONS
            .iter()
            .filter_map(|(action, _)| {
                let intent = workspace_intent(*action)?;
                Some(crate::keymap::bindings(&keymap, *action, &intent))
            })
            .flatten()
            .collect();
        let shown = Shortcuts::new(crate::keymap::first_of_each(keys), focus)
            .include_repeats(false)
            .debug_label("workspace-dock");
        Self::workspace_actions(w, cx, shown.into())
    }
}

impl State for DockState {
    type Widget = Dock;
    type Msg = DockCmd;

    fn init_state(&mut self, w: &Dock, _: &mut Cx<'_, Self>) {
        Self::sync_first_prompts(w);
    }

    fn did_update_widget(&mut self, old: &Dock, w: &Dock, cx: &mut Cx<'_, Self>) {
        Self::sync_first_prompts(w);
        if old.active != w.active && w.on_child() {
            self.hidden = false;
        }
        if old.active != w.active {
            self.zoom = match (&self.zoom, old.on_child(), w.on_child()) {
                (Some(_), true, true) => Some(w.active.clone()),
                _ => None,
            };
        }
        if old.active != w.active && w.on_child() && self.chooser.take().is_some() {
            composer_node(&w.active_pane().ui).request_focus();
        }
        if self.chooser.is_some()
            && !old.parent.model.has_turn_history()
            && w.parent.model.has_turn_history()
        {
            features::refresh_saved_side(cx, w.parent.model.id().clone());
        }
        // Only removal of the conversation displayed in the dock hides that dock. A
        // completed archive for a previous child leaves any newly selected pane alone.
        if !self.hidden
            && self.chooser.is_none()
            && !w.on_child()
            && let Some(child) = &old.child
            && w.open_child(child.model.id()).is_none()
            && read::<FeatureStates, _>(cx)
                .side
                .is_archived(child.model.id())
        {
            self.hidden = true;
        }
        let missing = self
            .close_pending
            .as_ref()
            .is_some_and(|pending| w.open_child(&pending.proof.thread).is_none());
        if missing && let Some(pending) = self.close_pending.take() {
            pending.dialog.close(None);
        }
    }

    fn dispose(&mut self) {
        if let Some(pending) = self.close_pending.take() {
            pending.dialog.close(None);
        }
        self.split.dispose();
        self.tabs_focus.dispose();
        self.resize_focus.dispose();
    }

    fn update(&mut self, cmd: DockCmd, w: &Dock, cx: &mut Cx<'_, Self>) -> Rebuild {
        let (width, msg) = match cmd {
            DockCmd::Resized(width) => {
                let mut changed = false;
                if let Some(Resize::Keyboard(_)) = self.resize.take() {
                    Self::focus(cx, w.active_pane(), &w.active);
                    changed = true;
                }
                if width < SPLIT_AT && self.chooser.take().is_some() {
                    Self::focus(cx, w.active_pane(), &w.active);
                    changed = true;
                }
                return if changed { Rebuild::Yes } else { Rebuild::No };
            }
            DockCmd::At(width, msg) => (width, msg),
        };
        let msg = match msg {
            Msg::CloseSelected if w.on_child() => Msg::CloseTab(w.active.clone()),
            Msg::StepFocusedTab(step) if w.on_child() || self.tabs_focus.has_primary_focus() => {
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
                self.docs_rev += 1;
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
                    return self.update(DockCmd::At(width, Msg::OpenDocument(Rc::new(open))), w, cx);
                }
                features::open_transcript_link(cx, thread, url);
                return Rebuild::No;
            }
            Msg::CloseDocument(id) => {
                let Some(at) = self.docs.iter().position(|tab| tab.id == id) else {
                    return Rebuild::No;
                };
                self.docs.remove(at).dispose();
                self.docs_rev += 1;
                if self.viewed_doc == Some(id) {
                    self.viewed_doc = None;
                    Self::focus(cx, w.active_pane(), &w.active);
                }
            }
            Msg::FocusParent => {
                self.chooser = None;
                self.set_viewed_doc(None);
                Self::focus(cx, &w.parent, &w.active);
            }
            Msg::FocusChild => {
                if let Some(child) = &w.child {
                    self.chooser = None;
                    self.set_viewed_doc(None);
                    self.hidden = false;
                    Self::focus(cx, child, &w.active);
                }
            }
            Msg::FocusSidebarContent if w.on_child() || self.chooser.is_some() => {
                self.hidden = true;
                self.chooser = None;
                self.set_viewed_doc(None);
                Self::focus(cx, &w.parent, &w.active);
            }
            Msg::FocusSidebarContent if w.child.is_some() => {
                self.hidden = false;
                self.set_viewed_doc(None);
                Self::focus(cx, w.child.as_ref().unwrap_or(&w.parent), &w.active);
            }
            Msg::FocusSidebarContent | Msg::FocusTabs if width >= SPLIT_AT => {
                self.open_chooser(cx, w);
            }
            Msg::DismissChooser if self.chooser.is_some() => {
                self.chooser = None;
                Self::focus(cx, w.child.as_ref().unwrap_or(&w.parent), &w.active);
            }
            Msg::Choose(chooser::SideChoice::Files, _) => return Rebuild::No,
            Msg::Choose(_, true) if cx.key_repeat().is_repeat() => return Rebuild::No,
            Msg::Choose(chooser::SideChoice::File(file), keyboard) if self.chooser.is_some() => {
                if keyboard {
                    read::<PaneActivationGuard, _>(cx).arm(PaneActivationKey::Enter);
                }
                // The chooser opens the file itself: the coordinates a link carried stay with it.
                let mut file = *file;
                file.location = None;
                let open = Open::new(w.parent.model.id().clone(), file);
                return self.update(DockCmd::At(width, Msg::OpenDocument(Rc::new(open))), w, cx);
            }
            Msg::Choose(choice, keyboard)
                if self.chooser.is_some() && !w.on_child() && w.parent.model.has_turn_history() =>
            {
                if keyboard {
                    read::<PaneActivationGuard, _>(cx).arm(PaneActivationKey::Enter);
                }
                let parent = w.parent.model.id().clone();
                match choice {
                    chooser::SideChoice::Create => features::create_side(cx, parent),
                    chooser::SideChoice::Open(child) if w.open_child(&child).is_some() => {
                        features::select_side(cx, parent, child);
                    }
                    chooser::SideChoice::Open(child) if w.has_saved(&child) => {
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
            Msg::SelectTab(child) if w.open_child(&child).is_some() => {
                self.hidden = false;
                self.set_viewed_doc(None);
                if child != w.active {
                    features::select_side(cx, w.parent.model.id().clone(), child);
                } else {
                    Self::focus(cx, w.active_pane(), &w.active);
                }
            }
            Msg::StepTab(step) => {
                let Some(index) = w
                    .child
                    .as_ref()
                    .and_then(|child| w.children.iter().position(|id| id == child.model.id()))
                else {
                    return Rebuild::No;
                };
                let count = w.children.len();
                let next = if step < 0 {
                    (index + count - 1) % count
                } else {
                    (index + 1) % count
                };
                if next != index {
                    features::select_side(
                        cx,
                        w.parent.model.id().clone(),
                        w.children[next].clone(),
                    );
                }
            }
            Msg::Hide if w.on_child() || self.chooser.is_some() => {
                self.hidden = true;
                self.chooser = None;
                self.set_viewed_doc(None);
                Self::focus(cx, &w.parent, &w.active);
            }
            Msg::Zoom if !self.hidden && width >= SPLIT_AT => {
                self.zoom = self.zoom.is_none().then(|| w.active.clone());
            }
            Msg::CloseTab(_) | Msg::Archive(_) if self.close_pending.is_none() => {
                let (target, archive) = match msg {
                    Msg::CloseTab(target) => (target, false),
                    Msg::Archive(target) => (target, true),
                    _ => unreachable!(),
                };
                let Some(proof) = CloseProof::capture(w, target, archive) else {
                    return Rebuild::No;
                };
                let losses = proof.losses(w, cx);
                if losses.is_empty() {
                    proof.commit(w, cx);
                    return Rebuild::No;
                }
                let proof = Rc::new(proof);
                let dialog = ConfirmClose {
                    name: w.name(&proof.thread),
                    losses,
                    archive,
                    on_decision: {
                        let proof = proof.clone();
                        cx.map(move |accepted| {
                            DockCmd::At(width, Msg::CloseDecision(proof.clone(), accepted))
                        })
                    },
                };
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
                    .is_some_and(|pending| Rc::ptr_eq(&pending.proof, &proof)) =>
            {
                self.close_pending = None;
                // A rejected send can bring input back while the dialog owns the keys.
                if accepted && proof.is_current(w) {
                    proof.commit(w, cx);
                }
            }
            Msg::Step(delta) if self.keyboard_resize() => {
                self.set_child_width(width, self.child_width(width) - delta);
            }
            Msg::Nudge(direction) if self.docked(w, width) && w.on_child() => {
                let step = (width.saturating_mul(2).saturating_add(50) / 100).max(1);
                let before = self.child_width(width);
                let after = self.set_child_width(width, before - direction * step);
                self.save_width(width, before, after, cx);
            }
            Msg::Share(percent) if self.docked(w, width) => {
                let side = if w.on_child() { percent } else { 100 - percent };
                let before = self.child_width(width);
                let after = self.set_child_width(width, ((width - 1) * i32::from(side) + 99) / 100);
                self.save_width(width, before, after, cx);
            }
            Msg::Resize if self.docked(w, width) && self.resize.is_none() => {
                self.resize = Some(Resize::Keyboard(self.child_width(width)));
                self.resize_focus.request_focus();
            }
            Msg::FinishResize if self.keyboard_resize() => {
                if let Some(Resize::Keyboard(before)) = self.resize.take() {
                    let after = self.child_width(width);
                    self.save_width(width, before, after, cx);
                }
                composer_node(&w.active_pane().ui).request_focus();
            }
            Msg::DividerDown(column) if self.docked(w, width) && self.resize.is_none() => {
                if let [left, right] = self.split.sizes().as_slice()
                    && left + right + 1 == width
                    && column == *left
                {
                    self.resize = Some(Resize::Pointer(*right));
                }
                return Rebuild::No;
            }
            Msg::DividerUp if matches!(self.resize, Some(Resize::Pointer(_))) => {
                if let Some(Resize::Pointer(before)) = self.resize.take()
                    && self.wide(width)
                {
                    let after = self
                        .split
                        .sizes()
                        .get(1)
                        .copied()
                        .unwrap_or_else(|| self.child_width(width));
                    self.save_width(width, before, after, cx);
                }
                return Rebuild::No;
            }
            _ => return Rebuild::No,
        }
        Rebuild::Yes
    }

    fn build(&self, w: &Dock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let dock = w.clone();
        let split = self.split.clone();
        let tabs_focus = self.tabs_focus.clone();
        let chooser = self.chooser.clone();
        let parent_key = self.parent_key.clone();
        let child_key = self.child_key.clone();
        let hidden = self.hidden;
        let zoom = self.zoom.clone();
        let resize = self.keyboard_resize();
        let resize_focus = self.resize_focus.clone();
        let close_pending = self.close_pending.is_some();
        let docs: Rc<[features::DocumentTab]> = Rc::from(self.docs.clone());
        let docs_rev = self.docs_rev;
        let viewed_doc = self.viewed_doc;
        let on_cmd = cx.map(|cmd: DockCmd| cmd);
        let body = LayoutBuilder::new(move |_, room| {
            DockBody {
                width: room.max_width,
                dock: dock.clone(),
                split: split.clone(),
                tabs_focus: tabs_focus.clone(),
                chooser: chooser.clone(),
                parent_key: parent_key.clone(),
                child_key: child_key.clone(),
                hidden,
                zoom: zoom.clone(),
                resize,
                resize_focus: resize_focus.clone(),
                close_pending,
                docs: docs.clone(),
                docs_rev,
                viewed_doc,
                on_cmd: on_cmd.clone(),
            }
            .into()
        });
        let tell = cx.local_sender();
        let activation = read::<PaneActivationGuard, _>(cx);
        InputListener::new(body, move |event| {
            if let InputEvent::Resize { width, .. } = event
                && let Ok(width) = i32::try_from(*width)
            {
                tell(DockCmd::Resized(width));
            }
            if matches!(event, InputEvent::Focus(false)) {
                activation.clear();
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
        let button = Pressable::new(move |cx, focused| {
            let theme = Theme::of(cx);
            let style = if focused {
                &theme.selection
            } else {
                &theme.primary
            };
            BoxWidget::new()
                .padding(EdgeInsets::x(1))
                .child(Text::line(label).style(style.clone()))
                .into()
        })
        .focus_node(Some(node.clone()))
        .autofocus(!close)
        .behavior(HitTestBehavior::Opaque)
        .on_tap(cx.map(move |_| close));
        Semantics::new(button)
            .role(SemanticsRole::Button)
            .label(label)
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
        let guard = read::<PaneActivationGuard, _>(cx);
        let arm_accept = guard.clone();
        let arm_cancel = guard;
        let cancel_switch = self.cancel.clone();
        let close_switch = self.close.clone();
        let close_accept = self.close.clone();
        let actions = Actions::new(
            Shortcuts::new(
                [("enter", AnyIntent::new(ConfirmAcceptIntent))],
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
            .include_repeats(false)
            .debug_label("side-confirm-close-activate"),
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
        .action(CallbackAction::new(cx.map(move |_: ConfirmAcceptIntent| {
            arm_accept.arm(PaneActivationKey::Enter);
            close_accept.has_primary_focus()
        })))
        .action(CallbackAction::new(cx.callback_with(
            move |this: &mut Self, _: ConfirmCancelIntent, cx| {
                if cx.key_repeat().is_repeat() {
                    return Rebuild::No;
                }
                arm_cancel.arm(PaneActivationKey::Escape);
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
