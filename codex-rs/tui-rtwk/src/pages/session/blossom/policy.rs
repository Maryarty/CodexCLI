//! Positive eligibility for the fresh-conversation decoration (oracle
//! `empty_state_animation/policy.rs` and `app/empty_state_policy.rs`): startup metadata is the
//! whole allowlist; every other entry of the transcript is activity, even one that draws nothing,
//! and ends the welcome for the thread.

use codex_tui_core::screens::startup::Action;
use codex_tui_core::threads::{Item, Notice, Transcript};

/// Whether `item` is startup metadata (oracle `is_startup_cell`: the session card, the startup
/// warnings, a deprecation notice, an available update, the server version warning and the
/// session notice of a usage-limit reset). The session header is not an entry: the transcript
/// draws it from the thread's facts.
pub fn is_startup(item: &Item) -> bool {
    matches!(
        item,
        Item::StartupWarning(_)
            | Item::Deprecation { .. }
            | Item::Notice(
                Notice::SessionInfo(_)
                    | Notice::UpdateAvailable { .. }
                    | Notice::ServerVersion { .. }
                    | Notice::ResetAvailable { .. }
            )
    )
}

/// The transcript holds startup metadata and nothing else.
pub fn startup_only(transcript: &Transcript) -> bool {
    transcript.iter().all(|(_, item)| is_startup(item))
}

/// The configured welcome animation opt-out (oracle `MotionMode::from_animations_enabled(
/// settings.animations && settings.effects.welcome)`).
pub fn welcome_enabled(animations: bool, welcome: bool) -> bool {
    animations && welcome
}

/// Only a fresh conversation (or `/new` while running) shows the startup blossom; a pending
/// `resume` or `fork` launch shows its loading status instead (`StartupDraftSessionAction`).
pub fn action_allows(launching: Option<Action>) -> bool {
    launching.is_none()
}
