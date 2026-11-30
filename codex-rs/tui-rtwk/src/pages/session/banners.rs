//! The notices above the composer: the chat's one-line notice (`NoticeLine`),
//! and the backend's banner with its numbered actions and the plain notices
//! under it (`Banners`: the oracle's `bottom_pane/actionable_banner.rs`).
//!
//! Flutter: a `MaterialBanner` driven by a `ChangeNotifier`-backed
//! `BannerController` owned by `SessionPage` `State` and passed down. The
//! banner's layout visibility is recorded during layout (`LayoutBuilder`) and
//! cleared on unmount (`BannerBlockState::dispose`), so `build` writes nothing.

use std::cell::Cell;
use std::rc::Rc;

use linkify::{LinkFinder, LinkKind};
use rtwk::foundation::{ChangeNotifier, Listenable, VoidCallback};
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, Flexible, IntrinsicHeight, MainAxisSize, Padding,
    SizedBox,
};
use rtwk::provider::{read, select, watch};
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{TextOverflow, segmenter_of};
use rtwk::widgets::Text;
use rtwk::{
    AnyWidget, Cx, Key, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget,
};

use crate::widgets::picker::list::{Columns, Item, List};
use codex_tui_core::app::SessionSlice;
use codex_tui_core::features::FeatureStates;
use codex_tui_core::ids::{BackendId, ThreadId, Ticket};
use codex_tui_core::keymap::actions::{LIST_ACCEPT, LIST_CANCEL};
use codex_tui_core::screens::cells::{ClockFormat, ViewerClock};
use codex_tui_core::screens::status::reset_time;
use codex_tui_core::screens::{ScreenStates, chat};
use codex_tui_core::threads::ThreadModel;

use crate::app::theme;
use crate::app::view::Hs;
use crate::keymap::{keymap, label};
use crate::l10n::strings as l10n;
use crate::pages::session::cells::status::strings as status_strings;
use crate::pages::session::strings as chat_strings;
use crate::widgets::measure;
use crate::widgets::options::{OptionRow, OptionStyles, Options};
use crate::widgets::picker::{Event, Picker};

/// What commands answered before any thread existed (`chat::Model.notes`):
/// the rows a thread's transcript would hold, drawn above the composer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NoticeLine;

impl_widget!(stateless eq NoticeLine);

impl StatelessWidget for NoticeLine {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let notes = select::<ScreenStates, _, _>(cx, |states| states.chat.notes.clone());
        if notes.is_empty() {
            return SizedBox::shrink().into();
        }
        let mut column = Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .main_axis_size(MainAxisSize::Min);
        for note in &notes {
            column = column.child(super::cells::note::NoteCell { note: note.clone() });
        }
        column.into()
    }
}

/// The banner's hint line under its actions (`set_inline_banner`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BannerHint {
    /// `Press a number to choose`
    Choose,
    /// `Press a number to choose · esc to dismiss · type to continue`
    ChooseOrDismiss,
    /// `esc to dismiss · type to continue`
    Dismiss,
    None,
}

impl BannerHint {
    fn of(actions: bool, dismissible: bool) -> Self {
        match (actions, dismissible) {
            (true, false) => Self::Choose,
            (true, true) => Self::ChooseOrDismiss,
            (false, true) => Self::Dismiss,
            (false, false) => Self::None,
        }
    }
}

/// The banner on screen: the backend it is of and its occurrence's ticket, which together are the
/// banner's id (the entity is keyed by the request that raised it), or the security-setup
/// reminder of an occurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BannerId {
    Backend(BackendId, Ticket),
    /// The reminder (`features::security_setup`): its action is the feature's verb, its dismissal
    /// is the controller's (`BannerController::dismissed`).
    Security(u64),
}

impl BannerId {
    /// The pick of the banner's row `row`: the app's, or the feature's verb.
    pub(crate) fn pick<S: 'static>(self, row: usize, hs: &Hs, cx: &mut Cx<'_, S>) {
        match self {
            BannerId::Backend(backend, ticket) => cx.emit(&hs.pick_banner, (backend, ticket, row)),
            BannerId::Security(_) => crate::features::open_security_page(cx, hs),
        }
    }

    /// The dismissal of the banner: the app's, or the controller's own record of the occurrence.
    fn dismiss_on<S: 'static>(self, controller: &BannerController, hs: &Hs, cx: &mut Cx<'_, S>) {
        match self {
            BannerId::Backend(backend, ticket) => {
                cx.emit(&hs.dismiss_banner, (backend, ticket));
            }
            BannerId::Security(occurrence) => {
                controller.dismiss_security(occurrence);
            }
        }
    }

    /// Compat entry for `session_page.rs` while `sp-transcript` holds a claim on it:
    /// delegates directly to [`BannerController`].
    pub(crate) fn dismiss<S: 'static>(
        self,
        gate: &BannerGate,
        hs: &Hs,
        cx: &mut Cx<'_, S>,
    ) -> Rebuild {
        self.dismiss_on(&gate.controller, hs, cx);
        Rebuild::No
    }
}

/// What the banner painted at its last layout pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BannerKeys {
    pub backend: Option<BannerId>,
    pub actions: usize,
    pub dismissible: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BannerLayout {
    id: Option<BannerId>,
    visible: bool,
    actions: usize,
    dismissible: bool,
}

impl BannerLayout {
    fn as_keys(self) -> BannerKeys {
        if self.visible {
            BannerKeys {
                backend: self.id,
                actions: self.actions,
                dismissible: self.dismissible,
            }
        } else {
            BannerKeys::default()
        }
    }
}

/// What keyboard shortcuts the currently painted banner accepts.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisibleBanner {
    pub actions: usize,
    pub dismissible: bool,
}

struct BannerControllerInner {
    options: Options,
    /// The newest occurrence of the security reminder the user dismissed (0: none): kept on the
    /// controller so dismissal survives usage banner replacement and thread switches.
    dismissed: Rc<Cell<u64>>,
    next_mount: Cell<u64>,
    active_mount: Cell<u64>,
    layout: Cell<BannerLayout>,
    keys: Rc<Cell<BannerKeys>>,
    notifier: ChangeNotifier,
}

/// Controller for inline banners (tree §1, §2): owns the option-row cursor,
/// security-reminder dismissal generation, and layout-measured visibility.
/// Owned by `SessionPage` `State` and passed down to [`Banners`].
#[derive(Clone)]
pub(crate) struct BannerController {
    inner: Rc<BannerControllerInner>,
}

impl BannerController {
    pub(crate) fn new() -> Self {
        Self {
            inner: Rc::new(BannerControllerInner {
                options: Options::new(),
                dismissed: Rc::new(Cell::new(0)),
                next_mount: Cell::new(0),
                active_mount: Cell::new(0),
                layout: Cell::new(BannerLayout::default()),
                keys: Rc::new(Cell::new(BannerKeys::default())),
                notifier: ChangeNotifier::new(),
            }),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn dispose(&self) {
        self.inner.options.dispose();
        self.inner.notifier.dispose();
    }

    pub(crate) fn dismissed(&self) -> u64 {
        self.inner.dismissed.get()
    }

    pub(crate) fn dismiss_security(&self, occurrence: u64) {
        let next = self.inner.dismissed.get().max(occurrence);
        if next != self.inner.dismissed.get() {
            self.inner.dismissed.set(next);
            self.inner.notifier.notify_listeners();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn select_option(&self, row: usize) {
        self.inner.options.set(row);
    }

    #[allow(dead_code)]
    pub(crate) fn visible_keys(&self) -> Option<VisibleBanner> {
        let layout = self.inner.layout.get();
        (layout.id.is_some() && layout.visible).then_some(VisibleBanner {
            actions: layout.actions,
            dismissible: layout.dismissible,
        })
    }

    fn claim_mount(&self) -> u64 {
        let token = self.inner.next_mount.get() + 1;
        self.inner.next_mount.set(token);
        self.inner.active_mount.set(token);
        token
    }

    fn release_mount(&self, token: u64) {
        if self.inner.active_mount.get() == token {
            self.inner.active_mount.set(0);
            self.inner.layout.set(BannerLayout::default());
            self.inner.keys.set(BannerKeys::default());
        }
    }

    fn record_layout(&self, token: u64, layout: BannerLayout) {
        if self.inner.active_mount.get() == token {
            self.inner.layout.set(layout);
            self.inner.keys.set(layout.as_keys());
        }
    }

    fn clear_layout(&self, token: u64) {
        self.record_layout(token, BannerLayout::default());
    }

    /// Handles the `PickBanner` intent against live providers and layout visibility.
    #[allow(dead_code)]
    pub(crate) fn pick<S: 'static>(&self, row: usize, cx: &mut Cx<'_, S>, hs: &Hs) {
        let Some(active) = active_banner_from_read(cx, self.dismissed()) else {
            return;
        };
        let layout = self.inner.layout.get();
        if layout.id == Some(active.id)
            && layout.visible
            && row < layout.actions.min(active.actions)
        {
            self.select_option(row);
            active.id.pick(row, hs, cx);
        }
    }

    /// Handles the `DismissBanner` intent against live providers and layout visibility.
    #[allow(dead_code)]
    pub(crate) fn dismiss<S: 'static>(&self, cx: &mut Cx<'_, S>, hs: &Hs) {
        let Some(active) = active_banner_from_read(cx, self.dismissed()) else {
            return;
        };
        let layout = self.inner.layout.get();
        if layout.id == Some(active.id) && layout.visible && active.dismissible {
            active.id.dismiss_on(self, hs, cx);
        }
    }
}

/// Compat wrapper around [`BannerController`] while `session_page.rs`, `session/input.rs`,
/// `session/bottom.rs`, `session/slot.rs`, `session/presets.rs`, and `session/overlay.rs` are
/// held by sibling claims. Delete whole once those callers switch to `BannerController` directly.
#[derive(Clone)]
pub(crate) struct BannerGate {
    pub(crate) controller: BannerController,
    pub(crate) keys: Rc<Cell<BannerKeys>>,
    pub(crate) options: Options,
    pub(crate) dismissed: Rc<Cell<u64>>,
    pub(crate) quick_menu: Rc<Cell<bool>>,
}

impl BannerGate {
    pub(crate) fn new() -> Self {
        let controller = BannerController::new();
        Self {
            keys: controller.inner.keys.clone(),
            options: controller.inner.options.clone(),
            dismissed: controller.inner.dismissed.clone(),
            quick_menu: Rc::new(Cell::new(false)),
            controller,
        }
    }
}

impl PartialEq for BannerGate {
    fn eq(&self, other: &Self) -> bool {
        self.controller == other.controller
    }
}

impl std::fmt::Debug for BannerGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.controller.fmt(f)
    }
}

/// Compat wrapper for `session/bottom.rs` while `sp-transcript` holds a claim on it:
/// delegates directly to [`Banners`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BackendBanners {
    pub(super) gate: BannerGate,
    pub(super) dismissed: u64,
}

impl_widget!(stateless eq BackendBanners);

impl StatelessWidget for BackendBanners {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        Banners {
            controller: self.gate.controller.clone(),
        }
        .into()
    }
}

impl Listenable for BannerController {
    fn add_listener(&self, listener: VoidCallback) {
        self.inner.notifier.add_listener(listener);
    }

    fn remove_listener(&self, listener: &VoidCallback) {
        self.inner.notifier.remove_listener(listener);
    }
}

impl PartialEq for BannerController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl std::fmt::Debug for BannerController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BannerController")
            .field("dismissed", &self.inner.dismissed.get())
            .field("layout", &self.inner.layout.get())
            .finish()
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveBannerMeta {
    id: BannerId,
    actions: usize,
    dismissible: bool,
}

/// Pure lookup of which inline banner is currently eligible to show from live providers.
#[allow(dead_code)]
fn active_banner_from_read<S: 'static>(
    cx: &mut Cx<'_, S>,
    dismissed: u64,
) -> Option<ActiveBannerMeta> {
    let thread = read::<ThreadModel, _>(cx);
    if thread.task_running() {
        return None;
    }
    let session = read::<SessionSlice, _>(cx);
    let states = read::<ScreenStates, _>(cx);
    let backend = states.agents.owner_of(thread.id().as_str());
    let model = thread.screen_slots().chat.model.clone();
    let active_model = model.as_deref().or(states.chat.status.model.as_deref());
    if let Some(occurrence) = session
        .backend_banners
        .get(&backend)
        .filter(|occurrence| occurrence.is_visible(active_model) && !occurrence.banner.is_reserve())
    {
        return Some(ActiveBannerMeta {
            id: BannerId::Backend(backend, occurrence.ticket),
            actions: occurrence.banner.ctas().len().min(9),
            dismissible: occurrence.is_dismissible(),
        });
    }
    let features = read::<FeatureStates, _>(cx);
    let setup = &features.security_setup;
    setup
        .notice()
        .filter(|_| setup.occurrence() > dismissed)
        .map(|_| ActiveBannerMeta {
            id: BannerId::Security(setup.occurrence()),
            actions: 1,
            dismissible: true,
        })
}

/// The banner of the backend the thread runs on, if one is visible for the
/// model in use, and the backend's plain notice (`Banners` in tree §1).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Banners {
    pub(super) controller: BannerController,
}

impl_widget!(stateful eq Banners);

impl StatefulWidget for Banners {
    type State = BannersState;

    fn create_state(&self) -> BannersState {
        BannersState::default()
    }
}

#[derive(Default)]
pub(super) struct BannersState {
    listening: Option<(BannerController, VoidCallback)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum BannerMsg {
    /// The user chose row `row` of the banner `BannerId` names (a tap).
    Pick(BannerId, usize),
    /// The controller changed (e.g. a security reminder was dismissed).
    ControllerChanged,
}

impl BannersState {
    fn listen(&mut self, controller: &BannerController, cx: &mut Cx<'_, Self>) {
        self.unlisten();
        let tell = cx.local_sender();
        let wake: VoidCallback = Rc::new(move || tell(BannerMsg::ControllerChanged));
        controller.add_listener(wake.clone());
        self.listening = Some((controller.clone(), wake));
    }

    fn unlisten(&mut self) {
        if let Some((controller, wake)) = self.listening.take() {
            controller.remove_listener(&wake);
        }
    }
}

impl State for BannersState {
    type Widget = Banners;
    type Msg = BannerMsg;

    fn init_state(&mut self, w: &Banners, cx: &mut Cx<'_, Self>) {
        self.listen(&w.controller, cx);
    }

    fn did_update_widget(&mut self, old: &Banners, w: &Banners, cx: &mut Cx<'_, Self>) {
        if old.controller != w.controller {
            self.listen(&w.controller, cx);
        }
    }

    fn dispose(&mut self) {
        self.unlisten();
    }

    fn update(&mut self, msg: BannerMsg, _: &Banners, cx: &mut Cx<'_, Self>) -> Rebuild {
        match msg {
            BannerMsg::Pick(banner, row) => {
                let hs = read::<Hs, _>(cx);
                banner.pick(row, &hs, cx);
                Rebuild::No
            }
            BannerMsg::ControllerChanged => Rebuild::Yes,
        }
    }

    fn build(&self, widget: &Banners, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = theme::Tokens::of(cx);
        let strings = l10n::of(cx);
        let session = watch::<SessionSlice, _>(cx);
        let reset_words = status_strings::of(cx);
        let (id, model, running) = select::<ThreadModel, _, _>(cx, |thread| {
            (
                thread.id().clone(),
                thread.screen_slots().chat.model.clone(),
                thread.task_running(),
            )
        });
        let place = place_of(cx, &id);
        let backend = place.backend;
        let active_model = model.as_deref().or(place.status_model.as_deref());
        let dismissed = widget.controller.dismissed();
        let security = select::<FeatureStates, _, _>(cx, move |features| {
            let setup = &features.security_setup;
            setup
                .notice()
                .filter(|_| setup.occurrence() > dismissed)
                .map(|notice| (notice.clone(), setup.occurrence()))
        });
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        if !running
            && let Some(occurrence) = session
                .backend_banners
                .get(&backend)
                // the Luna Reserve banner is the focused selector's (`ReserveSelector`)
                .filter(|occurrence| {
                    occurrence.is_visible(active_model) && !occurrence.banner.is_reserve()
                })
        {
            let banner = &occurrence.banner;
            let (title, description) = if banner.reserve_pending(active_model) {
                (
                    strings.chat.usage_limit_title.to_owned(),
                    strings.chat.usage_limit_detail.to_owned(),
                )
            } else {
                let when = reset_when(banner, &place.clock, reset_words);
                (
                    with_time(banner.title(), when.as_deref()),
                    with_time(banner.description(), when.as_deref()),
                )
            };
            let labels: Vec<String> = banner
                .ctas()
                .iter()
                .enumerate()
                .map(|(index, cta)| format!("{}. {}", index + 1, cta.label))
                .collect();
            let id = BannerId::Backend(backend, occurrence.ticket);
            let block = BannerBlock {
                controller: widget.controller.clone(),
                id,
                copy: (title, description),
                hint: BannerHint::of(!labels.is_empty(), occurrence.is_dismissible()),
                labels,
                on_pick: cx.map(move |row: usize| BannerMsg::Pick(id, row)),
            };
            column = column.child(Flexible::new(
                1,
                AnyWidget::from(block).with_key(Key::value(occurrence.ticket)),
            ));
        } else if !running && let Some((notice, occurrence)) = security {
            // the reminder shows while no banner of the backend applies and the user has not
            // dismissed this occurrence of it (`show_security_setup`)
            let id = BannerId::Security(occurrence);
            let block = BannerBlock {
                controller: widget.controller.clone(),
                id,
                copy: (notice.title, notice.description),
                hint: BannerHint::ChooseOrDismiss,
                labels: vec![format!("1. {}", notice.action.label)],
                on_pick: cx.map(move |row: usize| BannerMsg::Pick(id, row)),
            };
            column = column.child(Flexible::new(
                1,
                AnyWidget::from(block).with_key(Key::value(("security", occurrence))),
            ));
        }
        if let Some(notice) = session.backend_notices.get(&backend) {
            column = column.child(Text::new(notice.clone()).style(tokens.dim()));
        }
        column.into()
    }
}

/// Mounted only while an inline banner is active: records what fits during layout,
/// and clears the controller's layout record on unmount (`dispose`), so `build`
/// never mutates state.
#[derive(Clone, PartialEq)]
struct BannerBlock {
    controller: BannerController,
    id: BannerId,
    copy: (String, String),
    hint: BannerHint,
    labels: Vec<String>,
    on_pick: rtwk::Handler<usize>,
}

impl_widget!(stateful eq BannerBlock);

impl StatefulWidget for BannerBlock {
    type State = BannerBlockState;

    fn create_state(&self) -> BannerBlockState {
        BannerBlockState::default()
    }
}

#[derive(Default)]
struct BannerBlockState {
    mounted: Option<(BannerController, u64)>,
}

impl State for BannerBlockState {
    type Widget = BannerBlock;
    type Msg = ();

    fn init_state(&mut self, w: &BannerBlock, _: &mut Cx<'_, Self>) {
        let token = w.controller.claim_mount();
        self.mounted = Some((w.controller.clone(), token));
    }

    fn did_update_widget(&mut self, old: &BannerBlock, w: &BannerBlock, _: &mut Cx<'_, Self>) {
        if old.controller != w.controller {
            if let Some((prev, token)) = self.mounted.take() {
                prev.release_mount(token);
            }
            let token = w.controller.claim_mount();
            self.mounted = Some((w.controller.clone(), token));
        } else if old.id != w.id
            && let Some((_, token)) = self.mounted
        {
            w.controller.clear_layout(token);
        }
    }

    fn dispose(&mut self) {
        if let Some((controller, token)) = self.mounted.take() {
            controller.release_mount(token);
        }
    }

    fn build(&self, w: &BannerBlock, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = theme::Tokens::of(cx);
        let token = self.mounted.as_ref().map_or(0, |(_, token)| *token);
        banner_block(cx, w, token, &tokens)
    }
}

/// A banner's block: a blank row above, the header, its numbered actions (a tap picks a row; none:
/// an information banner) and the hint under them (`set_inline_banner`).
fn banner_block(
    cx: &mut Cx<'_, BannerBlockState>,
    w: &BannerBlock,
    token: u64,
    tokens: &theme::Tokens,
) -> AnyWidget {
    let words = chat_strings::of(cx);
    let options = w.controller.inner.options.on_accept(w.on_pick.clone());
    let styles = OptionStyles {
        cursor: tokens.accent().attrs(Attrs::BOLD),
        label: Style::new(),
        description: Style::new(),
    };
    let controller = w.controller.clone();
    let id = w.id;
    let copy = w.copy.clone();
    let hint = w.hint;
    let labels = w.labels.clone();
    let tokens = tokens.clone();
    LayoutBuilder::new(move |cx, constraints| {
        let available = usize::try_from(constraints.max_height).unwrap_or_default();
        if available == 0 {
            controller.record_layout(
                token,
                BannerLayout {
                    id: Some(id),
                    visible: false,
                    actions: 0,
                    dismissible: false,
                },
            );
            return SizedBox::shrink().into();
        }
        let (header, header_rows) = header(cx, &copy, &tokens, constraints.max_width, available);
        let columns = usize::try_from(constraints.max_width)
            .unwrap_or_default()
            .max(1);
        let segmenter = segmenter_of(cx);
        let option_heights: Vec<_> = labels
            .iter()
            .map(|label| {
                measure::rows(segmenter, &format!("› {label}"), columns)
                    .len()
                    .max(1)
            })
            .collect();
        let desired: usize = option_heights.iter().sum();
        // A clipped banner prioritizes the visible actions over its decorations and heading.
        let compact = available < header_rows + 2 + desired;
        let mut action_rows = 0;
        let actions = option_heights
            .iter()
            .take_while(|&&height| {
                if action_rows >= available {
                    return false;
                }
                action_rows += height;
                true
            })
            .count();
        controller.record_layout(
            token,
            BannerLayout {
                id: Some(id),
                visible: true,
                actions: actions.min(9),
                dismissible: matches!(hint, BannerHint::Dismiss | BannerHint::ChooseOrDismiss),
            },
        );
        let hint_rows = available.saturating_sub(header_rows + 3 + desired);
        let hint = (hint_rows > 0).then(|| words.banner_hint(hint)).flatten();
        if actions == 0 {
            if compact {
                return header;
            }
            // information only: a blank row above and below, the hint two rows under
            let mut block = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(SizedBox::new(None, Some(1), None))
                .child(header);
            if let Some(hint) = hint {
                block = block
                    .child(SizedBox::new(None, Some(1), None))
                    .child(banner_hint(hint, &tokens, hint_rows));
            }
            return block.child(SizedBox::new(None, Some(1), None)).into();
        }
        let rows = Rc::new(
            labels
                .iter()
                .take(actions)
                .cloned()
                .map(|label| OptionRow {
                    label,
                    description: None,
                })
                .collect::<Vec<_>>(),
        );
        let list = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(options.view(rows, styles.clone(), 0));
        let actions: AnyWidget = if compact {
            // A tight viewport gives Options its real room on the first layout.
            SizedBox::new(
                None,
                Some(i32::try_from(action_rows.min(available)).unwrap_or(i32::MAX)),
                Some(list.into()),
            )
            .into()
        } else {
            IntrinsicHeight::new(list).into()
        };
        if compact {
            return actions;
        }
        let mut block = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(SizedBox::new(None, Some(1), None))
            .child(header)
            .child(SizedBox::new(None, Some(1), None))
            .child(actions);
        if let Some(hint) = hint {
            block = block
                .child(SizedBox::new(None, Some(1), None))
                .child(banner_hint(hint, &tokens, hint_rows));
        }
        block.into()
    })
    .into()
}

/// The hint line of the selection view the oracle's banner is (`SelectionView`'s footer hint): two
/// cells in from the left, the whole width to the right.
fn banner_hint(hint: &str, tokens: &theme::Tokens, rows: usize) -> AnyWidget {
    let text: AnyWidget = Text::new(hint.to_owned())
        .style(tokens.dim())
        .max_lines(Some(rows))
        .into();
    Padding::new(EdgeInsets::only(2, 0, 0, 0), text).into()
}

/// The viewer's clock and the host's zone and time, which the banner's `{time}` is read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clock {
    viewer: ViewerClock,
    utc_offset_secs: i32,
    now: i64,
}

/// What the banners draw of the screens' states (a slice, ADR-013): the backend that owns the
/// thread, the model the status line shows and the clock.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    backend: BackendId,
    status_model: Option<String>,
    clock: Clock,
}

fn place_of<S: 'static>(cx: &mut Cx<'_, S>, thread: &ThreadId) -> Place {
    let thread = thread.clone();
    select::<ScreenStates, _, _>(cx, move |states| Place {
        backend: states.agents.owner_of(thread.as_str()),
        status_model: states.chat.status.model.clone(),
        clock: Clock {
            viewer: states.cells.clock,
            utc_offset_secs: states.status.utc_offset_secs,
            now: states.status.now,
        },
    })
}

/// The banner's `{time}`: when the limit resets, in the viewer's clock and zone, with its day
/// when that is not the day of the read (oracle `actionable_banner`, `format_reset_timestamp`).
/// The zone is the host's (`status.utc_offset_secs`) unless the viewer's clock fixes one; a
/// clock the host has not read yet (`now` 0) counts the reset as today.
fn reset_when(
    banner: &chat::Banner,
    clock: &Clock,
    words: &status_strings::Strings,
) -> Option<String> {
    let at = banner.reset_at()?;
    let offset = clock.viewer.utc_offset.unwrap_or(clock.utc_offset_secs);
    let read_at = if clock.now > 0 { clock.now } else { at };
    let clock = clock.viewer;
    let hour24 = clock.format == ClockFormat::TwentyFourHour;
    Some(words.when(&reset_time(at, read_at, offset), hour24))
}

/// `text` with its `{time}` read as `when`; a banner without a reset time keeps it as written.
fn with_time(text: &str, when: Option<&str>) -> String {
    match when {
        Some(when) => text.replace("{time}", when),
        None => text.to_owned(),
    }
}

/// The Luna Reserve banner the selector shows now: the backend of the thread, and its occurrence
/// (visible for the model in use). The oracle shows it as a focused list in place of the composer
/// (`show_selection_view`), not as the inline banner.
pub(super) fn reserve_of<'a>(
    session: &'a SessionSlice,
    backend: BackendId,
    status_model: Option<&str>,
    thread: &ThreadModel,
) -> Option<(BackendId, &'a chat::BannerOccurrence)> {
    let model = thread.screen_slots().chat.model.clone();
    let active = model.as_deref().or(status_model);
    session
        .backend_banners
        .get(&backend)
        .filter(|occurrence| occurrence.banner.is_reserve() && occurrence.is_visible(active))
        .map(|occurrence| (backend, occurrence))
}

/// The Luna Reserve selector: `showModalBottomSheet`'s content (`Picker`) put in the bottom pane
/// where the composer was; the composer's draft is in `UiApp.ui`, so it is back untouched when
/// the selector closes (Esc, a pick: `picker_dismissed`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReserveSelector;

impl_widget!(stateful eq ReserveSelector);

impl StatefulWidget for ReserveSelector {
    type State = ReserveSelectorState;

    fn create_state(&self) -> ReserveSelectorState {
        ReserveSelectorState
    }
}

pub(super) struct ReserveSelectorState;

/// The row of the selector that closes it with no action (`Continue with Luna Reserve`).
const CONTINUE: &str = "continue";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ReserveMsg {
    Event(Event),
}

impl State for ReserveSelectorState {
    type Widget = ReserveSelector;
    type Msg = ReserveMsg;

    fn update(&mut self, msg: ReserveMsg, _: &ReserveSelector, cx: &mut Cx<'_, Self>) -> Rebuild {
        let ReserveMsg::Event(event) = msg;
        let hs = read::<Hs, _>(cx);
        let session = read::<SessionSlice, _>(cx);
        let thread = read::<ThreadModel, _>(cx);
        let place = place_of(cx, thread.id());
        let Some((backend, occurrence)) = reserve_of(
            &session,
            place.backend,
            place.status_model.as_deref(),
            &thread,
        ) else {
            return Rebuild::No;
        };
        let ticket = occurrence.ticket;
        match event {
            // a purchase row opens its page and closes the selector
            Event::Choose(id) => match id.parse::<usize>() {
                Ok(row) => cx.emit(&hs.pick_banner, (backend, ticket, row)),
                Err(_) => cx.emit(&hs.dismiss_banner, (backend, ticket)),
            },
            Event::Cancel => cx.emit(&hs.dismiss_banner, (backend, ticket)),
            _ => {}
        }
        Rebuild::No
    }

    fn build(&self, _: &ReserveSelector, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let strings = l10n::of(cx);
        let words = chat_strings::of(cx);
        let keys = keymap(cx);
        let session = watch::<SessionSlice, _>(cx);
        let (id, model) = select::<ThreadModel, _, _>(cx, |thread| {
            (
                thread.id().clone(),
                thread.screen_slots().chat.model.clone(),
            )
        });
        let place = place_of(cx, &id);
        let backend = place.backend;
        let active = model.as_deref().or(place.status_model.as_deref());
        let Some(banner) = session
            .backend_banners
            .get(&backend)
            .filter(|occurrence| occurrence.banner.is_reserve() && occurrence.is_visible(active))
            .map(|occurrence| &occurrence.banner)
        else {
            return SizedBox::shrink().into();
        };
        let pending = banner.reserve_pending(active);
        let (title, description) = if pending {
            (
                strings.chat.usage_limit_title,
                strings.chat.usage_limit_detail,
            )
        } else {
            (banner.title(), banner.description())
        };
        let mut items: Vec<Item> = banner
            .ctas()
            .into_iter()
            .enumerate()
            .map(|(row, cta)| Item {
                id: row.to_string(),
                name: cta.label,
                ..Item::default()
            })
            .collect();
        // Reserve in use: continuing is a local dismissal next to the purchase rows, and the
        // footer says esc continues working; otherwise the list's standard footer.
        let mut list = List {
            title: Some(title.to_owned()),
            subtitle: Some(description.to_owned()),
            numbered: true,
            panel: true,
            columns: Columns::AutoAllRows,
            hide_description_below: Some(24),
            standard_hint: true,
            banner: true,
            ..List::default()
        };
        if !pending {
            items.push(Item {
                id: CONTINUE.to_owned(),
                name: words.reserve_continue.to_owned(),
                ..Item::default()
            });
            if let (Some(accept), Some(cancel)) =
                (label(&keys, LIST_ACCEPT), label(&keys, LIST_CANCEL))
            {
                list.footer_hint = Some(words.reserve_hint(&accept, &cancel));
            }
        }
        list.items = items;
        Picker::new(Rc::new(list), cx.map(ReserveMsg::Event)).into()
    }
}

/// Two cells in from the left and right (`Insets::tlbr(_, 2, _, 2)`).
fn inset(child: AnyWidget) -> AnyWidget {
    Padding::new(EdgeInsets::symmetric(2, 0), child).into()
}

/// The bold title and the description, wrapped to the room less the inset;
/// more than eight rows keep seven and a dimmed `…` (`BannerContent`).
fn header(
    cx: &mut Cx<'_>,
    (title, description): &(String, String),
    tokens: &theme::Tokens,
    width: i32,
    available: usize,
) -> (AnyWidget, usize) {
    let (bold, plain, dim) = (tokens.bold(), Style::new(), tokens.dim());
    let seg = segmenter_of(cx);
    let room = usize::try_from(width - 4).unwrap_or(1).max(1);
    let rows = |text: &str| -> usize {
        if text.is_empty() {
            0
        } else {
            measure::rows(seg, text, room).len()
        }
    };
    let (title_rows, description_rows) = (rows(title), rows(description));
    let limit = available.min(8);
    let cut = title_rows + description_rows > limit && limit > 1;
    let budget = limit - usize::from(cut);
    let title_shown = title_rows.min(budget);
    let description_shown = description_rows.min(budget - title_shown.min(budget));
    let part = |text: &str, lines: usize, style| -> Option<AnyWidget> {
        (lines > 0).then(|| {
            Text::rich(web_spans(text, style))
                .max_lines(Some(lines))
                .overflow(TextOverflow::Clip)
                .into()
        })
    };
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start);
    for piece in [
        part(title, title_shown, bold),
        part(description, description_shown, plain),
    ]
    .into_iter()
    .flatten()
    {
        column = column.child(piece);
    }
    if cut {
        column = column.child(Text::line("…".to_owned()).style(dim));
    }
    let height = title_shown + description_shown + usize::from(cut);
    (inset(column.into()), height)
}

/// Keep the source copy literal, and give every painted fragment of a web URL its full target.
pub(super) fn web_spans(text: &str, style: Style) -> Vec<Span> {
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
        .spans(text)
        .map(|span| {
            let text = span.as_str();
            let style = if span.kind().is_some()
                && url::Url::parse(text).is_ok_and(|url| {
                    matches!(url.scheme(), "http" | "https") && url.host().is_some()
                }) {
                style.clone().link(text)
            } else {
                style.clone()
            };
            Span::styled(text.to_owned(), style)
        })
        .collect()
}
