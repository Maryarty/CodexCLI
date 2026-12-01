//! What the slash popup is told of the session: the commands that exist now. The data, the
//! filtering and the rows are core's (`commands`) and the popup controller's
//! (`composer/popups.rs`); the `$` and `@` popups' sources are `ComposerEffects`'s.

use rtwk::Cx;
use rtwk::provider::select;

use codex_tui_core::app::facts::TuiSettings;
use codex_tui_core::commands::{CommandFlags, CommandPopupFlags, ServiceTierCommand};
use codex_tui_core::features::DaybreakSetting;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::ThreadModel;
use codex_tui_core::threads::daybreak::Row;

use super::composer::popups::SlashSetup;

/// What the slash popup is made of, the slice of the app's states it draws: the service-tier
/// commands of the thread's model and the gates of the commands. A composer `select`s it, so it
/// wakes when these change and not on every change of any screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Slash {
    tiers: Vec<ServiceTierCommand>,
    flags: CommandFlags,
    /// What the `/daybreak` entry offers; none lists no entry.
    daybreak: Option<Row>,
}

/// What the thread says of Daybreak: the choice it holds and the provider it runs on
/// (`DaybreakSetting`), with the `[tui]` settings that gate the choice. The entry is derived at
/// the draw, not copied into the command flags, so it follows the thread's provider.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    saved: Option<bool>,
    provider: Option<String>,
    tui: TuiSettings,
}

impl Thread {
    pub fn of(thread: &ThreadModel, tui: &TuiSettings) -> Thread {
        Thread {
            saved: codex_tui_core::features::daybreak_of(thread.view()),
            provider: thread.screen_slots().chat.provider.clone(),
            tui: *tui,
        }
    }
}

/// What the `/daybreak` entry offers `thread`, derived from the screens as the popup derives it:
/// the entry the composer's sparkle needs to tell `/daybreak` from a message while it is typed.
pub fn daybreak_row<S: 'static>(cx: &mut Cx<'_, S>, thread: Thread) -> Option<Row> {
    select::<ScreenStates, Option<Row>, _>(cx, move |states| {
        DaybreakSetting::new(thread.saved, thread.provider.clone(), states, &thread.tui)
            .row(&states.chat.access)
    })
}

/// The slice of `states` the popup draws for a thread whose model is `model`.
pub fn slash(states: &ScreenStates, model: Option<&str>, thread: &Thread) -> Slash {
    let tiers = codex_tui_core::screens::chat::facts::tier_commands(
        &states.chat.status,
        model,
        &states.select.catalog,
        &states.chat.service_tiers,
    );
    let mut flags = states.chat.flags;
    flags.service_tier_commands_enabled = !tiers.is_empty();
    let daybreak = DaybreakSetting::new(thread.saved, thread.provider.clone(), states, &thread.tui)
        .row(&states.chat.access);
    Slash {
        tiers,
        flags,
        daybreak,
    }
}

/// What the slash popup is told of the session: the commands that exist now, `/daybreak`'s entry
/// as the thread offers it, and the service-tier commands the model adds.
pub fn setup(slash: &Slash) -> SlashSetup {
    let mut flags = slash.flags;
    flags.daybreak_command_description = slash.daybreak.map(crate::features::daybreak_row);
    SlashSetup {
        flags: CommandPopupFlags::from(flags),
        tiers: slash.tiers.clone(),
    }
}
