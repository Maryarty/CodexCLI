//! The composition root: runs the app full screen, wiring the view (`ui`)
//! to the shell. This is `rtwk::run_app_with`'s body with the one
//! thing it lacks: `AppView::on_start`, which starts the shell as the root is
//! mounted (rtwk gap, the parity pack). The root is what `run_app_with`
//! makes: the overlay layer above the app, localizations and graphics
//! capabilities around it.

use rtwk::app::AppHost;
use rtwk::app::AppView;
use rtwk::app::HostOptions;
use rtwk::graphics::GraphicsScope;
use rtwk::l10n::TwkLocalizations;
use rtwk_core::app::App;
use rtwk_core::app::AppError;
use rtwk_core::app::AppOptions;
use rtwk_core::scroll::ScrollConfig;
use rtwk_core::style::Pen;
use rtwk_core::terminal::Emulator;
use rtwk_core::terminal::Terminal;
use rtwk_core::terminal::TerminalOptions;

use crate::app::UiApp;
use crate::app::view::view;
use crate::l10n::Lang;
use crate::services::shell;

/// The app as the tests host it: the view with the shell's `on_start`.
pub fn app_view(app: UiApp) -> AppView<UiApp> {
    AppView::new(app, view).on_start(shell::start)
}

/// The app under the overlay layer, with the app's theme at the root: what
/// the dialogs and routes below it read their tokens from.
pub fn root(view: AppView<UiApp>) -> rtwk::overlay::App {
    rtwk::overlay::App::new(view).theme(crate::app::theme::data())
}

/// `root` under rtwk's localizations for `lang`: what the app's own tables
/// (`l10n::lang`) and rtwk's built-in widget strings both read.
pub fn localized(root: impl Into<rtwk::AnyWidget>, lang: Lang) -> TwkLocalizations {
    TwkLocalizations::new(lang.widgets(), root)
}

/// How the terminal's screen buffer is chosen when opening the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenPolicy {
    /// Always draw on the alternate screen (`tui.alternate_screen = "always"`).
    Alternate,
    /// Always draw inline (`--no-alt-screen`, `tui.alternate_screen = "never"`).
    Inline,
    /// Choose after the terminal probe (`tui.alternate_screen = "auto"`): inline on
    /// Terminal.app over SSH, alternate screen elsewhere.
    Auto,
}

/// Terminal options for `policy`: with [`ScreenPolicy::Auto`] the screen is chosen post-probe
/// from [`rtwk_core::terminal::TerminalInfo`], falling back to inline on Terminal.app over SSH.
pub fn terminal_options(policy: ScreenPolicy) -> TerminalOptions {
    let base = TerminalOptions {
        normal_screen_mouse: false,
        ..TerminalOptions::default()
    };
    match policy {
        ScreenPolicy::Alternate => TerminalOptions {
            alternate_screen: true,
            ..base
        },
        ScreenPolicy::Inline => TerminalOptions {
            alternate_screen: false,
            ..base
        },
        ScreenPolicy::Auto => {
            base.screen_for(|info| !info.remote || info.emulator != Emulator::AppleTerminal)
        }
    }
}

/// Opens the terminal with `policy` (resolving [`ScreenPolicy::Auto`] from the probe).
pub fn open_terminal(policy: ScreenPolicy) -> Result<Terminal, AppError> {
    Terminal::open(terminal_options(policy)).map_err(AppError::from)
}

/// Opens the terminal and runs `app` until it quits.
pub fn run(app: UiApp) -> Result<(), AppError> {
    run_policy(app, ScreenPolicy::Auto)
}

/// As `run`; without `alternate_screen` the app is drawn inline, keeping the
/// terminal's scrollback (`--no-alt-screen`).
pub fn run_on(app: UiApp, alternate_screen: bool) -> Result<(), AppError> {
    run_policy(
        app,
        if alternate_screen {
            ScreenPolicy::Alternate
        } else {
            ScreenPolicy::Inline
        },
    )
}

/// Opens the terminal with `policy` and runs `app` until it quits.
pub fn run_policy(app: UiApp, policy: ScreenPolicy) -> Result<(), AppError> {
    let terminal = open_terminal(policy)?;
    run_with_terminal(app, terminal)
}

/// Runs `app` on an already-opened `terminal` until it quits.
pub fn run_with_terminal(app: UiApp, terminal: Terminal) -> Result<(), AppError> {
    let caps = terminal.info().caps.graphics;
    let app = app.with_color_mode(terminal.info().color_mode);
    let mut frame_loop = App::with_options(
        terminal,
        AppOptions {
            scroll: Some(ScrollConfig::default()),
            ..AppOptions::default()
        },
    )?;
    frame_loop.styles_mut().pen(&Pen::new());
    let lang = app.ui.lang;
    let root = root(app_view(app).with_handle(frame_loop.handle()));
    let localized = localized(root, lang);
    AppHost::of_widget(
        &mut frame_loop,
        GraphicsScope::new(caps, localized),
        HostOptions::default(),
    )
    .run(&mut frame_loop)
}
