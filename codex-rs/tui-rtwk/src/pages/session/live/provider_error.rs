//! Provider-error lock type (`Lock`) and legacy key helper.
//!
//! The `ProviderLock` widget (notice card, footer, taps, `Focus` + `KeyBindings`) now lives in
//! `pages/session/composer_slot/provider_lock.rs`. `keys` stays only while `session/input.rs`
//! (held by another slice) still calls it; once `session/input.rs` drops its provider-error
//! bindings, `Lock` moves into `composer_slot/provider_lock.rs` and this file is deleted whole.

use rtwk::focus::KeyPress;

use codex_tui_core::keymap::{Keymap, fixed};

use crate::keymap::presses;
use crate::pages::session::session_page::ChatMsg;

/// Why the server refused the chat: the failure's kind and the ids of the
/// providers it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::pages::session) enum Lock {
    /// The chat's provider is not the one Codex uses now.
    Mismatch { provider: String, current: String },
    /// The chat's provider has no configuration any more.
    NotConfigured { provider: String },
    /// The organization requires another provider.
    PolicyProvider { provider: String, required: String },
    /// The chat's provider is the required one, its settings are not.
    PolicySettings,
}

impl Lock {
    /// The kind of a typed failure, read as the server sends it (`type` and the
    /// camelCase ids): the view never names the protocol's type.
    ///
    /// NEED(core): a projection on the thread (`ThreadModel::provider_lock`);
    /// this reads the wire shape until core carries one.
    pub(in crate::pages::session) fn of(value: &serde_json::Value) -> Option<Lock> {
        let id = |name: &str| value.get(name)?.as_str().map(str::to_owned);
        match value.get("type")?.as_str()? {
            "modelProviderMismatch" => Some(Lock::Mismatch {
                provider: id("modelProvider")?,
                current: id("currentModelProvider")?,
            }),
            "modelProviderNotConfigured" => Some(Lock::NotConfigured {
                provider: id("modelProvider")?,
            }),
            "modelProviderPolicyConflict" => {
                let (provider, required) = (id("modelProvider")?, id("requiredModelProvider")?);
                Some(if provider == required {
                    Lock::PolicySettings
                } else {
                    Lock::PolicyProvider { provider, required }
                })
            }
            _ => None,
        }
    }
}

/// Legacy key list kept only until `session/input.rs` drops its provider-error `Focus` bindings
/// (runtime keys are handled first by `composer_slot::ProviderLock`).
pub(in crate::pages::session) fn keys(
    keymap: &Keymap,
    can_continue: bool,
) -> Vec<(KeyPress, ChatMsg)> {
    let mut actions = vec![(fixed::PROVIDER_NEW, ChatMsg::ProviderNew)];
    if can_continue {
        actions.push((fixed::PROVIDER_CONTINUE, ChatMsg::ProviderContinue));
    }
    actions
        .into_iter()
        .flat_map(|(id, msg)| {
            presses(keymap, id)
                .into_iter()
                .map(move |key| (key, msg.clone()))
        })
        .collect()
}
