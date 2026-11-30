//! The StatusArea node of the Session Page widget tree (`docs/rtwk-port/session-page-tree.md` §1):
//! the rows between the transcript and the composer, each a self-selecting leaf:
//! - [`StatusRow`] (`StatefulWidget`: selects run/hooks; owns the 300 ms hook-reveal `Timer`)
//! - [`QuestionSummary`] (`StatelessWidget`: selects waiting questions + countdown)
//! - [`NoticeLine`] (`StatelessWidget`: selects pre-thread chat notes)
//! - [`EditWatch`] (`StatefulWidget`: selects prompt-edit wait/error + 10 s `Timer`)
//! - [`PendingInput`] (`StatelessWidget`: selects steers / rejected steers / queued inputs)
//! - [`PendingThreadsBanner`] (`StatelessWidget`: selects inactive threads awaiting approval)
//! - [`BackendControl`] (`StatelessWidget`: selects cycle label; key is `ChangeHost` page action)
//! - [`Banners`] (`StatefulWidget` over [`BannerController`] owned by `SessionPage` `State`)

#[allow(dead_code)]
pub(in crate::pages::session) mod backend_control;
#[allow(dead_code)]
pub(in crate::pages::session) mod intents;
#[allow(dead_code)]
pub(in crate::pages::session) mod question_summary;

#[allow(unused_imports)]
pub(in crate::pages::session) use backend_control::BackendControl;
#[allow(unused_imports)]
pub(in crate::pages::session) use intents::{ChangeHost, DismissBanner, PickBanner, with_actions};
#[allow(unused_imports)]
pub(in crate::pages::session) use question_summary::QuestionSummary;

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::disallowed_methods)]

    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use rtwk::focus::{Actions, AnyIntent, Focus};
    use rtwk::layout::{
        BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, Flexible, MainAxisSize,
        Padding, SizedBox,
    };
    use rtwk::provider::{MultiProvider, Provider};
    use rtwk::widgets::Text;
    use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, StatelessWidget, impl_widget};
    use rtwk_test::{Options, Tester};

    use codex_tui_core::fixtures::sandbox::Sandbox;
    use codex_tui_core::keymap::Keymap;

    use crate::app::run::localized;
    use crate::app::view::Hs;
    use crate::l10n::Lang;
    use crate::pages::session::activity::StatusRow;
    use crate::pages::session::banners::{BannerController, Banners, NoticeLine};

    use super::backend_control::BackendControl;
    use super::intents::{ChangeHost, DismissBanner, PickBanner, StatusAreaHandlers, with_actions};
    use super::question_summary::QuestionSummary;

    const SESSION: &str = r#"{"step":"seed","seed":"session","thread":"thread-1"}"#;

    fn noop_hs<S: State<Msg = ()>>(cx: &Cx<'_, S>) -> Rc<Hs> {
        Rc::new(Hs {
            submit: cx.map(|_| ()),
            dismiss: cx.map(|_| ()),
            dismiss_banner: cx.map(|_| ()),
            pick_banner: cx.map(|_| ()),
            intent: cx.map(|_| ()),
            screen: cx.map(|_| ()),
            thread_screen: cx.map(|_| ()),
            open_thread: cx.map(|_| ()),
            load_history: cx.map(|_| ()),
            interrupt: cx.map(|_| ()),
            quit: cx.map(|_| ()),
            cycle: cx.map(|_| ()),
            copy: cx.map(|_| ()),
        })
    }

    type HostBuilder = Rc<dyn Fn(&mut Cx<'_, HostState>) -> AnyWidget>;

    /// Minimal stateful host wrapping a core `Sandbox` in `MultiProvider` so individual
    /// `StatusArea` leaves can be driven and inspected directly in `rtwk_test::Tester`.
    #[derive(Clone)]
    struct Host {
        sandbox: Rc<RefCell<Sandbox>>,
        revision: u64,
        build_count: Rc<Cell<usize>>,
        body: HostBuilder,
    }

    impl PartialEq for Host {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.sandbox, &other.sandbox)
                && self.revision == other.revision
                && Rc::ptr_eq(&self.body, &other.body)
        }
    }

    impl_widget!(stateful eq Host);

    impl StatefulWidget for Host {
        type State = HostState;

        fn create_state(&self) -> HostState {
            HostState
        }
    }

    struct HostState;

    impl State for HostState {
        type Widget = Host;
        type Msg = ();

        fn build(&self, w: &Host, cx: &mut Cx<'_, Self>) -> AnyWidget {
            w.build_count.set(w.build_count.get() + 1);
            let sandbox = w.sandbox.borrow();
            let core = sandbox.app();
            let child = (w.body)(cx);
            let hs = noop_hs(cx);
            let providers = MultiProvider::new()
                .with(Provider::value_shared(core.session().clone()))
                .with(Provider::value_shared(core.active_thread()))
                .with(Provider::value_shared(core.requests().clone()))
                .with(Provider::value_shared(core.screens().clone()))
                .with(Provider::value_shared(core.features().clone()))
                .with(Provider::value_shared(core.keymap().clone()))
                .with(
                    Provider::value(core.agents_threads())
                        .update_should_notify(|old, new| old != new),
                )
                .with(Provider::value(core.tui()).update_should_notify(|old, new| old != new))
                .with(Provider::value_shared(hs).update_should_notify(|_, _| false))
                .child(child);
            localized(providers, Lang::En).into()
        }
    }

    fn sandbox_from(script: &str) -> Rc<RefCell<Sandbox>> {
        Rc::new(RefCell::new(Sandbox::play(script).expect("valid script")))
    }

    fn mount(
        t: &mut Tester,
        sandbox: &Rc<RefCell<Sandbox>>,
        rev: u64,
        builds: &Rc<Cell<usize>>,
        body: HostBuilder,
    ) {
        t.pump_widget(Host {
            sandbox: sandbox.clone(),
            revision: rev,
            build_count: builds.clone(),
            body,
        });
    }

    #[test]
    fn status_row_owns_300ms_hook_reveal_timer() {
        let turn_start = r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#;
        let hook_start = r#"{"step":"notify","message":{"method":"hook/started","params":{"threadId":"thread-1","turnId":null,"run":{"id":"pre-tool-use:0","eventName":"preToolUse","handlerType":"command","executionMode":"sync","scope":"turn","sourcePath":"/tmp/hooks.json","source":"user","displayOrder":0,"status":"running","statusMessage":"checking policy","startedAt":1,"completedAt":null,"durationMs":null,"entries":[]}}}}"#;
        let hook_done = r#"{"step":"notify","message":{"method":"hook/completed","params":{"threadId":"thread-1","turnId":null,"run":{"id":"pre-tool-use:0","eventName":"preToolUse","handlerType":"command","executionMode":"sync","scope":"turn","sourcePath":"/tmp/hooks.json","source":"user","displayOrder":0,"status":"completed","statusMessage":null,"startedAt":1,"completedAt":11,"durationMs":10,"entries":[]}}}}"#;

        let sandbox = sandbox_from(SESSION);
        let builds = Rc::new(Cell::new(0));
        let body: HostBuilder = Rc::new(|_| StatusRow.into());
        let mut t = Tester::with(Options::new().size(80, 10));
        mount(&mut t, &sandbox, 0, &builds, body.clone());

        let running_script = format!("{SESSION}\n{turn_start}\n{hook_start}");
        *sandbox.borrow_mut() = Sandbox::play(&running_script).expect("running script");
        mount(&mut t, &sandbox, 1, &builds, body.clone());

        assert!(t.screen().contains("Working"), "{}", t.screen());
        assert!(
            !t.screen().contains("checking policy"),
            "held back before 300ms:\n{}",
            t.screen()
        );

        t.pump_for(Duration::from_millis(200));
        assert!(
            !t.screen().contains("checking policy"),
            "still held back at 200ms:\n{}",
            t.screen()
        );

        t.pump_for(Duration::from_millis(150));
        assert!(
            t.screen().contains("checking policy"),
            "revealed after 300ms:\n{}",
            t.screen()
        );

        // Completing the hook hides it immediately.
        let done_script = format!("{running_script}\n{hook_done}");
        *sandbox.borrow_mut() = Sandbox::play(&done_script).expect("done script");
        mount(&mut t, &sandbox, 2, &builds, body);
        assert!(
            !t.screen().contains("checking policy"),
            "cleared on completion:\n{}",
            t.screen()
        );
    }

    #[test]
    fn banners_controller_tracks_unmount_and_local_dismiss() {
        let banner_script = format!(
            "{SESSION}\n{}",
            serde_json::json!({
                "step": "fact",
                "feature": "security_setup",
                "fact": {
                    "kind": "loaded",
                    "identity": {"account": "acct-1", "user": "user-1"},
                    "notice": {
                        "title": "Protect your account",
                        "description": "Add a security key.",
                        "action": {
                            "label": "Set up security",
                            "url": "https://chatgpt.com/security"
                        }
                    }
                }
            })
        );
        let turn_start = r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#;
        let turn_done = r#"{"step":"notify","message":{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"completed","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#;

        let sandbox = sandbox_from(&banner_script);
        let builds = Rc::new(Cell::new(0));
        let controller = BannerController::new();
        let ctrl = controller.clone();
        let body: HostBuilder = Rc::new(move |_| {
            Column::new()
                .main_axis_size(MainAxisSize::Max)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Flexible::new(
                    1,
                    Banners {
                        controller: ctrl.clone(),
                    },
                ))
                .into()
        });

        let mut t = Tester::with(Options::new().size(70, 16));
        mount(&mut t, &sandbox, 0, &builds, body.clone());
        assert!(
            t.screen().contains("Protect your account"),
            "{}",
            t.screen()
        );
        assert!(t.screen().contains("1. Set up security"), "{}", t.screen());
        let visible = controller.visible_keys().expect("banner visible");
        assert_eq!(visible.actions, 1);
        assert!(visible.dismissible);

        // Starting a turn unmounts `BannerBlock` and `dispose()` clears `visible_keys()`.
        let running_script = format!("{banner_script}\n{turn_start}");
        *sandbox.borrow_mut() = Sandbox::play(&running_script).expect("running script");
        mount(&mut t, &sandbox, 1, &builds, body.clone());
        assert!(
            controller.visible_keys().is_none(),
            "unmounted BannerBlock must clear layout visibility"
        );

        // Ending the turn remounts `BannerBlock` and restores `visible_keys()`.
        let done_script = format!("{running_script}\n{turn_done}");
        *sandbox.borrow_mut() = Sandbox::play(&done_script).expect("done script");
        mount(&mut t, &sandbox, 2, &builds, body);
        assert!(controller.visible_keys().is_some(), "{}", t.screen());

        // Reparenting `Banners` at a different tree depth unmounts the old `BannerBlock`
        // and mounts a new one in the same frame; the old `dispose()` must not wipe the
        // new mount's layout visibility.
        let ctrl_reparent = controller.clone();
        let nested_body: HostBuilder = Rc::new(move |_| {
            Column::new()
                .main_axis_size(MainAxisSize::Max)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Flexible::new(
                    1,
                    Column::new()
                        .main_axis_size(MainAxisSize::Max)
                        .cross_axis_alignment(CrossAxisAlignment::Start)
                        .child(Flexible::new(
                            1,
                            Banners {
                                controller: ctrl_reparent.clone(),
                            },
                        )),
                ))
                .into()
        });
        mount(&mut t, &sandbox, 3, &builds, nested_body);
        assert!(
            controller.visible_keys().is_some(),
            "same-frame remount must preserve layout visibility"
        );

        // Calling `dismiss_security` notifies `Banners` via `ChangeNotifier` without rebuilding `Host`,
        // hides the banner, and `BannerBlockState::dispose` clears `visible_keys()`.
        let before = builds.get();
        controller.dismiss_security(1);
        t.pump();
        assert_eq!(
            builds.get(),
            before,
            "dismissing via BannerController must not rebuild the parent page"
        );
        assert!(
            !t.screen().contains("Protect your account"),
            "banner dismissed:\n{}",
            t.screen()
        );
        assert!(
            controller.visible_keys().is_none(),
            "dismissing unmounts BannerBlock and clears layout visibility"
        );
        controller.dispose();
    }

    #[test]
    fn backend_control_selects_cycle_label_and_respects_hidden() {
        let sandbox = sandbox_from(SESSION);
        let mut screens = (**sandbox.borrow().app().screens()).clone();
        screens.agents.display(codex_tui_core::ids::BackendId(1));
        let screens = Rc::new(screens);

        #[derive(Clone)]
        struct ControlHost {
            sandbox: Rc<RefCell<Sandbox>>,
            screens: Rc<codex_tui_core::screens::ScreenStates>,
            hidden: bool,
        }
        impl PartialEq for ControlHost {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.sandbox, &other.sandbox)
                    && Rc::ptr_eq(&self.screens, &other.screens)
                    && self.hidden == other.hidden
            }
        }
        impl_widget!(stateless eq ControlHost);
        impl StatelessWidget for ControlHost {
            fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
                let sandbox = self.sandbox.borrow();
                let core = sandbox.app();
                let providers = MultiProvider::new()
                    .with(Provider::value_shared(core.session().clone()))
                    .with(Provider::value_shared(core.active_thread()))
                    .with(Provider::value_shared(self.screens.clone()))
                    .child(BackendControl {
                        hidden: self.hidden,
                    });
                localized(providers, Lang::En).into()
            }
        }

        let mut t = Tester::with(Options::new().size(60, 4));
        t.pump_widget(ControlHost {
            sandbox: sandbox.clone(),
            screens: screens.clone(),
            hidden: false,
        });
        assert!(t.screen().contains("to cycle"), "{}", t.screen());

        t.pump_widget(ControlHost {
            sandbox,
            screens,
            hidden: true,
        });
        assert!(!t.screen().contains("to cycle"), "{}", t.screen());
    }

    #[test]
    fn question_summary_hides_when_editing_or_empty() {
        let sandbox = sandbox_from(SESSION);
        let builds = Rc::new(Cell::new(0));
        let body: HostBuilder = Rc::new(|_| QuestionSummary { editing: false }.into());
        let mut t = Tester::with(Options::new().size(60, 4));
        mount(&mut t, &sandbox, 0, &builds, body);
        assert!(t.screen().trim().is_empty(), "{}", t.screen());

        let editing_body: HostBuilder = Rc::new(|_| QuestionSummary { editing: true }.into());
        mount(&mut t, &sandbox, 1, &builds, editing_body);
        assert!(t.screen().trim().is_empty(), "{}", t.screen());
    }

    #[test]
    fn actions_enable_and_disable_change_host_and_banner_intents() {
        #[derive(Clone, PartialEq)]
        struct Harness {
            change_host_enabled: bool,
            banner_enabled: bool,
            cycles: Rc<Cell<usize>>,
            picks: Rc<RefCell<Vec<usize>>>,
            dismisses: Rc<Cell<usize>>,
            found_pick: Rc<Cell<bool>>,
            found_dismiss: Rc<Cell<bool>>,
        }
        impl_widget!(stateful eq Harness);
        impl StatefulWidget for Harness {
            type State = HarnessState;
            fn create_state(&self) -> HarnessState {
                HarnessState
            }
        }
        struct HarnessState;
        #[derive(Clone, Debug, PartialEq)]
        enum Msg {
            Cycle,
            Pick(usize),
            Dismiss,
        }
        #[derive(Clone, PartialEq)]
        struct Probe {
            epoch: u32,
            found_pick: Rc<Cell<bool>>,
            found_dismiss: Rc<Cell<bool>>,
        }
        impl_widget!(stateless eq Probe);
        impl StatelessWidget for Probe {
            fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
                let _ = self.epoch;
                self.found_pick
                    .set(Actions::maybe_find(cx, &AnyIntent::new(PickBanner { row: 0 })).is_some());
                self.found_dismiss
                    .set(Actions::maybe_find(cx, &AnyIntent::new(DismissBanner)).is_some());
                Focus::new(SizedBox::shrink())
                    .can_request_focus(true)
                    .autofocus()
                    .into()
            }
        }
        impl State for HarnessState {
            type Widget = Harness;
            type Msg = Msg;
            fn update(&mut self, msg: Msg, w: &Harness, _: &mut Cx<'_, Self>) -> Rebuild {
                match msg {
                    Msg::Cycle => w.cycles.set(w.cycles.get() + 1),
                    Msg::Pick(row) => w.picks.borrow_mut().push(row),
                    Msg::Dismiss => w.dismisses.set(w.dismisses.get() + 1),
                }
                Rebuild::No
            }
            fn build(&self, w: &Harness, cx: &mut Cx<'_, Self>) -> AnyWidget {
                let keymap = Keymap::defaults();
                with_actions(
                    &keymap,
                    StatusAreaHandlers {
                        change_host_enabled: w.change_host_enabled,
                        on_change_host: cx.map(|_: ChangeHost| Msg::Cycle),
                        banner_pick_enabled: w.banner_enabled,
                        on_pick_banner: cx.map(|p: PickBanner| Msg::Pick(p.row)),
                        banner_dismiss_enabled: w.banner_enabled,
                        on_dismiss_banner: cx.map(|_: DismissBanner| Msg::Dismiss),
                    },
                    Probe {
                        epoch: u32::from(w.banner_enabled),
                        found_pick: w.found_pick.clone(),
                        found_dismiss: w.found_dismiss.clone(),
                    }
                    .into(),
                )
            }
        }

        let cycles = Rc::new(Cell::new(0));
        let picks = Rc::new(RefCell::new(Vec::new()));
        let dismisses = Rc::new(Cell::new(0));
        let found_pick = Rc::new(Cell::new(false));
        let found_dismiss = Rc::new(Cell::new(false));
        let mut t = Tester::with(Options::new().size(40, 4));
        t.pump_widget(Harness {
            change_host_enabled: true,
            banner_enabled: true,
            cycles: cycles.clone(),
            picks: picks.clone(),
            dismisses: dismisses.clone(),
            found_pick: found_pick.clone(),
            found_dismiss: found_dismiss.clone(),
        });
        assert!(found_pick.get());
        assert!(found_dismiss.get());
        t.press("ctrl+x");
        t.press("b");
        assert_eq!(cycles.get(), 1, "enabled ChangeHost fires on Ctrl+X b");

        // Disabled ChangeHost passes Ctrl+X b on without firing; disabled banner actions are not found.
        t.pump_widget(Harness {
            change_host_enabled: false,
            banner_enabled: false,
            cycles: cycles.clone(),
            picks,
            dismisses,
            found_pick: found_pick.clone(),
            found_dismiss: found_dismiss.clone(),
        });
        assert!(!found_pick.get());
        assert!(!found_dismiss.get());
        t.press("ctrl+x");
        t.press("b");
        assert_eq!(cycles.get(), 1, "disabled ChangeHost does not fire");
        let _ = NoticeLine;
    }

    #[test]
    fn column_top_inset_matches_chatwidget_tall_24_rows() {
        let queued: Vec<String> = (0..30).map(|i| format!("q-{i}")).collect();
        let script = format!(
            "{SESSION}\n{}\n{}",
            r#"{"step":"notify","message":{"method":"turn/started","params":{"threadId":"thread-1","turn":{"id":"turn-1","rootTurnId":null,"items":[],"itemsView":"full","status":"inProgress","error":null,"startedAt":null,"completedAt":null,"durationMs":null}}}}"#,
            serde_json::json!({
                "step": "screen",
                "dir": "chat",
                "ev": {"pending": {"thread": "thread-1", "queued": queued}}
            })
        );
        let sandbox = sandbox_from(&script);
        let builds = Rc::new(Cell::new(0));
        let body: HostBuilder = Rc::new(|_| {
            let bottom = Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .overflow_intended(true)
                .child(Flexible::new(1, StatusRow))
                .child(
                    BoxWidget::new()
                        .padding(EdgeInsets::only(0, 1, 1, 1))
                        .child(Text::line("›")),
                )
                .child(Text::line("  -"))
                .child(Text::line("  ?"));
            Column::new()
                .main_axis_size(MainAxisSize::Max)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .overflow_intended(true)
                .child(Expanded::new(1, SizedBox::shrink()))
                .child(Padding::new(EdgeInsets::only(0, 1, 0, 0), bottom))
                .into()
        });
        let mut t = Tester::with(Options::new().size(80, 24));
        mount(&mut t, &sandbox, 0, &builds, body);
        let lines = t.lines();
        assert!(
            lines[0].trim().is_empty(),
            "row 0 blank inset:\n{}",
            t.screen()
        );
        assert!(
            lines[1].contains("Working"),
            "row 1 status:\n{}",
            t.screen()
        );
        assert!(lines[2].trim().is_empty(), "row 2 blank:\n{}", t.screen());
        assert!(
            lines[3].contains("Queued follow-up inputs"),
            "row 3 queued header:\n{}",
            t.screen()
        );
        assert!(lines[4].contains("q-0"), "{}", t.screen());
        assert!(lines[18].contains("q-14"), "{}", t.screen());
        assert!(
            !t.screen().contains("q-15"),
            "15 queued rows, cut at the room:\n{}",
            t.screen()
        );
    }
}
