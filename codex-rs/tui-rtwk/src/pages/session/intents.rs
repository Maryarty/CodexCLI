//! What the session page's keys ask for (Flutter's `Intent`s). A key is bound to an intent by a
//! `Shortcuts` (the page's own keys, the leader chords) or raised by a widget that takes keys
//! before the field (the composer's draft and mode layers: `Actions::maybe_invoke`); the page's
//! `Actions` (`session_page.rs`) do them while they are enabled.

use std::rc::Rc;

use rtwk::focus::Intent;

use codex_tui_core::keymap::ActionId;
use codex_tui_core::screens::select::reasoning::Direction;

use super::live::browse::Browse;
use super::transcript::{copy, find, select};
use crate::sheets::select::hud::Step as PresetStep;

macro_rules! intents {
    ($($(#[$doc:meta])* $name:ident $(($($field:ty),*))?;)*) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Debug, PartialEq)]
            pub struct $name $(($(pub $field),*))?;
            impl Intent for $name {}
        )*
    };
}

intents! {
    /// Ctrl+C: the side conversation ends, a feature takes it, the turn stops, or the app quits.
    InterruptIntent;
    /// Ctrl+D: a feature takes it, or the app quits on an empty draft while nothing runs.
    QuitIntent;
    /// Esc: the page's ladder (overlay, startup draft, browsing, reader, turn, backtrack).
    EscapeIntent;
    /// The hidden key: the debug menu over the chat.
    DebugMenuIntent;
    /// The transcript scrolls.
    ScrollIntent(Scroll);
    /// Tab: queues behind a running turn, submits otherwise.
    QueueDraftIntent;
    /// The newest queued message back to the composer (or the questions' editor opens).
    EditQueuedIntent;
    /// `←` on an empty composer: the agents page.
    AgentsIntent;
    /// `?`: the shortcut overlay above the composer.
    ShortcutsIntent;
    /// Tab / free F-key: toggles the open shortcut overlay between List and Keyboard.
    ToggleShortcutViewIntent;
    /// A configured interrupt binding other than the physical Escape.
    InterruptTurnIntent;
    /// The reasoning effort a step down or up.
    ReasoningIntent(Direction);
    /// `find_transcript` (F3): Find opens on the transcript the reader sees.
    FindIntent;
    /// `focus_activity` (F4): the keys of a list walk the folds of the turn details.
    FocusActivityIntent;
    /// `open_transcript` (Ctrl+T): the transcript shows its details, or goes back.
    OpenTranscriptIntent;
    /// The pager's close key returns the detailed transcript to compact mode.
    CloseTranscriptIntent;
    /// `select_transcript` (`leader [` by default): select mode on the transcript.
    SelectTranscriptIntent;
    /// `cycle_collaboration_mode` (Shift+Tab, hardwired): Plan and Default in turn.
    CycleModeIntent;
    /// The next (`true`) or previous allowed permission mode.
    PermissionsIntent(bool);
    /// `toggle_raw_output` (Alt+R, the same as `/raw`).
    RawOutputIntent;
    /// `toggle_side_conversation` (Ctrl+/ and its C0 byte).
    SideIntent;
    /// The live voice call of this thread.
    VoiceIntent;
    /// The live call's microphone mute.
    VoiceMuteIntent;
    /// `open_warnings` (F2): the warnings viewer over the chat.
    WarningsIntent;
    /// A key a feature owns (`features::actions`): its keymap action.
    FeatureKeyIntent(ActionId);
    /// A row of the banner shown chosen, or the banner dismissed.
    BannerIntent(Banner);
    /// A key of the `/presets` menu (`Step::Open`: the command ran).
    PresetsIntent(PresetStep);
    /// `change_host`: the empty conversation moves to the next backend.
    ChangeHostIntent;
    /// A key of the selection the reader holds (copy, copy and follow, let go).
    SelectionIntent(Held);
    /// A key of Find's table (`find::KEYS`).
    FindVerbIntent(find::Verb);
    /// A key of select mode's table (`select::KEYS`).
    SelectVerbIntent(select::Verb);
    /// A key of copy mode's table (`copy::KEYS`).
    CopyStepIntent(copy::Step);
    /// A key of the pager, taken by a page that only reads.
    PagerIntent(super::transcript::pager::Msg);
    /// A key of prompt browsing (`Browse::Details` opens the detailed transcript).
    BrowseIntent(Browse);
    /// A workspace shortcut from the focused pane's composer.
    WorkspaceIntent(super::side_pane::Msg);
    /// A command picked in a popup (`/…` runs).
    PickIntent(Rc<str>);
    /// The composer's Vim mode was switched on (`true`) or off: the page says so in a note.
    VimToggledIntent(bool);
}

/// Asks the page's `Actions` above `cx` to do `intent` (nothing happens where none is enabled).
pub fn raise<S: 'static>(cx: &mut rtwk::Cx<'_, S>, intent: impl Intent + PartialEq) {
    rtwk::focus::Actions::maybe_invoke(cx, &rtwk::focus::AnyIntent::new(intent));
}

/// What a key does to the selection the reader holds (oracle `handle_selection_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// Copy what is selected.
    Copy,
    /// Copy it and go back to the last row once it is delivered.
    CopyAndFollow,
    /// Let it go.
    Clear,
}

/// Where the transcript goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// PageUp (-1) and PageDown (1).
    Page(i8),
    /// The first row (Ctrl+Home, Alt+<).
    Top,
    /// The latest row (Ctrl+End, Alt+>).
    Latest,
}

/// What a key of the banner does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banner {
    Pick(usize),
    Dismiss,
}
