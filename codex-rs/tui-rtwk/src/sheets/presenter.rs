//! The request presenter: the one place that opens a dialog for the head of
//! the model's request queue, in the oracle's order (ADR-002). The dialog is shown with rtwk's
//! `AppCx::show_dialog_from` from the kept handle of the `Navigator`'s home
//! (a memo node, see `home_node`), so it is a route of that navigator under
//! the providers; the decision which request is next is made on the model,
//! in `closed` and after each ingested event, never from a provider read in
//! the same flush (G14). The dialog itself is `sheets::approvals`'s.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rtwk::app::AppCx;
use rtwk::app::MemoCx;
use rtwk::app::ViewRoot;
use rtwk::binding::{AppBinding, Timer};
use rtwk::navigation::{Navigator, NavigatorState};
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::ids::RequestKey;
use codex_tui_core::screens::approvals::Prompt;
use codex_tui_core::screens::approvals::order::{Family, to_show};

use crate::app::UiApp;
use crate::sheets;

/// How long an approval waits after the last keystroke in the composer (the oracle's
/// `APPROVAL_PROMPT_TYPING_IDLE_DELAY`): the user who is typing is not handed a prompt a stray
/// `y` could answer.
pub const TYPING_IDLE_DELAY: Duration = Duration::from_secs(1);

static NEXT_HOME_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Where the home left its handles. A replaced home writes its own.
#[derive(Clone, Default)]
pub struct Place(Rc<RefCell<PlaceState>>);

#[derive(Default)]
struct PlaceState {
    root: Option<ViewRoot<UiApp>>,
    navigator: Option<NavigatorState>,
    generation: u64,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Place {
    /// The memo node other presenters use to open their dialogs.
    pub fn get(&self) -> Option<ViewRoot<UiApp>> {
        self.0.borrow().root
    }

    /// Records the home memo node used to open dialogs.
    pub fn set_root(&self, root: Option<ViewRoot<UiApp>>) {
        self.0.borrow_mut().root = root;
    }

    fn attach_navigator(&self, generation: u64, navigator: Option<NavigatorState>) {
        let mut state = self.0.borrow_mut();
        state.generation = generation;
        state.navigator = navigator;
    }

    fn detach_navigator(&self, generation: u64) {
        let mut state = self.0.borrow_mut();
        if state.generation == generation {
            state.navigator = None;
        }
    }

    fn visible_navigator(&self) -> Option<NavigatorState> {
        self.0
            .borrow()
            .navigator
            .as_ref()
            .filter(|nav| nav.mounted() && !nav.can_pop())
            .cloned()
    }
}

/// The clock and the timer of the typing delay: the app's binding (left by the home, which is
/// built inside the app) and the handler that presents again when the delay is over.
#[derive(Default)]
pub struct Delay {
    inner: RefCell<DelayState>,
}

#[derive(Default)]
struct DelayState {
    binding: Option<AppBinding>,
    due: Option<Handler<()>>,
    timer: Option<Timer>,
    generation: u64,
}

impl Drop for Delay {
    fn drop(&mut self) {
        if let Some(timer) = self.inner.get_mut().timer.take() {
            timer.cancel();
        }
    }
}

impl Delay {
    /// The app clock's time (none while the home has not been built).
    fn now(&self) -> Option<Duration> {
        self.inner
            .borrow()
            .binding
            .as_ref()
            .map(|binding| binding.clock().now())
    }

    /// Presents again after `left`, instead of any timer armed before.
    fn arm(&self, left: Duration) {
        let mut inner = self.inner.borrow_mut();
        let (Some(binding), Some(due)) = (inner.binding.clone(), inner.due.clone()) else {
            return;
        };
        if let Some(old) = inner.timer.replace(binding.start_timer(left, due)) {
            old.cancel();
        }
    }

    fn attach(&self, generation: u64, binding: Option<AppBinding>, due: Handler<()>) {
        let mut inner = self.inner.borrow_mut();
        inner.generation = generation;
        inner.binding = binding;
        inner.due = Some(due);
    }

    fn detach(&self, generation: u64) {
        let mut inner = self.inner.borrow_mut();
        if inner.generation == generation {
            if let Some(timer) = inner.timer.take() {
                timer.cancel();
            }
            inner.binding = None;
            inner.due = None;
        }
    }
}

/// The handle the home carries (equal by identity, so the memo keeps its node).
#[derive(Clone, Default)]
pub struct DelayHandle(Rc<Delay>);

impl PartialEq for DelayHandle {
    fn eq(&self, other: &DelayHandle) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the presenter keeps: plain data, UI-only (`UiApp.ui`).
pub struct Presenter {
    place: Place,
    delay: DelayHandle,
    /// The request whose dialog is open.
    shown: Option<RequestKey>,
    /// The last request shown: while it is queued it is not shown again (its
    /// dismissal is still on its way to the model, or its dialog went with a
    /// home that was replaced).
    last: Option<RequestKey>,
    /// `last` closed with `None` while still queued: not retried by
    /// `closed` (that would run at every flush while the place is gone),
    /// but by the next ingested event.
    parked: bool,
    /// The app clock at the last composer keystroke (`typed`).
    last_typed: Option<Duration>,
}

impl Default for Presenter {
    fn default() -> Self {
        Self::new()
    }
}

impl Presenter {
    pub fn new() -> Self {
        Self {
            place: Place::default(),
            delay: DelayHandle::default(),
            shown: None,
            last: None,
            parked: false,
            last_typed: None,
        }
    }

    /// The cell the home leaves its handle in.
    pub fn place(&self) -> Place {
        self.place.clone()
    }

    /// The clock and timer of the typing delay, which the home fills.
    pub fn delay(&self) -> DelayHandle {
        self.delay.clone()
    }

    /// The request whose dialog is open.
    pub fn shown(&self) -> Option<&RequestKey> {
        self.shown.as_ref()
    }

    /// The request to show now, given the queue's `head` and what is
    /// `queued`: none while a dialog is open or when the head is the one
    /// shown last and still queued. The key returned counts as shown.
    pub fn next(
        &mut self,
        head: Option<RequestKey>,
        queued: impl Fn(&RequestKey) -> bool,
    ) -> Option<RequestKey> {
        if self.shown.is_some() {
            return None;
        }
        if self.last.as_ref().is_some_and(|last| !queued(last)) {
            self.last = None;
        }
        let key = head?;
        if self.last.as_ref() == Some(&key) {
            return None;
        }
        self.shown = Some(key.clone());
        self.last = Some(key.clone());
        Some(key)
    }

    /// The dialog of `key` closed with `answer` (`None`: the request left the
    /// queue, the home went, or no dialog could be shown).
    pub fn closed(
        &mut self,
        key: &RequestKey,
        answer: Option<()>,
        queued: impl Fn(&RequestKey) -> bool,
    ) {
        if self.shown.as_ref() == Some(key) {
            self.shown = None;
        }
        if answer.is_none() && queued(key) {
            self.parked = true;
        }
    }

    /// A key reached the composer at `now` (the app clock): approvals wait for the idle delay
    /// after it. The composer owner calls this from the keys the oracle counts as activity
    /// (characters, Backspace, Delete, Enter, Tab without ctrl or alt).
    pub fn typed(&mut self, now: Duration) {
        self.last_typed = self.last_typed.max(Some(now));
    }

    /// How long a request of `family` still waits at `now`, `None` when it may be shown: only an
    /// approval waits (a question or a form is not delayed), and only until the delay since the
    /// last keystroke has passed; the caller arms one timer for the remainder.
    pub fn wait(&self, family: Family, now: Duration) -> Option<Duration> {
        if family != Family::Approval {
            return None;
        }
        let at = self.last_typed?.checked_add(TYPING_IDLE_DELAY)?;
        at.checked_sub(now).filter(|left| !left.is_zero())
    }

    /// An event was ingested: a request parked by a `None` may be tried
    /// again, once.
    pub fn event(&mut self) {
        if std::mem::take(&mut self.parked) {
            self.last = None;
        }
    }
}

/// Shows the head of the queue if no request is open and the home's handle
/// is there; otherwise the request waits in the queue. Called after each
/// ingested event and from `closed`, with the model at hand.
pub fn present(app: &mut UiApp, cx: &mut AppCx<'_, '_, UiApp>) {
    let Some(place) = app.ui.presenter.place.get() else {
        return;
    };
    let requests = app.core.requests();
    // The view on top by the oracle's order (approvals newest first, the rest oldest first, a
    // kind that is not the last one's under it): `approvals::order`.
    let queue: Vec<(RequestKey, Family)> = requests
        .entries
        .iter()
        .map(|request| (request.key.clone(), Family::of(request.prompt.as_deref())))
        .collect();
    let head = to_show(&queue).cloned();
    // An approval waits for the idle delay after the last key of the composer (the oracle's
    // `delayed_approval_requests`): presented again by a timer when it is over.
    let delay = app.ui.presenter.delay.clone();
    if app.ui.presenter.shown.is_none()
        && let Some(family) = head
            .as_ref()
            .and_then(|key| queue.iter().find(|(queued, _)| queued == key))
            .map(|(_, family)| *family)
        && let Some(now) = delay.0.now()
    {
        let active = app.core.session().active.clone();
        if let Some(keyed) = app
            .ui
            .thread_ui
            .get(active.as_ref())
            .composer
            .draft
            .last_keyed()
        {
            app.ui.presenter.typed(keyed);
        }
        if let Some(left) = app.ui.presenter.wait(family, now) {
            delay.0.arm(left);
            return;
        }
    }
    let Some(key) = app
        .ui
        .presenter
        .next(head, |queued| requests.contains(queued))
    else {
        return;
    };
    let patch_in_chat = !app.ui.debug
        && app.core.session().active.as_ref() == Some(&key.thread)
        && app.core.screens().agents.owner_of(key.thread.as_str()) == key.backend
        && requests
            .get(&key)
            .is_some_and(|entry| matches!(entry.prompt.as_deref(), Some(Prompt::Patch(_))));
    let shown = key.clone();
    let closed = move |app: &mut UiApp, answer, cx: &mut AppCx<'_, '_, UiApp>| {
        let requests = app.core.requests();
        app.ui
            .presenter
            .closed(&key, answer, |queued| requests.contains(queued));
        present(app, cx);
    };
    if patch_in_chat && let Some(nav) = app.ui.presenter.place.visible_navigator() {
        let result = nav.push::<()>(sheets::approvals::patch_route(shown));
        crate::app::finish_request_route(cx, result, closed);
        return;
    }
    let dialog = cx.show_dialog_from::<()>(
        place,
        move |_| sheets::approvals::request_dialog(shown.clone()),
        // A bottom pane without a frame, as the oracle draws a request.
        sheets::sheet_options(),
        closed,
    );
    if dialog.is_closed() {
        // The handle's memo node is gone (rtwk showed nothing and `closed`
        // follows with `None`): drop the handle, requests wait for the next
        // home, which leaves its own.
        app.ui.presenter.place.set_root(None);
    }
}

/// The `Navigator`'s home: a memo node that leaves its handle in `place`
/// and is `child`. Its handle is the origin the request dialogs are shown
/// from.
pub fn home_node(
    deps: &(Place, DelayHandle, AnyWidget),
    cx: &mut MemoCx<'_, '_, UiApp>,
) -> AnyWidget {
    deps.0.set_root(Some(cx.root()));
    Home {
        place: deps.0.clone(),
        delay: deps.1.clone(),
        due: cx.on(present),
        child: deps.2.clone(),
    }
    .into()
}

/// The home's child, which binds the app's clock and navigator in lifecycle hooks and cancels
/// any armed idle timer on unmount.
#[derive(Clone, PartialEq)]
struct Home {
    place: Place,
    delay: DelayHandle,
    due: Handler<()>,
    child: AnyWidget,
}

struct HomeState {
    generation: u64,
    place: Option<Place>,
    delay: Option<DelayHandle>,
}

impl StatefulWidget for Home {
    type State = HomeState;

    fn create_state(&self) -> HomeState {
        HomeState {
            generation: NEXT_HOME_GENERATION.fetch_add(1, Ordering::Relaxed),
            place: None,
            delay: None,
        }
    }
}

impl_widget!(stateful eq Home);

impl HomeState {
    fn sync(&mut self, w: &Home, cx: &mut Cx<'_, Self>) {
        self.place = Some(w.place.clone());
        self.delay = Some(w.delay.clone());
        w.place
            .attach_navigator(self.generation, Navigator::maybe_of(cx));
        w.delay
            .0
            .attach(self.generation, AppBinding::maybe_of(cx), w.due.clone());
    }
}

impl State for HomeState {
    type Widget = Home;
    type Msg = ();

    fn init_state(&mut self, w: &Home, cx: &mut Cx<'_, Self>) {
        self.sync(w, cx);
    }

    fn did_change_dependencies(&mut self, w: &Home, cx: &mut Cx<'_, Self>) {
        self.sync(w, cx);
    }

    fn did_update_widget(&mut self, old: &Home, w: &Home, cx: &mut Cx<'_, Self>) {
        if old.place != w.place {
            old.place.detach_navigator(self.generation);
        }
        if old.delay != w.delay {
            old.delay.0.detach(self.generation);
        }
        if old.place != w.place || old.delay != w.delay || old.due != w.due {
            self.sync(w, cx);
        }
    }

    fn dispose(&mut self) {
        if let Some(place) = self.place.take() {
            place.detach_navigator(self.generation);
        }
        if let Some(delay) = self.delay.take() {
            delay.0.detach(self.generation);
        }
    }

    fn update(&mut self, (): (), _: &Home, _: &mut Cx<'_, Self>) -> Rebuild {
        Rebuild::No
    }

    fn build(&self, w: &Home, _: &mut Cx<'_, Self>) -> AnyWidget {
        w.child.clone()
    }
}
