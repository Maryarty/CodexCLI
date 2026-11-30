// test root: pages
//! `composer_v2::effects` mounted alone in the app's providers (the `Hs` of its handlers is the
//! app's own): what reaches a composer from outside. The clipboard's picture (the key asks, this
//! widget tells the host, the answer is attached once and the read is told over) and the text a
//! sheet leaves for the caret. Spec: the oracle's `paste_image` and `popover insert` tests.
#![allow(clippy::expect_used, clippy::disallowed_methods)]

use std::cell::Cell;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::app::AppView;
use rtwk::app::ViewCx;
use rtwk::editing::TextArea;
use rtwk::editing::TextEditingController;
use rtwk::focus::FocusNode;
use rtwk::provider::MultiProvider;
use rtwk::provider::Provider;

use codex_tui_core::app::AppEv;
use codex_tui_core::app::Intent;
use codex_tui_core::ids::BackendId;
use codex_tui_core::ids::RequestKey;
use codex_tui_core::ids::ThreadId;
use codex_tui_core::ids::Ticket;
use codex_tui_core::kit::history::HistoryEntry;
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
use codex_tui_rtwk::pages::session::composer_v2::effects::Arrivals;
use codex_tui_rtwk::pages::session::composer_v2::effects::Asks;
use codex_tui_rtwk::pages::session::composer_v2::effects::ComposerEffects;
use codex_tui_rtwk::pages::session::composer_v2::history::HistoryController;
use codex_tui_rtwk::pages::session::composer_v2::history::Recall;
use codex_tui_rtwk::pages::session::composer_v2::paste::ClipboardImage;
use codex_tui_rtwk::services::backend::fake::FAKE_THREAD;
use codex_tui_rtwk::services::backend::fake::FakeServer;
use codex_tui_rtwk::services::shell::Backend;

use crate::common::Harness;
use crate::common::ms;
use crate::common::start_driven;

/// A draft that attaches a file by writing its name in the text.
struct Draft {
    text: TextEditingController,
    attached: RefCell<Vec<PathBuf>>,
    edited: RefCell<Vec<String>>,
}

impl Arrivals for Draft {
    fn attach_image(&self, path: PathBuf) {
        self.text.insert("[Image]");
        self.attached.borrow_mut().push(path);
    }
    fn edited(&self, text: &str) {
        self.edited.borrow_mut().push(text.to_owned());
    }
}

/// What the history walk reads of a draft that has no history.
struct Plain;

impl Recall for Plain {
    fn entry(&self) -> HistoryEntry {
        HistoryEntry::default()
    }
    fn caret(&self) -> usize {
        0
    }
    fn recall(&self, _entry: &HistoryEntry, _caret: Option<usize>) {}
}

#[derive(Clone)]
struct Rig {
    text: TextEditingController,
    draft: Rc<Draft>,
    clipboard: ClipboardImage,
    history: HistoryController,
    asks: Asks,
}

thread_local! {
    static RIG: RefCell<Option<Rig>> = const { RefCell::new(None) };
    static SPENT: Cell<u32> = const { Cell::new(0) };
}

fn rig() -> Rig {
    let text = TextEditingController::default();
    let rig = Rig {
        draft: Rc::new(Draft {
            text: text.clone(),
            attached: RefCell::default(),
            edited: RefCell::default(),
        }),
        clipboard: ClipboardImage::default(),
        history: HistoryController::new(text.clone(), FocusNode::new(), Plain),
        text,
        asks: Asks::default(),
    };
    RIG.with(|slot| *slot.borrow_mut() = Some(rig.clone()));
    rig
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
    let rig = RIG.with(|slot| slot.borrow().clone().expect("a rig"));
    let area = TextArea::new().controller(rig.text.clone()).autofocus(true);
    let effects = ComposerEffects {
        thread: ThreadId::new(FAKE_THREAD),
        text: rig.text.clone(),
        draft: rig.draft.clone(),
        clipboard: rig.clipboard.clone(),
        history: rig.history,
        asks: rig.asks,
        child: area.into(),
    };
    MultiProvider::new()
        .with(Provider::value_shared(app.core.screens().clone()))
        .with(Provider::value_shared(app.core.features().clone()))
        .with(Provider::value_shared(Rc::new(hs)).update_should_notify(|_, _| false))
        .child(AnyWidget::from(effects))
        .into()
}

fn mounted() -> (Harness, Rig) {
    let rig = rig();
    let mut h = start_driven(false, 30, 4);
    h.wait_idle();
    let (server, _) = FakeServer::new();
    let spare = UiApp::new(Backend::Fake(server));
    h.t.pump_widget(localized(root(AppView::new(spare, view)), Lang::En));
    h.t.pump_for(ms(20));
    (h, rig)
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

fn answer(h: &mut Harness, rig: &Rig, result: Result<PathBuf, String>) {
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
    assert_eq!(
        rig.draft.attached.borrow().clone(),
        vec![PathBuf::from("/tmp/clip.png")]
    );
    assert_eq!(&*rig.text.text(), "[Image]");
    // the read is spent: here and in the model
    assert!(rig.clipboard.pending().is_none());
    h.settle();
    assert!(!waiting(&h, read.number));
    h.t.pump_for(ms(200));
    assert_eq!(rig.draft.attached.borrow().len(), 1, "once");
}

#[test]
fn a_failed_read_attaches_nothing_and_is_over() {
    let (mut h, rig) = mounted();
    let read = rig.clipboard.ask(&thread(), ms(0)).expect("a read");
    h.settle();
    answer(&mut h, &rig, Err("no image on the clipboard".to_owned()));
    assert!(rig.draft.attached.borrow().is_empty());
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
    assert!(rig.draft.attached.borrow().is_empty());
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
    rig.asks
        .ask([popovers::Intent::RecordMention("app://one".to_owned())]);
    rig.asks
        .ask([popovers::Intent::RecordMention("app://two".to_owned())]);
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
