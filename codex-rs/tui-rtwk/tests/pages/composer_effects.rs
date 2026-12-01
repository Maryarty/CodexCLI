// test root: pages
//! `composer::effects` mounted alone in the app's providers (the `Hs` of its handlers is the
//! app's own): what reaches a composer from outside. The clipboard's picture (the key asks, this
//! widget tells the host, the answer is attached once and the read is told over) and the text a
//! sheet leaves for the caret. Spec: the oracle's `paste_image` and `popover insert` tests.
#![allow(clippy::expect_used, clippy::disallowed_methods)]

use std::path::PathBuf;
use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::app::AppView;
use rtwk::app::ViewCx;
use rtwk::editing::TextArea;
use rtwk::provider::MultiProvider;
use rtwk::provider::Provider;

use codex_tui_core::app::AppEv;
use codex_tui_core::app::Intent;
use codex_tui_core::ids::BackendId;
use codex_tui_core::ids::RequestKey;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::ids::Ticket;
use codex_tui_core::screens::ScreenEv;
use codex_tui_core::screens::ScreenIntent;
use codex_tui_core::screens::ScreenThreadIntent;
use codex_tui_core::screens::popovers::Ev;
use codex_tui_core::screens::popovers::{self};
use codex_tui_rtwk::app::UiApp;
use codex_tui_rtwk::app::run::localized;
use codex_tui_rtwk::app::run::root;
use codex_tui_rtwk::app::view::Hs;
use codex_tui_rtwk::l10n::Lang;
use codex_tui_rtwk::pages::session::composer::ComposerControllers;
use codex_tui_rtwk::pages::session::composer::effects::ComposerEffects;
use codex_tui_rtwk::services::backend::fake::FAKE_THREAD;
use codex_tui_rtwk::services::backend::fake::FakeServer;
use codex_tui_rtwk::services::shell::Backend;

use crate::common::Harness;
use crate::common::ms;
use crate::common::start_driven;

thread_local! {
    static RIG: std::cell::RefCell<Option<ComposerControllers>> =
        const { std::cell::RefCell::new(None) };
}

fn rig() -> ComposerControllers {
    let c = ComposerControllers::new(Lang::En);
    RIG.with(|slot| *slot.borrow_mut() = Some(c.clone()));
    c
}

fn view(app: &UiApp, cx: &mut ViewCx<'_, '_, UiApp>) -> AnyWidget {
    let hs = Hs {
        submit: cx.on_with(|app: &mut UiApp, (thread, message), _cx| {
            app.send(AppEv::Intent(Intent::Submit { thread, message }));
        }),
        dismiss: cx.on_with(|app: &mut UiApp, key: RequestKey, _cx| {
            app.send(AppEv::Intent(Intent::DismissRequest(key)));
        }),
        dismiss_banner: cx.on_with(|app: &mut UiApp, (backend, ticket), _cx| {
            app.send(AppEv::Intent(Intent::DismissBackendBanner {
                backend,
                ticket,
            }));
        }),
        pick_banner: cx.on_with(
            |app: &mut UiApp, (backend, ticket, row): (BackendId, Ticket, usize), _cx| {
                app.send(AppEv::Intent(Intent::PickBannerCta {
                    backend,
                    ticket,
                    row,
                }));
            },
        ),
        intent: cx.on_with(|app: &mut UiApp, intent: Intent, _cx| {
            app.send(AppEv::Intent(intent));
        }),
        screen: cx.on_with(|app: &mut UiApp, intent: ScreenIntent, _cx| {
            app.send(AppEv::Intent(Intent::Screen(intent)));
        }),
        thread_screen: cx.on_with(
            |app: &mut UiApp, (thread, intent): (ThreadId, ScreenThreadIntent), _cx| {
                app.send(AppEv::Intent(Intent::ThreadScreen { thread, intent }));
            },
        ),
        open_thread: cx.on_with(|app: &mut UiApp, id: ThreadId, _cx| {
            app.send(AppEv::Intent(Intent::OpenThread(id)));
        }),
        load_history: cx.on_with(|app: &mut UiApp, id: ThreadId, _cx| {
            app.send(AppEv::Intent(Intent::LoadOlderHistory(id)));
        }),
        interrupt: cx.on_with(|app: &mut UiApp, id: ThreadId, _cx| {
            app.send(AppEv::Intent(Intent::Interrupt(id)));
        }),
        quit: cx.on(|_, cx| cx.quit()),
        cycle: cx.on(|app: &mut UiApp, _cx| app.send(AppEv::Intent(Intent::CycleBackend))),
        copy: cx.on_with(|app: &mut UiApp, job, _cx| {
            let (request, ask) = app.ui.copies.ask(&job);
            app.send(AppEv::Intent(Intent::Effect { request, ask }));
        }),
    };
    let c = RIG.with(|slot| slot.borrow().clone().expect("a rig"));
    let area = TextArea::new().controller(c.text.clone()).autofocus(true);
    let effects = ComposerEffects {
        thread: ThreadId::new(FAKE_THREAD),
        c,
        restricted: None,
        child: area.into(),
    };
    MultiProvider::new()
        .with(Provider::value_shared(app.core.screens().clone()))
        .with(Provider::value_shared(app.core.features().clone()))
        .with(Provider::value_shared(app.core.active_thread()))
        .with(Provider::value(app.core.tui()).update_should_notify(|old, new| old != new))
        .with(Provider::value_shared(Rc::new(hs)).update_should_notify(|_, _| false))
        .child(AnyWidget::from(effects))
        .into()
}

fn mounted() -> (Harness, ComposerControllers) {
    let rig = rig();
    let mut h = start_driven(false, 30, 4);
    h.wait_idle();
    let (server, _) = FakeServer::new();
    let spare = UiApp::new(Backend::Fake(server));
    h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
    h.t.pump_for(ms(20));
    (h, rig)
}

/// The files the draft will send with its message.
fn attached(c: &ComposerControllers) -> Vec<PathBuf> {
    c.draft
        .message(&[])
        .images
        .into_iter()
        .map(|image| image.path)
        .collect()
}

fn thread() -> ThreadId {
    ThreadId::new(FAKE_THREAD)
}

fn waiting(h: &Harness, number: u64) -> bool {
    h.t.read_app(|app: &UiApp| {
        app.core
            .screens()
            .popovers
            .pasted
            .result(&thread(), number)
            .is_some()
    })
}

fn answer(h: &mut Harness, rig: &ComposerControllers, result: Result<PathBuf, String>) {
    let read = rig.clipboard.pending().expect("a read asked for");
    h.inject([AppEv::Screen(ScreenEv::Popovers(Ev::ClipboardResult {
        read,
        result,
    }))]);
    h.settle();
}

#[test]
fn the_picture_of_the_clipboard_is_attached_once_and_the_read_is_over() {
    let (mut h, rig) = mounted();
    let read = rig.clipboard.ask(&thread(), ms(0)).expect("a read");
    h.settle();
    assert!(!waiting(&h, read.number), "asked of the host, not answered");
    answer(&mut h, &rig, Ok(PathBuf::from("/tmp/clip.png")));
    assert_eq!(attached(&rig), vec![PathBuf::from("/tmp/clip.png")]);
    assert_eq!(&*rig.text.text(), "[Image #1]");
    // the read is spent: here and in the model
    assert!(rig.clipboard.pending().is_none());
    h.settle();
    assert!(!waiting(&h, read.number));
    h.t.pump_for(ms(200));
    assert_eq!(attached(&rig).len(), 1, "once");
}

#[test]
fn a_failed_read_attaches_nothing_and_is_over() {
    let (mut h, rig) = mounted();
    let read = rig.clipboard.ask(&thread(), ms(0)).expect("a read");
    h.settle();
    answer(&mut h, &rig, Err("no image on the clipboard".to_owned()));
    assert!(attached(&rig).is_empty());
    assert!(rig.clipboard.pending().is_none());
    assert!(!waiting(&h, read.number));
}

#[test]
fn an_answer_nobody_asked_for_is_not_attached() {
    let (mut h, rig) = mounted();
    h.inject([AppEv::Screen(ScreenEv::Popovers(Ev::ClipboardResult {
        read: codex_tui_core::ids::ClipboardRead {
            thread: thread(),
            number: 7,
        },
        result: Ok(PathBuf::from("/tmp/x.png")),
    }))]);
    h.settle();
    assert!(attached(&rig).is_empty());
}

#[test]
fn text_a_sheet_leaves_goes_in_at_the_caret_once() {
    let (mut h, rig) = mounted();
    rig.text.insert("ab");
    h.inject([AppEv::Intent(Intent::Screen(ScreenIntent::from(
        popovers::Intent::InsertText("$".to_owned()),
    )))]);
    h.settle();
    assert_eq!(&*rig.text.text(), "ab$");
    h.settle();
    assert_eq!(&*rig.text.text(), "ab$");
    let left =
        h.t.read_app(|app: &UiApp| app.core.screens().popovers.handed_text());
    assert!(left.is_none(), "the model was told it was taken");
}

#[test]
fn two_asks_before_a_frame_both_reach_the_page() {
    let (mut h, rig) = mounted();
    let asks = rig.draft.asks();
    asks.ask([popovers::Intent::RecordMention("app://one".to_owned())]);
    asks.ask([popovers::Intent::RecordMention("app://two".to_owned())]);
    h.settle();
    let recent = h.t.read_app(|app: &UiApp| {
        app.core
            .screens()
            .popovers
            .usage
            .recent()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    assert!(recent.contains(&"app://one".to_owned()), "{recent:?}");
    assert!(recent.contains(&"app://two".to_owned()), "{recent:?}");
}
