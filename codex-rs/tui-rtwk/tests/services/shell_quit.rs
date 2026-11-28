//! Quitting waits until the commands already sent have reached the server: the cancel a sign-in
//! sends on its way out is never lost to the quit that follows it (oracle `cancel_auth_if_active`
//! awaits the cancel before the process leaves). The server is a small scripted host that
//! answers the launch facts and the login and records the cancel only after a delay (it keeps the
//! command's `Held` until then, as the host's connectors do); the app is the real one on the frame
//! loop that ends at a quit.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::disallowed_methods)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codex_tui_core::app::AppEv;
use codex_tui_core::app::effects::Ask as HostAsk;
use codex_tui_core::ids::{BackendId, ConnEpoch};
use codex_tui_core::screens::ScreenEv;
use codex_tui_core::screens::onboarding::auth::{AuthResult, Offer, Outcome};
use codex_tui_core::screens::onboarding::{Ask, Ev, Facts};
use codex_tui_rtwk::app::UiApp;
use codex_tui_rtwk::app::run::app_view;
use codex_tui_rtwk::services::shell::{
    Backend, BackendTask, Connector, Dispatch, IngressTx, emit, next_dispatch_held,
};
use rtwk_test::{Options, Tester};
use tokio::sync::mpsc::UnboundedReceiver;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .expect("runtime")
    })
}

/// A host that offers the ChatGPT sign-in and takes `delay` to cancel a login (for ever, when
/// `delay` is `None`).
struct Host {
    delay: Option<Duration>,
    cancelled: Arc<Mutex<Vec<String>>>,
}

impl Connector for Host {
    fn run(
        self: Box<Self>,
        ingress: IngressTx,
        mut commands: UnboundedReceiver<Dispatch>,
        epoch: ConnEpoch,
    ) -> BackendTask {
        Box::pin(async move {
            emit(&ingress, epoch, AppEv::Connected);
            while let Some((command, _, _held)) =
                next_dispatch_held(&mut commands, BackendId::default(), epoch).await
            {
                let Some(HostAsk::Startup { ask }) = command.host_ask() else {
                    continue;
                };
                match ask {
                    Ask::Facts { request } => emit(
                        &ingress,
                        epoch,
                        screen(Ev::Facts {
                            request: *request,
                            facts: Facts {
                                sign_in: Some(Offer {
                                    chatgpt: true,
                                    api_key: true,
                                    ..Offer::default()
                                }),
                                ..Facts::default()
                            },
                        }),
                    ),
                    Ask::Login { request, .. } => emit(
                        &ingress,
                        epoch,
                        screen(Ev::Auth(AuthResult {
                            request: *request,
                            outcome: Outcome::Browser {
                                login_id: "login-1".into(),
                                url: "https://auth.example/login".into(),
                            },
                        })),
                    ),
                    Ask::CancelLogin { login_id } => {
                        match self.delay {
                            Some(delay) => tokio::time::sleep(delay).await,
                            None => std::future::pending().await,
                        }
                        self.cancelled.lock().unwrap().push(login_id.clone());
                    }
                    _ => {}
                }
            }
        })
    }
}

fn screen(ev: Ev) -> AppEv {
    AppEv::Screen(ScreenEv::Onboarding(ev))
}

/// Frames until `ready` holds, on the real clock the host's tasks run by.
fn until(t: &mut Tester, what: &str, mut ready: impl FnMut(&mut Tester) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready(t) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        t.pump_for(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The app on `host` at the sign-in menu.
fn at_the_menu(host: Host, wait: Option<Duration>) -> Tester {
    let mut t = Tester::with(Options::new().size(100, 30));
    let mut app = UiApp::new(Backend::Connector(Box::new(host)));
    if let Some(wait) = wait {
        app = app.with_shutdown_wait(wait);
    }
    t.pump_app(app_view(app));
    until(&mut t, "the sign-in menu", |t| {
        t.screen().contains("Sign in with ChatGPT")
    });
    t
}

/// The app on `host`, signed in as far as the browser link of a ChatGPT login.
fn at_the_browser_link(host: Host, wait: Option<Duration>) -> Tester {
    let mut t = at_the_menu(host, wait);
    t.press("enter");
    until(&mut t, "the browser link", |t| {
        t.screen().contains("Finish signing in via your browser")
    });
    t
}

/// `Intent::Exit` sends the cancel of a login and the page quits at once: the app ends only
/// after the host has recorded the cancel, however long it takes.
#[test]
fn quitting_a_sign_in_waits_until_the_cancel_is_recorded() {
    let _guard = rtwk_tokio::enter(runtime());
    let cancelled = Arc::new(Mutex::new(Vec::new()));
    let mut t = at_the_browser_link(
        Host {
            delay: Some(Duration::from_millis(300)),
            cancelled: cancelled.clone(),
        },
        None,
    );
    let asked = Instant::now();
    t.press("ctrl+c");
    until(&mut t, "the app to end", |t| !t.is_running());
    assert_eq!(*cancelled.lock().unwrap(), ["login-1"]);
    assert!(asked.elapsed() >= Duration::from_millis(300));
}

/// A host that never settles the cancel does not hold the quit for ever: the app ends once the
/// shutdown wait is up.
#[test]
fn a_cancel_the_host_never_settles_holds_the_quit_only_for_the_wait() {
    let _guard = rtwk_tokio::enter(runtime());
    let cancelled = Arc::new(Mutex::new(Vec::new()));
    let wait = Duration::from_millis(400);
    let mut t = at_the_browser_link(
        Host {
            delay: None,
            cancelled: cancelled.clone(),
        },
        Some(wait),
    );
    let asked = Instant::now();
    t.press("ctrl+c");
    t.pump_for(Duration::from_millis(100));
    assert!(t.is_running(), "the quit waits for the cancel");
    until(&mut t, "the app to end", |t| !t.is_running());
    assert!(asked.elapsed() >= wait);
    assert!(asked.elapsed() < Duration::from_secs(5));
    assert_eq!(*cancelled.lock().unwrap(), Vec::<String>::new());
}

/// With nothing sent that the host has not settled, the quit is at once: here the host would
/// never settle a cancel, and there is none.
#[test]
fn a_quit_with_nothing_outstanding_ends_at_once() {
    let _guard = rtwk_tokio::enter(runtime());
    let mut t = at_the_menu(
        Host {
            delay: None,
            cancelled: Arc::default(),
        },
        None,
    );
    let asked = Instant::now();
    t.press("ctrl+c");
    until(&mut t, "the app to end", |t| !t.is_running());
    assert!(asked.elapsed() < Duration::from_secs(2));
}
