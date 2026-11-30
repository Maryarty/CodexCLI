//! The two retained chats share the workspace. The model's active thread
//! owns input while the other pane keeps its transcript and draft mounted.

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
use codex_tui_core::threads::ThreadModel;
use rtwk::binding::{AppBinding, InputListener};
use rtwk::controls::Pressable;
use rtwk::focus::{Focus, FocusNode, FocusScope, KeyBindings, KeyCombo, KeyEventResult, KeyPress};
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
use crate::keymap::press::{
    PaneActivationGuard, PaneActivationKey, ResizeKey, horizontal_focus, resize_key,
};
use crate::widgets::thread_scope::thread_scope;
use crate::widgets::thread_ui::ThreadUi;

use super::side_tabs::{self, tab_name};

mod chooser;
use super::{Presentation, session_page::Chat};
pub(crate) use features::DocumentOpen as Open;

const SPLIT_AT: i32 = 100;
const PARENT_MIN: i32 = 63;
const CHILD_MIN: i32 = 36;

/// A retained chat: its model, its UI controllers and the name its tab shows.
#[derive(Clone)]
pub(super) struct Pane {
    pub(super) model: Rc<ThreadModel>,
    ui: Rc<ThreadUi>,
    temporary: bool,
    pub(super) name: Option<Str>,
}

impl PartialEq for Pane {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.model, &other.model)
            && Rc::ptr_eq(&self.ui, &other.ui)
            && self.temporary == other.temporary
            && self.name == other.name
    }
}

#[derive(Clone)]
struct ComposerNode(FocusNode);

pub(super) fn composer_node(ui: &ThreadUi) -> FocusNode {
    ui.held(|| ComposerNode(FocusNode::new())).0
}

/// What the core says of the workspace: the parent, its open side chats (the tabs), the chat
/// beside it and which one is active.
#[derive(Clone, PartialEq)]
pub(super) struct Dock {
    parent: Pane,
    tabs: Rc<[Pane]>,
    /// The side chat shown beside the parent: an index of `tabs`.
    child: Option<usize>,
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
        let pane = |id: &ThreadId| {
            Some(Pane {
                model: app.core.thread(id)?.clone(),
                ui: app.ui.thread_ui.get(Some(id)),
                temporary: features::side_is_temporary(app.core.features(), id),
                name: None,
            })
        };
        let tabs: Rc<[Pane]> = side
            .children_of(parent)
            .iter()
            .filter_map(pane)
            .map(|tab| Pane {
                name: tab_name(&tab.model, &tab.ui),
                ..tab
            })
            .collect();
        Some(Self {
            child: child.and_then(|id| tabs.iter().position(|tab| tab.model.id() == id)),
            parent: pane(parent)?,
            tabs,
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

    fn child(&self) -> Option<&Pane> {
        self.child.map(|at| &self.tabs[at])
    }

    fn on_child(&self) -> bool {
        self.child()
            .is_some_and(|child| child.model.id() == &self.active)
    }

    fn active_pane(&self) -> &Pane {
        self.child()
            .filter(|pane| pane.model.id() == &self.active)
            .unwrap_or(&self.parent)
    }

    fn tab(&self, id: &ThreadId) -> Option<&Pane> {
        self.tabs.iter().find(|pane| pane.model.id() == id)
    }

    fn has_saved(&self, id: &ThreadId) -> bool {
        matches!(&self.saved, Some(features::SavedChats::Ready(rows)) if rows.iter().any(|row| &row.id == id))
    }

    /// The name of an open tab, or of a saved chat that is not open.
    fn name(&self, id: &ThreadId) -> Option<Str> {
        self.tab(id)
            .and_then(|pane| pane.name.clone())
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

/// What the sidebar shows over the side chat. One value, so a chooser and a document never
/// stand together.
enum Shown {
    Chat,
    Chooser(chooser::ChooserControls),
    Doc(u64),
}

pub(super) struct DockState {
    width: i32,
    split: SplitController,
    tabs_focus: FocusNode,
    parent_key: GlobalKey,
    child_key: GlobalKey,
    initial_width: Option<u8>,
    shown: Shown,
    hidden: bool,
    zoom: bool,
    resize: Option<Resize>,
    resize_focus: FocusNode,
    close_pending: Option<PendingClose>,
    docs: Vec<features::DocumentTab>,
    doc_next: u64,
}

#[derive(Clone, Copy)]
enum Resize {
    Keyboard(i32),
    Pointer(i32),
}

/// A tab of the strip: a side chat or a document.
#[derive(Clone, Debug, PartialEq)]
pub enum TabId {
    Chat(ThreadId),
    Doc(u64),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Msg {
    Width(i32),
    FocusParent,
    FocusChild,
    FocusSidebarContent,
    FocusTabs,
    Hide,
    Zoom,
    DismissChooser,
    Choose(chooser::SideChoice, bool),
    Archive(ThreadId),
    OpenDocument(Rc<Open>),
    /// A link tapped in a Markdown document: opened as one of a transcript is.
    OpenLink(ThreadId, String),
    Select(TabId),
    Close(TabId),
    StepTab(i32),
    StepFocusedTab(i32),
    CloseSelected,
    CloseDecided(ThreadId, bool),
    Step(i32),
    Nudge(i32),
    Share(u8),
    Resize,
    FinishResize,
    DividerDown(i32),
    DividerUp,
    Ignore,
}

/// What closing or archiving a side chat would lose, in the words the dialog shows.
fn losses(pane: &Pane, archive: bool, cx: &mut Cx<'_, DockState>) -> Vec<&'static str> {
    let words = super::strings::of(cx);
    let images = super::composer::strings::of(cx);
    let draft = pane
        .ui
        .draft
        .submission(&pane.ui.composer, |n| images.image(n));
    [
        (pane.model.task_running(), words.side_close_turn),
        (
            pane.ui.draft.shell()
                || !draft.text.is_empty()
                || !draft.images.is_empty()
                || !draft.remote_images.is_empty(),
            words.side_close_draft,
        ),
        (pane.temporary, words.side_close_history),
        (archive, words.side_archive_history),
    ]
    .into_iter()
    .filter_map(|(lost, line)| lost.then_some(line))
    .collect()
}

/// A paste in progress holds a chat open, and a temporary one has no history to archive.
fn closable(pane: &Pane, archive: bool) -> bool {
    !pane.ui.draft.in_burst() && !(archive && pane.temporary)
}

struct PendingClose {
    thread: ThreadId,
    archive: bool,
    /// What the dialog said would be lost.
    losses: Vec<&'static str>,
    dialog: DialogHandle<bool>,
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

/// Leave workspace prefixes to the native ancestor KeyBindings.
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
struct Commands(Handler<Msg>, FocusNode, Option<FocusNode>, Option<ThreadId>);

pub(super) fn take<S>(cx: &mut Cx<'_, S>, message: Msg) {
    if let Some(commands) = Provider::<Commands>::maybe_of(cx, false) {
        cx.emit(&commands.0, message);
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
    cx.emit(&commands.0, Msg::OpenDocument(Rc::new(open)));
    true
}

/// A document tab as the dock's content: Esc closes it and a link of its Markdown opens as one of
/// a transcript does.
fn document(cx: &mut Cx<'_, DockState>, tab: &features::DocumentTab, cwd: &str) -> AnyWidget {
    features::document_view(cx, tab, cwd, Msg::Close(TabId::Doc(tab.id)), Msg::OpenLink)
}

pub(super) fn interrupt_side<S>(cx: &mut Cx<'_, S>) -> bool {
    let Some(commands) = Provider::<Commands>::maybe_of(cx, false) else {
        return false;
    };
    let Some(child) = &commands.3 else {
        return false;
    };
    cx.emit(&commands.0, Msg::Archive(child.clone()));
    true
}

pub(super) fn tabs_focused<S>(cx: &mut Cx<'_, S>) -> bool {
    Provider::<Commands>::maybe_of(cx, false).is_some_and(|commands| {
        commands.1.has_primary_focus()
            || commands
                .2
                .as_ref()
                .is_some_and(FocusNode::has_primary_focus)
    })
}

impl StatefulWidget for Dock {
    type State = DockState;

    fn create_state(&self) -> DockState {
        DockState {
            width: 0,
            split: SplitController::new().with_fractions([2.0, 1.0]),
            tabs_focus: FocusNode::new(),
            parent_key: GlobalKey::new(),
            child_key: GlobalKey::new(),
            initial_width: self.preferred_width,
            shown: Shown::Chat,
            hidden: false,
            zoom: false,
            resize: None,
            resize_focus: FocusNode::new(),
            close_pending: None,
            docs: Vec::new(),
            doc_next: 0,
        }
    }
}

impl_widget!(stateful eq Dock);

/// Panes that stay mounted: the ones `shown` are painted, the others are laid out and kept.
fn layers(layers: impl IntoIterator<Item = (bool, Option<AnyWidget>)>) -> AnyWidget {
    layers
        .into_iter()
        .filter_map(|(shown, pane)| pane.map(|pane| Offstage::new(!shown, pane)))
        .fold(Stack::new().fit(StackFit::Expand), Stack::child)
        .into()
}

impl DockState {
    fn wide(&self) -> bool {
        self.width >= SPLIT_AT && !self.zoom && !self.hidden
    }

    fn docked(&self, w: &Dock) -> bool {
        self.wide() && (w.child.is_some() || !matches!(self.shown, Shown::Chat))
    }

    fn chooser(&self) -> Option<&chooser::ChooserControls> {
        match &self.shown {
            Shown::Chooser(chooser) => Some(chooser),
            _ => None,
        }
    }

    fn viewing(&self) -> Option<&features::DocumentTab> {
        match self.shown {
            Shown::Doc(id) => self.docs.iter().find(|tab| tab.id == id),
            _ => None,
        }
    }

    /// The chooser is left; a document stays.
    fn leave_chooser(&mut self) -> bool {
        let was = self.chooser().is_some();
        if was {
            self.shown = Shown::Chat;
        }
        was
    }

    /// Shows `next`; the document it stops showing keeps where its reader stood.
    fn show(&mut self, next: Shown) {
        if let Shown::Doc(left) = self.shown
            && !matches!(next, Shown::Doc(id) if id == left)
            && let Some(tab) = self.docs.iter().find(|tab| tab.id == left)
        {
            tab.park();
        }
        self.shown = next;
    }

    fn focus_after_frame(cx: &mut Cx<'_, Self>, focus: FocusNode) {
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.callback_with(move |_, _, _| {
                focus.request_focus();
                Rebuild::No
            }));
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
        if let Some(chooser) = self.chooser() {
            chooser.focus.request_focus();
            return;
        }
        self.hidden = false;
        self.zoom = false;
        let chooser = chooser::ChooserControls::new(w.child().map(|child| child.model.id()));
        if w.on_child() {
            Self::focus(cx, &w.parent, &w.active);
        }
        // Native autofocus fills an empty scope. The outgoing composer can still
        // own focus while the chooser and its parent are being mounted.
        Self::focus_after_frame(cx, chooser.focus.clone());
        self.show(Shown::Chooser(chooser));
        if w.parent.model.has_turn_history() {
            features::refresh_saved_side(cx, w.parent.model.id().clone());
        }
    }

    /// A file of a conversation opens as a document tab, a file already open shows again.
    fn open_document(&mut self, cx: &mut Cx<'_, Self>, open: &Open) {
        self.hidden = false;
        self.zoom = false;
        let at = self
            .docs
            .iter()
            .position(|tab| tab.source.thread == open.thread && tab.source.path == open.file.path);
        let tab = if let Some(at) = at {
            // A file whose read failed is read again from the start (the oracle drops the
            // failed document and opens it anew).
            if features::document_failed(cx, &self.docs[at].source) {
                self.doc_next += 1;
                self.docs[at].read_again(self.doc_next);
            }
            self.docs[at].open(open.file.location);
            &self.docs[at]
        } else {
            self.doc_next += 1;
            self.docs
                .push(features::DocumentTab::new(self.doc_next, open));
            &self.docs[self.docs.len() - 1]
        };
        let (id, focus) = (tab.id, tab.focus.clone());
        self.show(Shown::Doc(id));
        Self::focus_after_frame(cx, focus);
    }

    fn close_document(&mut self, cx: &mut Cx<'_, Self>, w: &Dock, id: u64) {
        let Some(at) = self.docs.iter().position(|tab| tab.id == id) else {
            return;
        };
        self.docs.remove(at).dispose();
        if matches!(self.shown, Shown::Doc(shown) if shown == id) {
            self.shown = Shown::Chat;
            Self::focus(cx, w.active_pane(), &w.active);
        }
    }

    /// Closes or archives a side chat, once the dialog has said what that loses when it loses
    /// something.
    fn close_chat(&mut self, cx: &mut Cx<'_, Self>, w: &Dock, thread: ThreadId, archive: bool) {
        if self.close_pending.is_some() {
            return;
        }
        let Some(pane) = w.tab(&thread).filter(|pane| closable(pane, archive)) else {
            return;
        };
        let losses = losses(pane, archive, cx);
        if losses.is_empty() {
            Self::commit_close(cx, w, thread, archive);
            return;
        }
        let confirm = ConfirmClose {
            name: w.name(&thread),
            losses: losses.clone(),
            archive,
            on_decision: {
                let thread = thread.clone();
                cx.map(move |accepted| Msg::CloseDecided(thread.clone(), accepted))
            },
        };
        let dialog = show_dialog::<bool, _>(
            cx,
            move |_| confirm.clone().into(),
            DialogOptions::default(),
        );
        self.close_pending = Some(PendingClose {
            thread,
            archive,
            losses,
            dialog: dialog.handle(),
        });
    }

    fn commit_close(cx: &mut Cx<'_, Self>, w: &Dock, thread: ThreadId, archive: bool) {
        let parent = w.parent.model.id().clone();
        if archive {
            features::archive_side(cx, parent, thread);
        } else {
            features::close_side(cx, parent, thread);
        }
    }

    /// The side chat after (or before) the one beside the parent, round the tabs.
    fn step_tab(w: &Dock, cx: &mut Cx<'_, Self>, step: i32) -> Rebuild {
        let Some(at) = w.child else {
            return Rebuild::No;
        };
        let count = w.tabs.len();
        let next = if step < 0 {
            (at + count - 1) % count
        } else {
            (at + 1) % count
        };
        if next != at {
            features::select_side(
                cx,
                w.parent.model.id().clone(),
                w.tabs[next].model.id().clone(),
            );
        }
        Rebuild::Yes
    }

    fn keyboard_resize(&self) -> bool {
        matches!(self.resize, Some(Resize::Keyboard(_)))
    }

    fn clamped_child_width(&self, cells: i32) -> i32 {
        cells.clamp(CHILD_MIN, (self.width - 1 - PARENT_MIN).max(CHILD_MIN))
    }

    fn set_child_width(&self, cells: i32) {
        let child = self.clamped_child_width(cells);
        self.split
            .set_fractions(&[f64::from(self.width - 1 - child), f64::from(child)]);
    }

    fn child_width(&self) -> i32 {
        // SplitView updates its fractions before its next layout publishes the measured sizes.
        let fractions = self.split.fractions();
        let exact = f64::from(self.width - 1) * fractions[1];
        #[allow(clippy::cast_possible_truncation)]
        let cells = exact.round() as i32;
        self.clamped_child_width(cells)
    }

    fn save_width(&self, before: i32, cx: &mut Cx<'_, Self>) {
        let cells = self.child_width();
        if before != cells {
            let percent = ((cells * 100 + self.width / 2) / self.width).clamp(1, 99);
            let percent = u8::try_from(percent).unwrap_or(99);
            features::save_sidebar_width(cx, percent);
        }
    }

    fn pane(
        &self,
        cx: &mut Cx<'_, Self>,
        pane: &Pane,
        key: &GlobalKey,
        focused: bool,
        activate: Msg,
        resizing: bool,
    ) -> AnyWidget {
        let chat = Chat {
            ui: pane.ui.clone(),
            presentation: if focused {
                Presentation::Focused
            } else {
                Presentation::Passive
            },
        };
        let controls = Commands(
            cx.map(|msg: Msg| msg),
            self.tabs_focus.clone(),
            self.chooser().map(|chooser| chooser.focus.clone()),
            (activate == Msg::FocusChild && !pane.temporary).then(|| pane.model.id().clone()),
        );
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
}

impl State for DockState {
    type Widget = Dock;
    type Msg = Msg;

    fn did_update_widget(&mut self, old: &Dock, w: &Dock, cx: &mut Cx<'_, Self>) {
        if old.active != w.active {
            self.zoom &= old.on_child() && w.on_child();
            if w.on_child() {
                self.hidden = false;
                if self.leave_chooser() {
                    Self::focus_after_frame(cx, composer_node(&w.active_pane().ui));
                }
            }
        }
        if self.chooser().is_some()
            && !old.parent.model.has_turn_history()
            && w.parent.model.has_turn_history()
        {
            features::refresh_saved_side(cx, w.parent.model.id().clone());
        }
        // Only removal of the conversation displayed in the dock hides that dock. A
        // completed archive for a previous child leaves any newly selected pane alone.
        if !self.hidden
            && self.chooser().is_none()
            && !w.on_child()
            && let Some(child) = old.child()
            && w.tab(child.model.id()).is_none()
            && read::<FeatureStates, _>(cx)
                .side
                .is_archived(child.model.id())
        {
            self.hidden = true;
        }
        let missing = self
            .close_pending
            .as_ref()
            .is_some_and(|pending| w.tab(&pending.thread).is_none());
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

    fn update(&mut self, msg: Msg, w: &Dock, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Width(width) if width != self.width => {
                self.width = width;
                if width >= SPLIT_AT
                    && let Some(percent) = self.initial_width.take()
                {
                    self.set_child_width((width * i32::from(percent) + 50) / 100);
                }
                let resized = matches!(self.resize.take(), Some(Resize::Keyboard(_)));
                if (width < SPLIT_AT && self.leave_chooser()) || resized {
                    Self::focus(cx, w.active_pane(), &w.active);
                }
            }
            Msg::OpenDocument(open) => self.open_document(cx, &open),
            Msg::OpenLink(thread, url) => {
                let Some(open) = Open::link(thread.clone(), &url) else {
                    features::open_transcript_link(cx, thread, url);
                    return Rebuild::No;
                };
                self.open_document(cx, &open);
            }
            Msg::Select(TabId::Doc(id)) if self.docs.iter().any(|tab| tab.id == id) => {
                self.hidden = false;
                self.show(Shown::Doc(id));
                if let Some(tab) = self.viewing() {
                    tab.settled.set(false);
                    Self::focus_after_frame(cx, tab.focus.clone());
                }
            }
            Msg::Select(TabId::Chat(child)) if w.tab(&child).is_some() => {
                self.hidden = false;
                self.show(Shown::Chat);
                if child != w.active {
                    features::select_side(cx, w.parent.model.id().clone(), child);
                } else {
                    Self::focus(cx, w.active_pane(), &w.active);
                }
            }
            Msg::Close(TabId::Doc(id)) => self.close_document(cx, w, id),
            Msg::Close(TabId::Chat(thread)) => {
                self.close_chat(cx, w, thread, false);
            }
            Msg::Archive(thread) => self.close_chat(cx, w, thread, true),
            Msg::CloseSelected if w.on_child() => {
                self.close_chat(cx, w, w.active.clone(), false);
            }
            Msg::CloseDecided(thread, accepted)
                if self
                    .close_pending
                    .as_ref()
                    .is_some_and(|pending| pending.thread == thread) =>
            {
                let Some(pending) = self.close_pending.take() else {
                    return Rebuild::No;
                };
                // A rejected send can bring input back while the dialog owns the keys: the
                // chat closes only for what the dialog said it would lose.
                if accepted
                    && let Some(pane) = w
                        .tab(&thread)
                        .filter(|pane| closable(pane, pending.archive))
                    && losses(pane, pending.archive, cx)
                        .iter()
                        .all(|loss| pending.losses.contains(loss))
                {
                    Self::commit_close(cx, w, thread, pending.archive);
                }
            }
            Msg::FocusParent => {
                self.show(Shown::Chat);
                Self::focus(cx, &w.parent, &w.active);
            }
            Msg::FocusChild => {
                if let Some(child) = w.child() {
                    self.show(Shown::Chat);
                    self.hidden = false;
                    Self::focus(cx, child, &w.active);
                }
            }
            Msg::FocusSidebarContent if w.on_child() || self.chooser().is_some() => {
                self.hidden = true;
                self.leave_chooser();
                Self::focus(cx, &w.parent, &w.active);
            }
            Msg::FocusSidebarContent if w.child.is_some() => {
                self.hidden = false;
                Self::focus(cx, w.child().unwrap_or(&w.parent), &w.active);
            }
            Msg::FocusSidebarContent | Msg::FocusTabs if self.width >= SPLIT_AT => {
                self.open_chooser(cx, w);
            }
            Msg::DismissChooser if self.leave_chooser() => {
                Self::focus(cx, w.child().unwrap_or(&w.parent), &w.active);
            }
            Msg::Choose(chooser::SideChoice::Files, _) => return Rebuild::No,
            Msg::Choose(chooser::SideChoice::File(file), keyboard) if self.chooser().is_some() => {
                if keyboard {
                    read::<PaneActivationGuard, _>(cx).arm(PaneActivationKey::Enter);
                }
                // The chooser opens the file itself: the coordinates a link carried stay with it.
                let mut file = *file;
                file.location = None;
                self.open_document(cx, &Open::new(w.parent.model.id().clone(), file));
            }
            Msg::Choose(choice, keyboard)
                if self.chooser().is_some()
                    && !w.on_child()
                    && w.parent.model.has_turn_history() =>
            {
                if keyboard {
                    read::<PaneActivationGuard, _>(cx).arm(PaneActivationKey::Enter);
                }
                let parent = w.parent.model.id().clone();
                match choice {
                    chooser::SideChoice::Create => features::create_side(cx, parent),
                    chooser::SideChoice::Open(child) if w.tab(&child).is_some() => {
                        features::select_side(cx, parent, child);
                    }
                    chooser::SideChoice::Open(child) if w.has_saved(&child) => {
                        features::open_saved_side(cx, parent, child);
                    }
                    chooser::SideChoice::Retry => features::refresh_saved_side(cx, parent),
                    chooser::SideChoice::Open(_)
                    | chooser::SideChoice::File(_)
                    | chooser::SideChoice::Files => return Rebuild::No,
                }
            }
            Msg::StepTab(step) => return Self::step_tab(w, cx, step),
            Msg::StepFocusedTab(step) if w.on_child() || self.tabs_focus.has_primary_focus() => {
                return Self::step_tab(w, cx, step);
            }
            Msg::Hide if w.on_child() || self.chooser().is_some() => {
                self.hidden = true;
                self.leave_chooser();
                Self::focus(cx, &w.parent, &w.active);
            }
            Msg::Zoom if !self.hidden && self.width >= SPLIT_AT => self.zoom = !self.zoom,
            Msg::Step(delta) if self.keyboard_resize() => {
                self.set_child_width(self.child_width() - delta);
            }
            Msg::Nudge(direction) if self.docked(w) && w.on_child() => {
                let step = (self.width.saturating_mul(2).saturating_add(50) / 100).max(1);
                let before = self.child_width();
                self.set_child_width(before - direction * step);
                self.save_width(before, cx);
            }
            Msg::Share(percent) if self.docked(w) => {
                let side = if w.on_child() { percent } else { 100 - percent };
                let before = self.child_width();
                self.set_child_width(((self.width - 1) * i32::from(side) + 99) / 100);
                self.save_width(before, cx);
            }
            Msg::Resize if self.docked(w) && self.resize.is_none() => {
                self.resize = Some(Resize::Keyboard(self.child_width()));
                self.resize_focus.request_focus();
            }
            Msg::FinishResize if self.keyboard_resize() => {
                if let Some(Resize::Keyboard(before)) = self.resize.take() {
                    self.save_width(before, cx);
                }
                composer_node(&w.active_pane().ui).request_focus();
            }
            Msg::DividerDown(column) if self.docked(w) && self.resize.is_none() => {
                if let [left, right] = self.split.sizes().as_slice()
                    && left + right + 1 == self.width
                    && column == *left
                {
                    self.resize = Some(Resize::Pointer(*right));
                }
                return Rebuild::No;
            }
            Msg::DividerUp if matches!(self.resize, Some(Resize::Pointer(_))) => {
                if let Some(Resize::Pointer(before)) = self.resize.take()
                    && self.wide()
                {
                    self.save_width(before, cx);
                }
                return Rebuild::No;
            }
            _ => return Rebuild::No,
        }
        Rebuild::Yes
    }

    fn build(&self, w: &Dock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let wide = self.docked(w);
        let on_child = w.on_child();
        let resize = self.keyboard_resize();
        let at_chat = matches!(self.shown, Shown::Chat);
        let parent = self.pane(
            cx,
            &w.parent,
            &self.parent_key,
            !on_child,
            Msg::FocusParent,
            resize && !on_child,
        );
        let child = w.child().map(|child| {
            self.pane(
                cx,
                child,
                &self.child_key,
                on_child && at_chat,
                Msg::FocusChild,
                resize && on_child,
            )
        });
        // The chooser has room in the dock only; a document has it in either layout.
        let over = match &self.shown {
            Shown::Chooser(chooser) if wide => Some(chooser.view(w, cx)),
            Shown::Doc(_) => self.viewing().map(|tab| document(cx, tab, &w.cwd)),
            _ => None,
        };
        let shown: AnyWidget = if wide {
            let strip = side_tabs::view(
                cx,
                &self.tabs_focus,
                &w.tabs,
                &self.docs,
                match self.shown {
                    Shown::Doc(id) => Some(TabId::Doc(id)),
                    _ => w.child().map(|child| TabId::Chat(child.model.id().clone())),
                },
            );
            let side = Column::new().child(strip).child(Expanded::new(
                1,
                layers([(over.is_none(), child), (true, over)]),
            ));
            let mut split = SplitView::new([
                SplitPane::new(parent).min_size(PARENT_MIN),
                SplitPane::new(side).min_size(CHILD_MIN),
            ])
            .controller(&self.split);
            if self.close_pending.is_some() {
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
        } else {
            let alone = over.is_none();
            layers([
                (alone && !on_child, Some(parent)),
                (alone && on_child, child),
                (true, over),
            ])
        };
        let sampled = self.width;
        let tell = cx.local_sender();
        let sample = tell.clone();
        let measure = LayoutBuilder::new(move |_, room| {
            if room.max_width != sampled {
                sample(Msg::Width(room.max_width));
            }
            SizedBox::shrink().into()
        });
        // Every open tab reads its file for as long as it is open, shown or not.
        let shown = self.docs.iter().fold(
            Stack::new()
                .fit(StackFit::Expand)
                .child(measure)
                .child(shown),
            |stack, tab| {
                stack.child(
                    features::document_watch(tab.source.clone()).with_key(Key::value(tab.id)),
                )
            },
        );
        let keymap = crate::keymap::keymap(cx);
        let keys = ACTIONS
            .iter()
            .flat_map(|(action, msg)| {
                crate::keymap::bindings(&keymap, *action, &cx.send(msg.clone()))
            })
            .collect();
        let activation = read::<PaneActivationGuard, _>(cx);
        let arm = activation.clone();
        let shown = Focus::new(AbsorbPointer::new().absorbing(resize).child(shown))
            .focus_node(self.resize_focus.clone())
            .skip_traversal(true)
            .on_key_event(move |node, press| {
                if !resize || !node.has_primary_focus() {
                    return KeyEventResult::Ignored;
                }
                if let Some(action) = resize_key(&press) {
                    tell(match action {
                        ResizeKey::Finish(activation) => {
                            arm.arm(activation);
                            Msg::FinishResize
                        }
                        ResizeKey::Step(delta) => Msg::Step(delta),
                    });
                }
                KeyEventResult::Handled
            });
        let shown = KeyBindings::new(crate::keymap::first_of_each(keys), shown);
        let resize_focus = self.resize_focus.clone();
        InputListener::with_raw_key_repeats(shown, move |event| {
            if matches!(event, InputEvent::Focus(false)) {
                activation.clear();
            }
            resize
                && (matches!(event, InputEvent::Paste(_))
                    || matches!(event, InputEvent::Key(key)
                        if resize_focus.has_primary_focus() && PaneActivationKey::repeats(key)))
        })
        .into()
    }
}

/// The question before a side chat is closed or archived: Cancel (first) and the verb. It
/// closes with the answer; Escape and a click outside answer none, which is no.
#[derive(Clone, PartialEq)]
struct ConfirmClose {
    name: Option<Str>,
    losses: Vec<&'static str>,
    archive: bool,
    on_decision: Handler<bool>,
}

struct ConfirmCloseState {
    on_decision: Option<Handler<bool>>,
    buttons: FocusNode,
}

impl StatefulWidget for ConfirmClose {
    type State = ConfirmCloseState;

    fn create_state(&self) -> Self::State {
        ConfirmCloseState {
            on_decision: Some(self.on_decision.clone()),
            buttons: FocusNode::new(),
        }
    }
}

impl_widget!(stateful eq ConfirmClose);

impl ConfirmCloseState {
    fn decide(&mut self, cx: &mut Cx<'_, Self>, close: bool) {
        if let Some(on_decision) = self.on_decision.take() {
            cx.emit(&on_decision, close);
        }
    }

    fn button(cx: &mut Cx<'_, Self>, label: &'static str, close: bool) -> AnyWidget {
        let guard = read::<PaneActivationGuard, _>(cx);
        let decide = cx.local_sender();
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
        .autofocus(!close)
        .behavior(HitTestBehavior::Opaque)
        .on_tap(cx.map(move |_| close))
        .on_key_event(move |node, press| {
            if let Some(right) = horizontal_focus(&press) {
                if right {
                    node.next_focus();
                } else {
                    node.previous_focus();
                }
                return KeyEventResult::Handled;
            }
            let Some(key @ (PaneActivationKey::Enter | PaneActivationKey::Escape)) =
                PaneActivationKey::of_press(&press)
            else {
                return KeyEventResult::Ignored;
            };
            guard.arm(key);
            decide(close && key == PaneActivationKey::Enter);
            KeyEventResult::Handled
        });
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
        self.decide(cx, close);
        close_dialog(cx, Some(close));
        Rebuild::No
    }

    /// Escape and a click outside end the dialog without an answer, which is no.
    fn dispose_with(&mut self, cx: &mut Cx<'_, Self>) {
        self.buttons.dispose();
        self.decide(cx, false);
    }

    fn build(&self, w: &ConfirmClose, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let words = super::strings::of(cx);
        let verb = if w.archive {
            words.side_archive
        } else {
            words.side_close
        };
        let actions = Focus::new(
            Row::new()
                .main_axis_size(MainAxisSize::Min)
                .child(Self::button(cx, words.side_close_cancel, false))
                .child(Self::button(cx, verb, true)),
        )
        .focus_node(self.buttons.clone())
        .skip_traversal(true);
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
        let dialog = Dialog::new(body.child(actions)).title(title);
        let buttons = self.buttons.clone();
        InputListener::with_raw_key_repeats(dialog, move |event| {
            matches!(event, InputEvent::Key(key)
                if buttons.has_focus() && PaneActivationKey::repeats(key))
        })
        .into()
    }
}
