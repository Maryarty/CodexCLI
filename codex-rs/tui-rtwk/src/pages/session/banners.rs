//! The notices above the composer: the chat's one-line notice (`NoticeLine`),
//! and the backend's banner with its numbered actions and the plain notices
//! under it (`BackendBanners`: the oracle's `bottom_pane/actionable_banner.rs`).
//! Flutter: a `MaterialBanner` with actions and an `onDismissed`; the number
//! keys and Esc reach the page's `Actions` while the composer is empty
//! (`handle_inline_banner_key`), told what is shown through a `BannerController`.

use std::cell::RefCell;
use std::rc::Rc;

use linkify::{LinkFinder, LinkKind};
use rtwk::foundation::ChangeNotifier;
use rtwk::layout::{
    Column, CrossAxisAlignment, EdgeInsets, Flexible, IntrinsicHeight, MainAxisSize, Padding,
    SizedBox,
};
use rtwk::provider::{AsChangeNotifier, Provider, read, select};
use rtwk::render::break_lines;
use rtwk::style::{Attrs, Span, Style};
use rtwk::text::{TextOverflow, TextWrap, segmenter_of};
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
use crate::pages::session::thread_ui::ThreadUi;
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
/// reminder of an occurrence. The page carries it between the number key and the app's answer
/// without reading either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BannerId {
    Backend(BackendId, Ticket),
    /// The reminder (`features::security_setup`): its action is the feature's verb, its dismissal
    /// is the page's (`BannerController::dismissed`).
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

    /// The dismissal of the banner: the app's, or the page's own record of the occurrence, which
    /// the banners listen to.
    pub(crate) fn dismiss<S: 'static>(
        self,
        controller: &BannerController,
        hs: &Hs,
        cx: &mut Cx<'_, S>,
    ) {
        match self {
            BannerId::Backend(backend, ticket) => cx.emit(&hs.dismiss_banner, (backend, ticket)),
            BannerId::Security(occurrence) => controller.dismiss_security(occurrence),
        }
    }
}

/// What the banner shows now, for the page's key handler (updated in lifecycle
/// methods for its actual layout): the numbers it takes and whether Esc dismisses it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BannerKeys {
    pub backend: Option<BannerId>,
    pub actions: usize,
    pub dismissible: bool,
}

/// A resolved banner ready to paint: its id, title/description, hint and numbered action labels.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveChoice {
    id: BannerId,
    title: String,
    description: String,
    hint: BannerHint,
    labels: Vec<String>,
}

impl ActiveChoice {
    fn widget_key(&self) -> Key {
        match self.id {
            BannerId::Backend(_, ticket) => Key::value(ticket),
            BannerId::Security(occurrence) => Key::value(("security", occurrence)),
        }
    }
}

#[derive(Default)]
struct BannerControllerState {
    choice: Option<ActiveChoice>,
    choice_owner: u64,
    keys: BannerKeys,
    keys_owner: u64,
    next_owner: u64,
    /// The newest occurrence of the security reminder the user dismissed (0: none): kept here, so
    /// the dismissal survives the usage banner's replacement and the thread switches.
    dismissed: u64,
}

/// What the page and the banner share: the active banner choice, the layout-clipped key bindings
/// (`keys`), the options cursor (`options`), and the dismissed security reminder occurrence.
/// Owned by `SessionPageScope` and provided via `ChangeNotifierProvider` so descendants read it
/// through `Provider` / `select`.
pub(crate) struct BannerController {
    state: RefCell<BannerControllerState>,
    pub(crate) options: Options,
    notifier: ChangeNotifier,
}

impl AsChangeNotifier for BannerController {
    fn change_notifier(&self) -> &ChangeNotifier {
        &self.notifier
    }
}

impl BannerController {
    pub(crate) fn new() -> Rc<Self> {
        Rc::new(Self {
            state: RefCell::new(BannerControllerState::default()),
            options: Options::new(),
            notifier: ChangeNotifier::new(),
        })
    }

    pub(crate) fn keys(&self) -> BannerKeys {
        self.state.borrow().keys
    }

    /// A banner stands that Esc dismisses: the draft is empty (no paste on its way) and no turn
    /// runs (`dismissible` is the banner's own say).
    pub(crate) fn can_dismiss<S: 'static>(&self, ui: &ThreadUi, cx: &mut Cx<'_, S>) -> bool {
        let keys = self.keys();
        let c = &ui.composer;
        keys.backend.is_some()
            && keys.dismissible
            && c.text.text().is_empty()
            && !c.burst.in_burst()
            && !read::<ThreadModel, _>(cx).task_running()
    }

    pub(crate) fn dismissed(&self) -> u64 {
        self.state.borrow().dismissed
    }

    fn choice(&self) -> Option<ActiveChoice> {
        self.state.borrow().choice.clone()
    }

    fn claim_owner(&self) -> u64 {
        let mut state = self.state.borrow_mut();
        state.next_owner += 1;
        state.next_owner
    }

    fn set_choice(&self, owner: u64, choice: Option<ActiveChoice>) {
        let changed = {
            let mut state = self.state.borrow_mut();
            state.choice_owner = owner;
            let choice_changed = state.choice != choice;
            let keys_changed = choice.is_none() && state.keys != BannerKeys::default();
            if choice_changed {
                state.choice = choice;
            }
            if keys_changed {
                state.keys = BannerKeys::default();
                state.keys_owner = 0;
            }
            choice_changed || keys_changed
        };
        if changed {
            self.notifier.notify_listeners();
        }
    }

    fn set_keys(&self, owner: u64, keys: BannerKeys) {
        let changed = {
            let mut state = self.state.borrow_mut();
            state.keys_owner = owner;
            if state.keys != keys {
                state.keys = keys;
                true
            } else {
                false
            }
        };
        if changed {
            self.notifier.notify_listeners();
        }
    }

    fn clear_keys(&self, owner: u64) {
        let changed = {
            let mut state = self.state.borrow_mut();
            if state.keys_owner == owner {
                state.keys_owner = 0;
                if state.keys != BannerKeys::default() {
                    state.keys = BannerKeys::default();
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if changed {
            self.notifier.notify_listeners();
        }
    }

    fn clear_choice(&self, owner: u64) {
        let changed = {
            let mut state = self.state.borrow_mut();
            if state.choice_owner == owner {
                state.choice_owner = 0;
                let was = state.choice.is_some() || state.keys != BannerKeys::default();
                state.choice = None;
                state.keys = BannerKeys::default();
                state.keys_owner = 0;
                was
            } else {
                false
            }
        };
        if changed {
            self.notifier.notify_listeners();
        }
    }

    fn dismiss_security(&self, occurrence: u64) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let next = state.dismissed.max(occurrence);
            if next != state.dismissed {
                state.dismissed = next;
                true
            } else {
                false
            }
        };
        if changed {
            self.notifier.notify_listeners();
        }
    }

    pub(crate) fn dispose(&self) {
        self.options.dispose();
        self.notifier.dispose();
    }
}

impl std::fmt::Debug for BannerController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.keys().fmt(f)
    }
}

/// The banner of the backend the thread runs on, if one is visible for the
/// model in use, and the backend's plain notice.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BackendBanners;

impl_widget!(stateful eq BackendBanners);

impl StatefulWidget for BackendBanners {
    type State = BackendBannersState;

    fn create_state(&self) -> BackendBannersState {
        let controller = BannerController::new();
        let owner = controller.claim_owner();
        BackendBannersState {
            controller,
            owner,
            notice: None,
        }
    }
}

pub(super) struct BackendBannersState {
    controller: Rc<BannerController>,
    owner: u64,
    notice: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum BannerMsg {
    /// The user chose row `row` of the banner `BannerId` names (a tap).
    Pick(BannerId, usize),
}

impl State for BackendBannersState {
    type Widget = BackendBanners;
    type Msg = BannerMsg;

    fn did_change_dependencies(&mut self, _: &BackendBanners, cx: &mut Cx<'_, Self>) {
        let dismissed = if let Some(controller) = Provider::<BannerController>::maybe_of(cx, false)
        {
            if !Rc::ptr_eq(&self.controller, &controller) {
                self.controller.clear_choice(self.owner);
                self.owner = controller.claim_owner();
                self.controller = controller;
            }
            select::<BannerController, u64, _>(cx, BannerController::dismissed)
        } else {
            self.controller.dismissed()
        };
        let strings = l10n::of(cx);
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
        let (backend_banner, notice) = select::<SessionSlice, _, _>(cx, move |session| {
            (
                session.backend_banners.get(&backend).cloned(),
                session.backend_notices.get(&backend).cloned(),
            )
        });
        let backend_choice = backend_banner
            // the Luna Reserve banner is the focused selector's (`ReserveSelector`)
            .filter(|occurrence| {
                occurrence.is_visible(active_model) && !occurrence.banner.is_reserve()
            })
            .map(|occurrence| {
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
                ActiveChoice {
                    id: BannerId::Backend(backend, occurrence.ticket),
                    title,
                    description,
                    hint: BannerHint::of(!labels.is_empty(), occurrence.is_dismissible()),
                    labels,
                }
            });
        // the reminder shows while no banner of the backend applies and the user has not
        // dismissed this occurrence of it (`show_security_setup`)
        let security = select::<FeatureStates, _, _>(cx, |features| {
            let setup = &features.security_setup;
            setup.notice().map(|notice| {
                let occurrence = setup.occurrence();
                (
                    ActiveChoice {
                        id: BannerId::Security(occurrence),
                        title: notice.title.clone(),
                        description: notice.description.clone(),
                        hint: BannerHint::ChooseOrDismiss,
                        labels: vec![format!("1. {}", notice.action.label)],
                    },
                    occurrence,
                )
            })
        });
        let choice = if running {
            None
        } else if let Some(choice) = backend_choice {
            Some(choice)
        } else {
            security
                .filter(|(_, occurrence)| *occurrence > dismissed)
                .map(|(choice, _)| choice)
        };
        self.notice = notice;
        self.controller.set_choice(self.owner, choice);
    }

    fn dispose(&mut self) {
        self.controller.clear_choice(self.owner);
    }

    fn update(&mut self, msg: BannerMsg, _: &BackendBanners, cx: &mut Cx<'_, Self>) -> Rebuild {
        let BannerMsg::Pick(banner, row) = msg;
        let hs = read::<Hs, _>(cx);
        banner.pick(row, &hs, cx);
        Rebuild::No
    }

    fn build(&self, _: &BackendBanners, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let tokens = theme::Tokens::of(cx);
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        if let Some(choice) = self.controller.choice() {
            let block = banner_block(cx, &self.controller, &tokens, &choice);
            column = column.child(Flexible::new(1, block.with_key(choice.widget_key())));
        }
        if let Some(notice) = &self.notice {
            column = column.child(Text::new(notice.clone()).style(tokens.dim()));
        }
        column.into()
    }
}

/// Carries the layout-clipped [`BannerKeys`] into [`BannerController`] from `State` lifecycle
/// hooks (`init_state`, `did_update_widget`, `dispose`), never from `build` or the `LayoutBuilder`
/// closure.
#[derive(Clone)]
struct BannerKeysHost {
    controller: Rc<BannerController>,
    keys: BannerKeys,
    child: AnyWidget,
}

impl PartialEq for BannerKeysHost {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.controller, &other.controller)
            && self.keys == other.keys
            && self.child == other.child
    }
}

impl_widget!(stateful eq BannerKeysHost);

impl StatefulWidget for BannerKeysHost {
    type State = BannerKeysHostState;

    fn create_state(&self) -> BannerKeysHostState {
        let owner = self.controller.claim_owner();
        BannerKeysHostState {
            controller: self.controller.clone(),
            owner,
        }
    }
}

struct BannerKeysHostState {
    controller: Rc<BannerController>,
    owner: u64,
}

impl State for BannerKeysHostState {
    type Widget = BannerKeysHost;
    type Msg = ();

    fn init_state(&mut self, w: &BannerKeysHost, _cx: &mut Cx<'_, Self>) {
        self.controller.set_keys(self.owner, w.keys);
    }

    fn did_update_widget(
        &mut self,
        old: &BannerKeysHost,
        w: &BannerKeysHost,
        _cx: &mut Cx<'_, Self>,
    ) {
        if !Rc::ptr_eq(&old.controller, &w.controller) {
            self.controller.clear_keys(self.owner);
            self.controller = w.controller.clone();
            self.owner = self.controller.claim_owner();
            self.controller.set_keys(self.owner, w.keys);
        } else if old.keys != w.keys {
            self.controller.set_keys(self.owner, w.keys);
        }
    }

    fn dispose(&mut self) {
        self.controller.clear_keys(self.owner);
    }

    fn build(&self, w: &BannerKeysHost, _cx: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}

/// A banner's block: a blank row above, the header, its numbered actions (a tap picks a row; none:
/// an information banner) and the hint under them (`set_inline_banner`).
fn banner_block(
    cx: &mut Cx<'_, BackendBannersState>,
    controller: &Rc<BannerController>,
    tokens: &theme::Tokens,
    choice: &ActiveChoice,
) -> AnyWidget {
    let words = chat_strings::of(cx);
    let id = choice.id;
    let copy = (choice.title.clone(), choice.description.clone());
    let hint = choice.hint;
    let labels = choice.labels.clone();
    let options = controller
        .options
        .on_accept(cx.map(move |row: usize| BannerMsg::Pick(id, row)));
    let styles = OptionStyles {
        cursor: tokens.accent().attrs(Attrs::BOLD),
        label: Style::new(),
        description: Style::new(),
    };
    let controller = controller.clone();
    let tokens = tokens.clone();
    LayoutBuilder::new(move |cx, constraints| {
        let host = |keys: BannerKeys, child: AnyWidget| -> AnyWidget {
            BannerKeysHost {
                controller: controller.clone(),
                keys,
                child,
            }
            .into()
        };
        let available = usize::try_from(constraints.max_height).unwrap_or_default();
        if available == 0 {
            return host(BannerKeys::default(), SizedBox::shrink().into());
        }
        let (header, header_rows) = header(cx, &copy, &tokens, constraints.max_width, available);
        let columns = constraints.max_width.max(1);
        let segmenter = segmenter_of(cx);
        let option_heights: Vec<_> = labels
            .iter()
            .map(|label| {
                break_lines(&segmenter, &format!("› {label}"), columns, TextWrap::Word)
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
        let keys = BannerKeys {
            backend: Some(id),
            actions: actions.min(9),
            dismissible: matches!(hint, BannerHint::Dismiss | BannerHint::ChooseOrDismiss),
        };
        let hint_rows = available.saturating_sub(header_rows + 3 + desired);
        let hint = (hint_rows > 0).then(|| words.banner_hint(hint)).flatten();
        if actions == 0 {
            if compact {
                return host(keys, header);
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
            return host(keys, block.into());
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
            return host(keys, actions);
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
        host(keys, block.into())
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
        let states = read::<ScreenStates, _>(cx);
        let backend = states.agents.owner_of(thread.id().as_str());
        let Some((backend, occurrence)) = reserve_of(
            &session,
            backend,
            states.chat.status.model.as_deref(),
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
        let (id, model) = select::<ThreadModel, _, _>(cx, |thread| {
            (
                thread.id().clone(),
                thread.screen_slots().chat.model.clone(),
            )
        });
        let place = place_of(cx, &id);
        let backend = place.backend;
        let active = model.as_deref().or(place.status_model.as_deref());
        let occurrence = select::<SessionSlice, _, _>(cx, move |session| {
            session.backend_banners.get(&backend).cloned()
        });
        let Some(banner) = occurrence
            .as_ref()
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
    let room = (width - 4).max(1);
    let rows = |text: &str| -> usize {
        if text.is_empty() {
            0
        } else {
            break_lines(&seg, text, room, TextWrap::Word).len()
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
