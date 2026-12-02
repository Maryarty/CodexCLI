//! Push the startup trust step over the current page when session navigation
//! reaches a folder that needs consent. Each question gets one route.

use rtwk::layout::{SizedBox, Stack, StackFit};
use rtwk::navigation::Navigator;
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};

use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::onboarding::consent;

use crate::pages::startup::onboarding::{self, Step};

/// The home with the trust question's gate: the page is pushed over `child` for each question
/// the model opens. The provider subscription lives in a zero-size sibling leaf so consent
/// updates never rebuild `child`.
#[derive(Clone, Debug, PartialEq)]
pub struct ConsentGate {
    pub child: AnyWidget,
}

impl_widget!(stateless eq ConsentGate);

impl StatelessWidget for ConsentGate {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        Stack::new()
            .fit(StackFit::Passthrough)
            .child(self.child.clone())
            .child(ConsentWatcher)
            .into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConsentWatcher;

/// Which question the watcher queued and pushed last (R14: widget state).
struct ConsentWatcherState {
    queued: Option<u64>,
    pushed: Option<u64>,
}

impl StatefulWidget for ConsentWatcher {
    type State = ConsentWatcherState;

    fn create_state(&self) -> ConsentWatcherState {
        ConsentWatcherState {
            queued: None,
            pushed: None,
        }
    }
}

impl_widget!(stateful eq ConsentWatcher);

impl State for ConsentWatcherState {
    type Widget = ConsentWatcher;
    type Msg = u64;

    fn did_change_dependencies(&mut self, _: &ConsentWatcher, cx: &mut Cx<'_, Self>) {
        let open = select::<ScreenStates, Option<u64>, _>(cx, |states| {
            consent::open_number(&states.onboarding)
        });
        if let Some(number) = open.filter(|number| self.queued != Some(*number)) {
            self.queued = Some(number);
            let push = cx.send(number);
            cx.emit(&push, ());
        }
    }

    fn update(&mut self, number: u64, _: &ConsentWatcher, cx: &mut Cx<'_, Self>) -> Rebuild {
        let still_open =
            consent::open_number(&read::<ScreenStates, _>(cx).onboarding) == Some(number);
        if still_open
            && self.pushed != Some(number)
            && let Some(nav) = Navigator::maybe_of(cx)
        {
            self.pushed = Some(number);
            drop(nav.push::<()>(onboarding::route(Step::Consent)));
        }
        Rebuild::No
    }

    fn build(&self, _: &ConsentWatcher, _: &mut Cx<'_, Self>) -> AnyWidget {
        SizedBox::shrink().into()
    }
}
