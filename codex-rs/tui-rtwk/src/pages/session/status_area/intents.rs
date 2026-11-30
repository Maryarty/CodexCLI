//! Intents and rtwk `Actions` / `Shortcuts` wiring owned by the `StatusArea`
//! node (`session-page-tree.md` §3):
//! - [`PickBanner`]: pick numbered option `row` of the visible inline banner
//! - [`DismissBanner`]: dismiss the visible inline banner
//! - [`ChangeHost`]: cycle the new-conversation backend while `BackendControl` shows

use rtwk::focus::{Actions, AnyIntent, CallbackAction, Intent, Shortcuts};
use rtwk::{AnyWidget, Handler};

use codex_tui_core::keymap::Keymap;
use codex_tui_core::keymap::actions::GLOBAL_CHANGE_HOST;

/// Pick row `row` (0-based) of the visible inline banner (`DraftKeys` intent, tree §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PickBanner {
    pub row: usize,
}

impl Intent for PickBanner {}

/// Dismiss the visible inline banner (`DraftKeys` intent, tree §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DismissBanner;

impl Intent for DismissBanner {}

/// Cycle the new-conversation backend while `BackendControl` shows (page action, tree §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChangeHost;

impl Intent for ChangeHost {}

/// Handlers and live `enabled(..)` flags for [`with_actions`].
pub(in crate::pages::session) struct StatusAreaHandlers {
    pub change_host_enabled: bool,
    pub on_change_host: Handler<ChangeHost>,
    pub banner_pick_enabled: bool,
    pub on_pick_banner: Handler<PickBanner>,
    pub banner_dismiss_enabled: bool,
    pub on_dismiss_banner: Handler<DismissBanner>,
}

/// Mounts the `StatusArea` `Actions` (`CallbackAction::enabled(..)`)
/// and the `ChangeHost` `Shortcuts` sequence layer (`sequence_timeout(None)`)
/// around `child`.
pub(in crate::pages::session) fn with_actions(
    keymap: &Keymap,
    handlers: StatusAreaHandlers,
    child: AnyWidget,
) -> AnyWidget {
    let bindings: Vec<(String, AnyIntent)> = crate::keymap::names(keymap, GLOBAL_CHANGE_HOST)
        .into_iter()
        .map(|keys| (keys, AnyIntent::new(ChangeHost)))
        .collect();
    let child: AnyWidget = if bindings.is_empty() {
        child
    } else {
        Shortcuts::new(bindings, child)
            .sequence_timeout(None)
            .into()
    };
    Actions::new(child)
        .action(CallbackAction::new(handlers.on_change_host).enabled(handlers.change_host_enabled))
        .action(CallbackAction::new(handlers.on_pick_banner).enabled(handlers.banner_pick_enabled))
        .action(
            CallbackAction::new(handlers.on_dismiss_banner)
                .enabled(handlers.banner_dismiss_enabled),
        )
        .into()
}
