//! What the reader's selection does in the transcript (oracle `transcript_view/selection.rs`,
//! `input.rs`): rtwk's `SelectionArea` owns the gestures (a drag, a double and a triple click,
//! the highlight, the clear key) and tells what a release copied; [`Selectable`] configures it
//! (the highlight is REVERSED over the cell's own style) and answers:
//! - what a release copied becomes the app's clipboard ask (`copy_on_release`, `on_copy`), or
//!   X11's PRIMARY where the host has one (one press owns one publication);
//! - a right click copies what is selected, as Ctrl+C does (`page_actions::selection`);
//! - once a copy it asked for is confirmed the selection goes
//!   (`tui.copy_on_select_clear_selection`) and Enter's copy takes the list back to its end
//!   (the job's `Completion`, carried by `Shown`);
//! - a click on a link opens it (Ctrl or Super also), unless a mode reads the rows.
//!
//! The range is the area's: its controller is `modes.area`, which the page's keys read too.

use std::rc::Rc;
use std::sync::Arc;

use rtwk::binding::InputListener;
use rtwk::foundation::{ChangeNotifier, Listenable, ListenableBuilder, Listening};
use rtwk::gestures::{
    Listener, MouseTracker, PointerEvent, RenderExcludeSelection, SelectionArea, SelectionPoint,
};
use rtwk::navigation::Route;
use rtwk::provider::{Provider, read, select, watch};
use rtwk::render::Pen;
use rtwk::scroll::ScrollNotification;
use rtwk::style::{Attrs, Style};
use rtwk::{
    AnyWidget, Cx, LayoutBuilder, NotificationListener, Rebuild, State, StatefulWidget,
    impl_widget, map_static,
};
use rtwk_core::input::{InputEvent, Mods};
use rtwk_render::HitTestResult;
use rtwk_rich::markdown::MarkdownLinkTap;

use codex_tui_core::app::effects::{CopyStatus, PrimaryOwner};
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::app::{RequestQueue, SessionSlice};
use codex_tui_core::threads::ThreadModel;

use super::modes::{Mode, TranscriptModes};
use super::plan::Plan;
use super::rows::TextGeneration;
use crate::app::copy::{CopyJob, Shown};
use crate::pages::session::intents::Held;
use crate::pages::session::page_actions;
use crate::pages::session::thread_ui::ThreadUi;
use crate::widgets::markdown::LinkTaps;

/// The button a right click is in a `PointerEvent`.
const RIGHT_BUTTON: u8 = 2;

/// `child` (the transcript's list) as the reader selects in it.
#[derive(Clone)]
pub struct Selectable {
    pub ui: Rc<ThreadUi>,
    pub modes: TranscriptModes,
    pub child: AnyWidget,
}

impl PartialEq for Selectable {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.modes == other.modes && self.child == other.child
    }
}

impl_widget!(stateful eq Selectable);

#[derive(Clone)]
pub enum Msg {
    /// A release copied what its press selected: the text of it.
    Copied(String),
    Press(PointerEvent),
    Drag(PointerEvent),
    Release(PointerEvent),
    /// Pointer release after `SelectionArea` has finished processing `MouseKind::Up`.
    AfterRelease(PointerEvent),
    /// The wheel, or a scroll of any kind: a press waiting to end where it began, or to open a
    /// link, is let go.
    Scrolled,
    Link(MarkdownLinkTap),
    /// The area was told of a click that selected nothing, on text.
    Clicked,
    /// The range or the mode changed: what was published to PRIMARY is no longer what is held.
    Changed,
    /// Disclosures, folded-run reveals, or retained snapshots changed: rebuild `ListView`'s
    /// `region_text` so cached item lengths stay in sync.
    TextChanged,
    /// The terminal lost focus: drop any held clicked point.
    FocusLost,
    /// The terminal resized: drop any held clicked point and measure the transcript width.
    Resized,
}

#[derive(Default)]
pub struct SelectableState {
    /// The newest answer of a copy this host has taken in: an older one is none of its business.
    answered: Option<u64>,
    mounted: bool,
    /// The epoch of a left press that may end in a copy to PRIMARY: X11's selection belongs to
    /// one press, and any keyboard range change retires it.
    primary_epoch: Option<u64>,
    /// The PRIMARY publication of the range held and its epoch: its token lives until the range
    /// goes or retires.
    published: Option<(u64, Arc<()>)>,
    /// Where a left press started with no range held; a release there leaves none.
    empty_press: Option<(i32, i32)>,
    /// Where the latest primary press began, to detect backwards drags on release.
    drag_origin: Option<(i32, i32)>,
    /// Whether that press may open a link when released.
    link_press: bool,
    /// Where a press that may leave a point to hold was (a plain click, the mode reading).
    point_press: Option<(i32, i32)>,
    /// The native Text callback comes after the pointer event's listeners.
    link_released: bool,
    /// `MouseTracker::presses()` count of the most recent left-button press in Find mode, so
    /// `Msg::Changed` can distinguish manual left-mouse selections from Find's own `select_between`
    /// and from middle-click.
    find_left_press: Option<u64>,
    /// Multi-click tracking (1 = char, 2 = word, 3 = line) for Select mode unit preservation.
    click_at: Option<(i32, i32)>,
    click_time: Option<std::time::Duration>,
    click_count: u8,
    /// True while a left `Shift+click` in select mode is extending an active keyboard mark.
    shift_select_click: bool,
    watching: Option<Listening>,
    text_listening: Option<Listening>,
    text_gen: u64,
    scrolled: Rc<ChangeNotifier>,
    scrolled_listening: Option<Listening>,
    focus_lost: Rc<ChangeNotifier>,
    focus_lost_listening: Option<Listening>,
    resized: Rc<ChangeNotifier>,
    resized_listening: Option<Listening>,
}

impl StatefulWidget for Selectable {
    type State = SelectableState;

    fn create_state(&self) -> SelectableState {
        SelectableState::default()
    }
}

impl State for SelectableState {
    type Widget = Selectable;
    type Msg = Msg;

    fn init_state(&mut self, w: &Selectable, cx: &mut Cx<'_, Self>) {
        self.watch(w, cx);
        self.scrolled_listening = Some(Listening::new(cx, self.scrolled.clone(), Msg::Scrolled));
        self.focus_lost_listening =
            Some(Listening::new(cx, self.focus_lost.clone(), Msg::FocusLost));
        self.resized_listening = Some(Listening::new(cx, self.resized.clone(), Msg::Resized));
        measure_width(w, cx);
    }

    fn did_update_widget(&mut self, old: &Selectable, w: &Selectable, cx: &mut Cx<'_, Self>) {
        if old.modes != w.modes {
            self.unwatch();
            self.watch(w, cx);
        }
    }

    fn dispose(&mut self) {
        self.unwatch();
        if let Some(listening) = self.scrolled_listening.take() {
            listening.cancel();
        }
        if let Some(listening) = self.focus_lost_listening.take() {
            listening.cancel();
        }
        if let Some(listening) = self.resized_listening.take() {
            listening.cancel();
        }
    }

    /// The copy the host confirmed lets the selection go and takes the list back to its end, as
    /// the job asked, if the reader is still where it was asked (a page covered by a request or
    /// a route has let it go); a feedback older than this host is not its own.
    fn did_change_dependencies(&mut self, w: &Selectable, cx: &mut Cx<'_, Self>) {
        // a transcript shown with no copy log (the pager over a document) has no feedback
        let shown = Provider::<Shown>::maybe_of(cx, true);
        if !self.in_front(cx, true) {
            w.modes.retire();
        }
        // a pane that is not the active one holds no point: the click that makes it so is no
        // click on its text
        let thread = read::<ThreadModel, _>(cx).id().clone();
        if !select::<SessionSlice, bool, _>(cx, move |s| s.active.as_ref() == Some(&thread)) {
            self.point_press = None;
            w.modes.point.set_value(None);
        }
        let first = !std::mem::replace(&mut self.mounted, true);
        let Some(feedback) = shown.as_ref().and_then(|shown| shown.0.as_ref()) else {
            return;
        };
        if self.answered == Some(feedback.version) {
            return;
        }
        self.answered = Some(feedback.version);
        if first
            || feedback.result != Ok(CopyStatus::Confirmed)
            || feedback.completion.epoch != w.modes.epoch()
        {
            return;
        }
        if let Some(copied) = &feedback.completion.clear
            && w.modes.area.text() == **copied
        {
            if w.modes.mode.value() == Mode::Select {
                w.modes.select.clear_mark(&w.modes.area);
            } else {
                w.modes.area.clear();
            }
        }
        if feedback.completion.follow {
            w.ui.follow.jump_to_latest();
        }
    }

    fn update(&mut self, msg: Msg, w: &Selectable, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            Msg::Copied(text) => self.copied(w, cx, text),
            Msg::Press(press) if press.button == RIGHT_BUTTON => {
                page_actions::selection(&w.modes, cx, Held::Copy);
            }
            Msg::Press(press) => self.pressed(w, cx, &press),
            Msg::Drag(drag) => {
                // a drag is no click on a link
                if drag.button == 0 {
                    self.link_press = false;
                    self.point_press = None;
                }
            }
            Msg::Release(release) => self.released(w, cx, &release),
            Msg::AfterRelease(release) => {
                if release.button == 0
                    && std::mem::take(&mut self.shift_select_click)
                    && w.modes.mode.value() == Mode::Select
                {
                    w.modes
                        .select
                        .fix_shift_click(&w.modes.area, &w.ui.follow.list());
                }
            }
            Msg::Scrolled => {
                if let Some(listening) = &self.scrolled_listening {
                    listening.handled();
                }
                // what is under the cursor is no longer what was pressed
                w.modes.retire();
                self.empty_press = None;
                self.drag_origin = None;
                w.modes.set_backwards_drag(false);
                self.link_press = false;
                self.link_released = false;
                self.point_press = None;
                w.modes.point.set_value(None);
            }
            Msg::Link(link) => {
                if std::mem::take(&mut self.link_released) && self.reading(w, cx) {
                    if let Some(target) = parse_thread_link(&link.destination) {
                        let hs = read::<crate::app::view::Hs, _>(cx);
                        cx.emit(&hs.open_thread, target);
                    } else {
                        let thread = read::<ThreadModel, _>(cx).id().clone();
                        crate::features::open_transcript_link(cx, thread, link.destination);
                    }
                }
            }
            Msg::Clicked => {
                if let Some(at) = self.point_press.take() {
                    hold_clicked_point(w, cx, at);
                }
            }
            Msg::Changed => {
                if let Some(listening) = &self.watching {
                    listening.handled();
                }
                if !w.modes.area.has_selection() {
                    w.modes.find.manual_selection.set_value(false);
                } else if w.modes.mode.value() == Mode::Find
                    && self.find_left_press.is_some()
                    && MouseTracker::of(cx).map(|m| m.presses()) == self.find_left_press
                {
                    w.modes.find.manual_selection.set_value(true);
                }
                if !w.modes.area.has_selection()
                    || self
                        .published
                        .as_ref()
                        .is_some_and(|(epoch, _)| *epoch != w.modes.epoch())
                {
                    self.published = None;
                }
                // a range at the end holds the rows it is read in: what the thread brings after
                // them waits until the reader goes on (the range may go before that)
                let follow = &w.ui.follow;
                if w.modes.area.has_selection()
                    && follow.at_tail()
                    && follow.held().is_none()
                    && let Some(last) = read::<Plan, _>(cx).rows.last()
                {
                    follow.hold(last.key());
                }
            }
            Msg::TextChanged => {
                if let Some(listening) = &self.text_listening {
                    listening.handled();
                }
                self.text_gen = self.text_gen.wrapping_add(1);
                let text_laid = w.modes.text_laid.clone();
                let _ = cx.request_viewport(
                    |viewport| viewport.has_current_layout_size(),
                    cx.callback_with(move |_, _: bool, _| {
                        text_laid.notify_listeners();
                        Rebuild::No
                    }),
                );
                return Rebuild::Yes;
            }
            Msg::FocusLost => {
                if let Some(listening) = &self.focus_lost_listening {
                    listening.handled();
                }
                w.modes.point.set_value(None);
            }
            Msg::Resized => {
                if let Some(listening) = &self.resized_listening {
                    listening.handled();
                }
                w.modes.point.set_value(None);
                measure_width(w, cx);
            }
        }
        Rebuild::No
    }

    fn build(&self, w: &Selectable, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let settings = watch::<TuiSettings, _>(cx);
        let copy_on_release = settings.copy_on_select || settings.primary_selection;
        // The rows see the release before the area does: a drag that came back to its first cell
        // selects nothing in the oracle, so the range goes before the area copies it.
        let child: AnyWidget = Provider::value(TextGeneration(self.text_gen))
            .child(w.child.clone())
            .into();
        let rows = Listener::new()
            .on_pointer_up(map_static!(cx, PointerEvent => Msg, Msg::Release))
            .child(child);
        let rows = NotificationListener::<ScrollNotification>::new(rows).on_notification({
            let scrolled = self.scrolled.clone();
            move |_| {
                scrolled.notify_listeners();
                false
            }
        });
        let rows: AnyWidget = Provider::value(LinkTaps(map_static!(
            cx,
            MarkdownLinkTap => Msg,
            Msg::Link
        )))
        .child(rows)
        .into();
        let (controller, mode) = (w.modes.area.clone(), w.modes.mode.clone());
        let on_copy = map_static!(cx, String => Msg, Msg::Copied);
        let clicked = map_static!(cx, SelectionPoint => Msg, |_| Msg::Clicked);
        // the area's clear key (Esc) is the mode's while one reads: Find's back to the latest
        // row, select mode's clearing of its mark
        let area = ListenableBuilder::new(mode.clone(), move |_, _| {
            let area = SelectionArea::new(rows.clone())
                // the oracle draws the selection REVERSED over the cell's own style
                .style(Style::new().attrs(Attrs::REVERSE).pen())
                .keyboard(true)
                .caret_pen(Pen::new().attrs(Attrs::BOLD | Attrs::UNDERLINE | Attrs::REVERSE))
                .controller(controller.clone())
                .copy_on_release(copy_on_release)
                .on_copy(on_copy.clone())
                .on_press(clicked.clone());
            if mode.value() == Mode::Reading {
                area.into()
            } else {
                area.clear_key(None).into()
            }
        });
        let reader = Listener::new()
            .on_pointer_down(map_static!(cx, PointerEvent => Msg, Msg::Press))
            .on_pointer_move(map_static!(cx, PointerEvent => Msg, Msg::Drag))
            .on_pointer_up(map_static!(cx, PointerEvent => Msg, Msg::AfterRelease))
            .child(area);
        // a clicked point does not outlast the window's focus or a resize
        let focus_lost = self.focus_lost.clone();
        let resized = self.resized.clone();
        let reader: AnyWidget = InputListener::new(reader, move |event| {
            match event {
                InputEvent::Focus(false) => {
                    focus_lost.notify_listeners();
                }
                InputEvent::Resize { .. } => {
                    resized.notify_listeners();
                }
                _ => {}
            }
            false
        })
        .into();
        let modes = w.modes.clone();
        LayoutBuilder::new(move |_, bounds| {
            WidthTracker {
                width: bounds.max_width,
                modes: modes.clone(),
                child: reader.clone(),
            }
            .into()
        })
        .into()
    }
}

impl SelectableState {
    fn watch(&mut self, w: &Selectable, cx: &mut Cx<'_, Self>) {
        let held: Rc<dyn Listenable> = Rc::new(super::modes::Held(w.modes.area.clone()));
        let sources: Rc<dyn Listenable> = Rc::new(<dyn Listenable>::merge([
            Some(held),
            Some(w.modes.mode.clone()),
            Some(w.modes.retired()),
        ]));
        self.watching = Some(Listening::new(cx, sources, Msg::Changed));
        let text_sources: Rc<dyn Listenable> = Rc::new(<dyn Listenable>::merge([
            Some(w.modes.open.clone() as Rc<dyn Listenable>),
            Some(w.modes.find.disclosed_member.clone() as Rc<dyn Listenable>),
            Some(w.modes.retained.clone() as Rc<dyn Listenable>),
        ]));
        self.text_listening = Some(Listening::new(cx, text_sources, Msg::TextChanged));
    }

    fn unwatch(&mut self) {
        if let Some(listening) = self.watching.take() {
            listening.cancel();
        }
        if let Some(listening) = self.text_listening.take() {
            listening.cancel();
        }
    }

    /// What a release copied: the clipboard's ask, or PRIMARY's where the host has one. Only
    /// the press this transcript saw publishes, and only while its page is the one in front.
    fn copied(&mut self, w: &Selectable, cx: &mut Cx<'_, Self>, text: String) {
        let settings = read::<TuiSettings, _>(cx);
        let held = w.modes.area.has_selection();
        let job = if settings.primary_selection {
            take_native_copy(cx, &text);
            if self.primary_epoch.take() != Some(w.modes.epoch()) || !self.in_front(cx, false) {
                return;
            }
            let token = Arc::new(());
            let owner = PrimaryOwner::new(&token);
            self.published = Some((w.modes.epoch(), token));
            CopyJob::primary(text, &settings, owner, held)
        } else {
            CopyJob::selected(text, false, &settings, held)
        };
        page_actions::copy(cx, &w.modes, job);
    }

    fn pressed(&mut self, w: &Selectable, cx: &mut Cx<'_, Self>, press: &PointerEvent) {
        if press.button != 0 {
            self.find_left_press = None;
            return;
        }
        let now = rtwk::binding::AppBinding::maybe_of(cx)
            .map_or(std::time::Duration::ZERO, |b| b.clock().now());
        let cell = (press.screen_x, press.screen_y);
        let multi = self.click_at == Some(cell)
            && self
                .click_time
                .is_some_and(|prev| now.saturating_sub(prev) < std::time::Duration::from_millis(500));
        self.click_count = if multi {
            self.click_count % 3 + 1
        } else {
            1
        };
        self.click_at = Some(cell);
        self.click_time = Some(now);
        w.modes.select.mouse_unit.set_value(self.click_count);
        w.modes.select.arrow_goal.set_value(None);
        self.find_left_press = (w.modes.mode.value() == Mode::Find)
            .then(|| MouseTracker::of(cx).map(|m| m.presses()))
            .flatten();
        self.shift_select_click = w.modes.mode.value() == Mode::Select
            && press.modifiers.contains(Mods::SHIFT)
            && (w.modes.select.mark.value().is_some()
                || w.modes.select.table_mark.value().is_some());
        w.modes.retire();
        w.modes.point.set_value(None);
        w.modes.set_backwards_drag(false);
        self.drag_origin = Some((press.screen_x, press.screen_y));
        self.published = None;
        self.primary_epoch = (read::<TuiSettings, _>(cx).primary_selection
            && self.in_front(cx, false))
        .then_some(w.modes.epoch());
        self.empty_press =
            (!w.modes.area.has_selection()).then_some((press.screen_x, press.screen_y));
        self.link_press =
            self.empty_press.is_some() && link_modifiers(press.modifiers) && self.reading(w, cx);
        self.link_released = false;
        let thread = read::<ThreadModel, _>(cx).id().clone();
        let active = read::<SessionSlice, _>(cx).active.as_ref() == Some(&thread);
        self.point_press = (self.empty_press.is_some()
            && press.modifiers.is_empty()
            && active
            && self.reading(w, cx))
        .then_some((press.screen_x, press.screen_y));
    }

    fn released(&mut self, w: &Selectable, cx: &mut Cx<'_, Self>, release: &PointerEvent) {
        if release.button != 0 {
            return;
        }
        let at_origin = self
            .empty_press
            .take()
            .is_some_and(|cell| cell == (release.screen_x, release.screen_y));
        let backwards = self
            .drag_origin
            .take()
            .is_some_and(|(ox, oy)| (release.screen_y, release.screen_x) < (oy, ox));
        w.modes.set_backwards_drag(backwards);
        self.link_released = std::mem::take(&mut self.link_press)
            && at_origin
            && link_modifiers(release.modifiers)
            && self.reading(w, cx);
        // a click selected nothing: only a range a drag made is let go (a clear asked of an area
        // that has none would drop the press it is about to tell `on_press` of)
        if at_origin && w.modes.area.has_selection() {
            w.modes.area.clear();
            w.modes.find.manual_selection.set_value(false);
        } else if w.modes.mode.value() == Mode::Find
            && self.find_left_press.is_some()
            && w.modes.area.has_selection()
        {
            w.modes.find.manual_selection.set_value(true);
        }
    }

    /// Whether a mode reads the rows now: Find, select and copy take clicks as theirs.
    fn reading(&self, w: &Selectable, cx: &mut Cx<'_, Self>) -> bool {
        self.in_front(cx, false) && matches!(w.modes.mode.value(), Mode::Reading | Mode::Activity)
    }

    /// Whether the page is the route in front and no request of the thread's covers it.
    fn in_front(&self, cx: &mut Cx<'_, Self>, listen: bool) -> bool {
        let thread = read::<ThreadModel, _>(cx).id().clone();
        Route::is_current_of(cx)
            && !Provider::<RequestQueue>::maybe_of(cx, listen)
                .is_some_and(|queue| queue.entries.iter().any(|entry| entry.key.thread == thread))
    }
}

/// Reports layout width changes from `LayoutBuilder` into `modes.set_width` inside lifecycle
/// hooks (`init_state` / `did_update_widget`), keeping `build` pure.
#[derive(Clone)]
struct WidthTracker {
    width: i32,
    modes: TranscriptModes,
    child: AnyWidget,
}

impl PartialEq for WidthTracker {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.modes == other.modes && self.child == other.child
    }
}

struct WidthTrackerState;

impl StatefulWidget for WidthTracker {
    type State = WidthTrackerState;

    fn create_state(&self) -> WidthTrackerState {
        WidthTrackerState
    }
}

impl_widget!(stateful eq WidthTracker);

impl State for WidthTrackerState {
    type Widget = WidthTracker;
    type Msg = ();

    fn init_state(&mut self, w: &WidthTracker, _: &mut Cx<'_, Self>) {
        if w.width > 0 && w.width < rtwk::layout::UNBOUNDED {
            w.modes.set_width(w.width);
        }
    }

    fn did_update_widget(&mut self, old: &WidthTracker, w: &WidthTracker, _: &mut Cx<'_, Self>) {
        if old.width != w.width && w.width > 0 && w.width < rtwk::layout::UNBOUNDED {
            w.modes.set_width(w.width);
        }
    }

    fn update(&mut self, (): (), _: &WidthTracker, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &WidthTracker, _: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}

/// Records the initial layout width of the transcript surface once laid out.
fn measure_width(w: &Selectable, cx: &mut Cx<'_, SelectableState>) {
    let owner = cx.id();
    let modes = w.modes.clone();
    let _ = cx.request_viewport(
        move |viewport| {
            if !viewport.has_current_layout_size() {
                return false;
            }
            if let Some(surface) = viewport.render_object_of(owner) {
                let width = viewport.render_tree().size(surface).w;
                if width > 0 {
                    modes.set_width(width);
                }
            }
            true
        },
        cx.callback_with(|_, _, _| Rebuild::No),
    );
}

/// A click holds a point only where it was on text. TEMPORARY (`G-new-press-blank`): rtwk's
/// `on_press` tells the point nearest a click on blank cells too, and nothing asks whether the
/// cell pressed is text, so the render tree is asked once the frame is laid out for a selectable
/// under the cell with something in it.
fn hold_clicked_point(w: &Selectable, cx: &mut Cx<'_, SelectableState>, at: (i32, i32)) {
    let owner = cx.id();
    let Some(mouse) = MouseTracker::of(cx) else {
        return;
    };
    let (press, point) = (mouse.presses(), w.modes.point.clone());
    let _ = cx.request_viewport(
        move |viewport| {
            if mouse.presses() != press || !viewport.has_current_layout_size() {
                return false;
            }
            let Some(surface) = viewport.render_object_of(owner) else {
                return false;
            };
            let tree = viewport.render_tree();
            let mut hits = HitTestResult::new();
            tree.hit_test(&mut hits, at.0, at.1);
            let mut selectable = false;
            for (id, x, y) in hits.iter() {
                if id == surface {
                    if selectable {
                        point.set_value(Some(press));
                    }
                    return selectable;
                }
                if tree.get::<RenderExcludeSelection>(id).is_some() {
                    selectable = false;
                } else if let Some(text) = tree.selectable(id) {
                    let (start, end) = text.selectable_range_in(tree, id, x, y);
                    selectable |= start < end;
                }
            }
            false
        },
        cx.callback_with(|_, _, _| Rebuild::No),
    );
}

/// Parses canonical `codex://threads/<uuid>` internal thread navigation links.
fn parse_thread_link(destination: &str) -> Option<codex_tui_core::ids::ThreadId> {
    let id = destination.strip_prefix("codex://threads/")?;
    let bytes = id.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    for (idx, &b) in bytes.iter().enumerate() {
        let is_dash = matches!(idx, 8 | 13 | 18 | 23);
        if is_dash {
            if b != b'-' {
                return None;
            }
        } else if !matches!(b, b'0'..=b'9' | b'a'..=b'f') {
            return None;
        }
    }
    Some(codex_tui_core::ids::ThreadId::new(id))
}

fn link_modifiers(modifiers: Mods) -> bool {
    modifiers.is_empty() || modifiers.contains(Mods::CTRL) || modifiers.contains(Mods::SUPER)
}

/// `SelectionArea` appends its OSC 52 payload just before it calls `on_copy`: the typed host
/// effect takes the copy over, so only that write is taken back, the earlier ones stay.
fn take_native_copy(cx: &Cx<'_, SelectableState>, text: &str) {
    let Some(tracker) = MouseTracker::of(cx) else {
        return;
    };
    let mut queued = tracker.take_clipboard();
    if queued.last().is_some_and(|last| last == text) {
        queued.pop();
    }
    for copy in queued {
        tracker.queue_clipboard(copy);
    }
}
