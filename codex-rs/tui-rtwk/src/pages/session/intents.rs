//! What the session page's keys ask for (Flutter's `Intent`s). A key is bound to an intent by a
//! `Shortcuts` (the page's own keys, the leader chords) or raised by a widget that takes keys
//! before the field (the composer's draft and mode layers: `Actions::maybe_invoke`); the page's
//! `Actions` (`session_page.rs`) do them while they are enabled.

use std::rc::Rc;

use rtwk::focus::Intent;

use codex_tui_core::screens::select::reasoning::Direction;

use super::chat_keys::ChatKey;
use super::live::browse::Browse;
use super::transcript::selection::Key as SelectionKey;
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
    /// Esc: the page's ladder (overlay, startup draft, editor, locks, browsing, reader, turn,
    /// backtrack).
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
    /// A configured interrupt binding other than the physical Escape.
    InterruptTurnIntent;
    /// The reasoning effort a step down or up.
    ReasoningIntent(Direction);
    /// A key action of the chat (`chat_keys.rs`).
    ChatKeyIntent(ChatKey);
    /// A row of the banner shown chosen, or the banner dismissed.
    BannerIntent(Banner);
    /// A key of the `/presets` menu (`Step::Open`: the command ran).
    PresetsIntent(PresetStep);
    /// `change_host`: the empty conversation moves to the next backend.
    ChangeHostIntent;
    /// A key of the transcript's selection (copy, copy and follow, clear).
    SelectionIntent(SelectionKey);
    /// A key of prompt browsing (`Browse::Details` opens the detailed transcript).
    BrowseIntent(Browse);
    /// A workspace shortcut from the focused pane's composer.
    WorkspaceIntent(super::side_pane::Msg);
    /// A command picked in a popup (`/…` runs).
    PickIntent(Rc<str>);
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
