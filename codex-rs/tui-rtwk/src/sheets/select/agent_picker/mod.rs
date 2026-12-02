//! The `/subagents` picker (oracle `app/session_lifecycle.rs` `agent_picker_selection_view_params`,
//! `app/agent_navigation.rs`): one row per thread of the conversation's agent tree, the thread in
//! use marked. In Flutter it is a `showModalBottomSheet` over a list whose rows are read from the
//! app (the agents screen's threads, the requests waiting, the thread in use); a pick is the
//! app's one door to switch a thread (`Hs::open_thread`) and closes the sheet.

use std::rc::Rc;

use rtwk::overlay::{close_dialog, show_dialog};
use rtwk::provider::{read, select};
use rtwk::{AnyWidget, Cx, Handler, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::app::{RequestQueue, SessionSlice};
use codex_tui_core::ids::ThreadId;
use codex_tui_core::screens::approvals::Prompt;
use codex_tui_core::screens::select::agent_picker::{Facts, PickerKey, Row, has_subagents};
use codex_tui_core::screens::{ScreenIntent, ScreenStates, agents};

use crate::app::view::Hs;
use crate::widgets::picker::{Event, Picker};

mod strings;

/// The picker over the agent threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPicker {
    source: ThreadId,
    root_visit: u64,
    key: PickerKey,
}

struct StopReading(Handler<ScreenIntent>, PickerKey);

pub struct AgentPickerState {
    reported: bool,
    closed: bool,
    mounted: Option<StopReading>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Picked(Event),
}

impl StatefulWidget for AgentPicker {
    type State = AgentPickerState;

    fn create_state(&self) -> AgentPickerState {
        AgentPickerState {
            reported: false,
            closed: false,
            mounted: None,
        }
    }
}

impl_widget!(stateful eq AgentPicker);

/// Shared `ScreenStates` projection registered by both `did_change_dependencies` and `build`,
/// keeping the `root_visit` and `finished` subscriptions active across rebuilds.
fn screen(cx: &mut Cx<'_, AgentPickerState>, key: PickerKey) -> (Facts, u64, bool) {
    select::<ScreenStates, _, _>(cx, move |states| {
        (
            Facts::of(states),
            states.agents.descendant_root_visit,
            states.agents.descendants_read(&key),
        )
    })
}

/// The rows now: the agents screen's threads, the thread in use, the requests waiting.
fn current(cx: &mut Cx<'_, AgentPickerState>, facts: &Facts) -> (Vec<Row>, Option<ThreadId>) {
    let active = select::<SessionSlice, Option<ThreadId>, _>(cx, |session| session.active.clone());
    let waiting = select::<RequestQueue, Vec<ThreadId>, _>(cx, waiting_of);
    // A thread the server has not loaded and nothing in the app runs is closed: the app's own
    // threads are not read here, the server's status stands for them.
    let list = facts.rows(active.as_ref(), &waiting, |_| false);
    (list, active)
}

/// The threads with an approval waiting (a question for the user is not one).
fn waiting_of(queue: &RequestQueue) -> Vec<ThreadId> {
    queue
        .entries
        .iter()
        .filter(|entry| !matches!(entry.prompt.as_deref(), Some(Prompt::UserInput(_))))
        .map(|entry| entry.key.thread.clone())
        .collect()
}

/// Opens the picker over the chat of `cx`.
pub fn open<S: 'static>(cx: &mut Cx<'_, S>) {
    let active = read::<SessionSlice, _>(cx).active.clone();
    let states = read::<ScreenStates, _>(cx);
    let (Some(active), Some(_)) = (active.clone(), &states.agents.descendant_root) else {
        crate::features::report_no_subagents(cx, active);
        return;
    };
    let picker = AgentPicker {
        root_visit: states.agents.descendant_root_visit,
        source: active,
        key: PickerKey::default(),
    };
    drop(show_dialog::<(), S>(
        cx,
        move |_| picker.clone().into(),
        crate::sheets::sheet_options(),
    ));
}

impl State for AgentPickerState {
    type Widget = AgentPicker;
    type Msg = Msg;

    fn did_change_dependencies(&mut self, w: &AgentPicker, cx: &mut Cx<'_, Self>) {
        if self.closed {
            return;
        }
        if self.mounted.is_none() {
            let hs = read::<Hs, _>(cx);
            self.mounted = Some(StopReading(hs.screen.clone(), w.key.clone()));
            cx.emit(
                &hs.screen,
                ScreenIntent::Agents(agents::Intent::ReadDescendants {
                    active: w.source.clone(),
                    picker: w.key.clone(),
                    root_visit: w.root_visit,
                }),
            );
            report(cx, w);
        }
        let (facts, root_visit, finished) = screen(cx, w.key.clone());
        if root_visit != w.root_visit {
            self.dismiss(cx);
            return;
        }
        if finished && !self.reported {
            self.reported = true;
            report(cx, w);
            let active = read::<SessionSlice, _>(cx).active.clone();
            let has_children = has_subagents(&facts.rows(active.as_ref(), &[], |_| false));
            let collab_enabled = read::<ScreenStates, _>(cx).chat.status.collab_enabled;
            if !collab_enabled && !has_children {
                let hs = read::<Hs, _>(cx);
                self.dismiss(cx);
                crate::features::offer_enable_subagents(cx, &hs);
            }
        }
    }

    fn dispose_with(&mut self, cx: &mut Cx<'_, Self>) {
        self.stop_reading(cx);
    }

    fn update(&mut self, msg: Msg, w: &AgentPicker, cx: &mut Cx<'_, Self>) -> Rebuild {
        if self.closed {
            return Rebuild::No;
        }
        if !matches!(msg, Msg::Picked(Event::Cancel)) {
            let states = read::<ScreenStates, _>(cx);
            if states.agents.descendant_root_visit != w.root_visit {
                self.dismiss(cx);
                return Rebuild::No;
            }
        }
        match msg {
            Msg::Picked(Event::Choose(id)) => {
                let hs = read::<Hs, _>(cx);
                cx.emit(
                    &hs.screen,
                    ScreenIntent::Agents(agents::Intent::ChooseDescendant {
                        picker: w.key.clone(),
                        thread: ThreadId::new(id),
                    }),
                );
                self.dismiss(cx);
            }
            Msg::Picked(Event::Cancel) => self.dismiss(cx),
            Msg::Picked(_) => {}
        }
        Rebuild::No
    }

    fn build(&self, w: &AgentPicker, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let (facts, _, _) = screen(cx, w.key.clone());
        let (list, active) = current(cx, &facts);
        let on: Handler<Event> = cx.map(Msg::Picked);
        let initial = list
            .iter()
            .position(|entry| entry.needs_approval)
            .or_else(|| {
                list.iter()
                    .position(|entry| Some(&entry.thread) == active.as_ref())
            });
        Picker::new(Rc::new(strings::list(&list, initial)), on).into()
    }
}

fn report(cx: &mut Cx<'_, AgentPickerState>, picker: &AgentPicker) {
    crate::features::report_subagents(cx, picker.source.clone(), picker.key.clone());
}

impl AgentPickerState {
    fn dismiss(&mut self, cx: &mut Cx<'_, Self>) {
        self.closed = true;
        self.stop_reading(cx);
        close_dialog::<_, ()>(cx, None);
    }

    fn stop_reading(&mut self, cx: &mut Cx<'_, Self>) {
        if let Some(StopReading(door, key)) = self.mounted.take() {
            cx.emit(
                &door,
                ScreenIntent::Agents(agents::Intent::StopReadingDescendants(key)),
            );
        }
    }
}
