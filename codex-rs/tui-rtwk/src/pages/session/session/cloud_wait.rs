//! The empty conversation moves to a Cloud backend (oracle `cloud_switch_wait.rs`): the draft
//! stays editable and nothing is submitted while Cloud prepares the destination; the footer's
//! own `CloudHint` (`footer/flash.rs`) selects `SessionSlice::cloud_switch` and runs the 50 ms
//! refusal timer.

use codex_tui_core::app::{CloudSwitch, SessionSlice};
use codex_tui_core::screens::composer::restricted::Restricted;

/// The composer edits and submits nothing while Cloud is asked (`handle_restricted_key` with
/// `RestrictedInputMode::DraftHandoff`): Enter, Tab and the queue key are swallowed. A refusal
/// restricts nothing: the draft is the user's again.
pub(super) fn restricted(session: &SessionSlice) -> Option<Restricted> {
    (session.cloud_switch == Some(CloudSwitch::Connecting)).then_some(Restricted::DraftHandoff)
}
