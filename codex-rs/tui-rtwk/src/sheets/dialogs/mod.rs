//! `dialogs`: the view half of S23 (the small dialogs): the shortcut overlay,
//! and the warnings viewer. They share one host widget that
//! reads which dialog the model holds (`core::screens::dialogs::Open`) through
//! a provider projection and returns what the user does as intents.
//! Oracle: `bottom_pane/shortcut_overlay.rs`, `warnings_view.rs`,
//! (`/feedback` is `features/feedback`.)

mod dialog;
mod prompt_entries;
mod shortcuts;
mod warnings;

use rtwk::focus::{Actions, AnyIntent, CallbackAction, Focus, Intent, Shortcuts};
use rtwk::overlay::{DialogResult, show_dialog};
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::keymap::{ActionId, Stroke};

pub use dialog::Page;
pub use shortcuts::{ShortcutGuideKeys, ShortcutView, keyboard_fits_width};

use crate::app::debug::DebugEntry;
use crate::app::debug::DebugOpen;
use crate::app::debug::EntryOpen;
use crate::keymap::guide::OFF_DIAGRAM_OVERRIDES;

pub mod strings;

/// What the bottom pane tells the shortcut overlay (the oracle's `FooterProps`): `running` is
/// the turn, `Queue message` and `Interrupt` for `Send message` and `Quit`; `queue` is
/// `queue_submissions`, which makes the same `Queue message` of the send key before the session
/// is configured; `agents`: the empty prompt's `←` opens the agents page here, and the panel names
/// it when the thread's facts allow it (`hints.agents`); `esc_primed` is `esc_backtrack_hint`: the
/// first Esc has primed the backtrack, so the edit-last-message row asks for one `esc`;
/// `enhanced` is `enhanced_keys_supported`: the terminal tells Shift+Enter from Enter, so the
/// new-line row names it (`⇧enter`); `modes` is `collaboration_modes_enabled`: the `Change mode`
/// row; `voice` is the `/voice` command being on in this conversation: the `Voice` row;
/// `is_wsl`: Paste image uses `⌃⌥v` under WSL; `view`: List or base Keyboard diagram;
/// `leave_room`: cap the action list inside the fullscreen owned transcript so conversation rows
/// stay visible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panel {
    pub running: bool,
    pub agents: bool,
    pub queue: bool,
    pub esc_primed: bool,
    pub enhanced: bool,
    pub modes: bool,
    pub voice: bool,
    pub is_wsl: bool,
    pub view: ShortcutView,
    pub leave_room: bool,
    pub overrides: &'static [(ActionId, Stroke)],
}

impl Panel {
    /// The two rows the conversation's flags decide (`collaboration_modes_enabled`,
    /// `voice_command_enabled` less the side conversation): set from the screens' model where
    /// the app provides it.
    pub fn with_flags<S: 'static>(self, cx: &mut Cx<'_, S>) -> Panel {
        if rtwk::provider::Provider::<codex_tui_core::screens::ScreenStates>::maybe_of(cx, false)
            .is_none()
        {
            return self;
        }
        let (modes, voice) =
            rtwk::provider::select::<codex_tui_core::screens::ScreenStates, _, _>(cx, |states| {
                let flags = &states.chat.flags;
                (
                    flags.collaboration_modes_enabled,
                    flags.voice_command_enabled && !flags.side_conversation_active,
                )
            });
        Panel {
            modes,
            voice,
            ..self
        }
    }
}

/// The shortcut overlay's body for a bottom pane, and its close hint (the
/// footer's line while it is open). Oracle: `shortcut_overlay.rs`.
///
/// The panel is a `Flexible` that outweighs the reader's gap
/// beside it (flex 1, `transcript::follow::gap`): it takes the rows it needs
/// before the gap's one.
pub fn shortcut_panel<S: 'static>(cx: &mut Cx<'_, S>, state: Panel) -> (AnyWidget, &'static str) {
    panel_of(cx, state, true)
}

/// `shortcut_panel` in a column of its own kind: the panel takes the rows it has, at most the
/// room it is given, and what is left is the next child's (the oracle's composer harness, where
/// the composer fills the area under the overlay and the footer keeps the last row).
pub fn shortcut_panel_fixed<S: 'static>(cx: &mut Cx<'_, S>, state: Panel) -> AnyWidget {
    panel_of(cx, state, false).0
}

fn panel_of<S: 'static>(
    cx: &mut Cx<'_, S>,
    state: Panel,
    flexible: bool,
) -> (AnyWidget, &'static str) {
    let tokens = crate::app::theme::Tokens::of(cx);
    let s = strings::of(cx);
    let keymap = crate::keymap::keymap(cx);
    let guide_keys = ShortcutGuideKeys::from_keymap(&keymap);
    let agents = state.agents
        && rtwk::provider::Provider::<codex_tui_core::screens::ScreenStates>::maybe_of(cx, false)
            .is_some()
        && rtwk::provider::select::<codex_tui_core::screens::ScreenStates, bool, _>(cx, |states| {
            states.chat.facts.agents_navigation
        });
    let sections = shortcuts::resolve(s, &keymap, Panel { agents, ..state });
    (
        shortcuts::panel(cx, s, &tokens, sections, state, guide_keys, flexible),
        s.shortcuts_close,
    )
}

/// Interactive standalone shortcut overlay route for debug entries and oracle widget tests
/// (`shortcut_overlay_tests.rs`): toggles between List and Keyboard on the runtime guide key.
#[derive(Clone, PartialEq)]
struct ShortcutOverlayRoute {
    panel: Panel,
}

#[derive(Clone, Copy, Default)]
struct ShortcutOverlayRouteState {
    view: ShortcutView,
}

#[derive(Clone, Debug, PartialEq)]
struct ToggleOverlayView;

impl Intent for ToggleOverlayView {}

impl StatefulWidget for ShortcutOverlayRoute {
    type State = ShortcutOverlayRouteState;

    fn create_state(&self) -> ShortcutOverlayRouteState {
        ShortcutOverlayRouteState {
            view: self.panel.view,
        }
    }
}

impl_widget!(stateful eq ShortcutOverlayRoute);

impl State for ShortcutOverlayRouteState {
    type Widget = ShortcutOverlayRoute;
    type Msg = ();

    fn update(&mut self, (): (), _: &ShortcutOverlayRoute, _: &mut Cx<'_, Self>) -> Rebuild {
        self.view = self.view.other();
        Rebuild::Yes
    }

    fn build(&self, widget: &ShortcutOverlayRoute, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let keymap = crate::keymap::keymap(cx);
        let guide_keys = ShortcutGuideKeys::from_keymap(&keymap);
        let panel = Panel {
            view: self.view,
            ..widget.panel
        };
        let content = Focus::new(shortcut_panel_fixed(cx, panel)).autofocus();
        let on_toggle = CallbackAction::new(cx.map(|_: ToggleOverlayView| ()));
        let actions = Actions::new(content).action(on_toggle);
        if let Some(name) = guide_keys.view_name() {
            Shortcuts::new([(name, AnyIntent::new(ToggleOverlayView))], actions)
                .include_repeats(false)
                .into()
        } else {
            actions.into()
        }
    }
}

const SHORTCUT_OVERLAY_FIXTURE: &str = include_str!("fixtures/shortcut_overlay.jsonl");

fn oracle_footer_panel() -> Panel {
    Panel {
        running: true,
        agents: true,
        modes: true,
        voice: true,
        ..Panel::default()
    }
}

/// What the debug menu lists for this directory: one entry per dialog worth
/// opening, on the model a fixture script made.
pub fn debug_entries() -> Vec<DebugEntry> {
    let entries = [
        (
            "shortcut_overlay",
            "the shortcut overlay, list page",
            SHORTCUT_OVERLAY_FIXTURE,
        ),
        (
            "warnings",
            "the warnings viewer, two warnings",
            include_str!("fixtures/warnings.jsonl"),
        ),
        (
            "warnings_long",
            "the warnings viewer, a long text",
            include_str!("fixtures/warnings_long.jsonl"),
        ),
    ];
    let mut all: Vec<DebugEntry> = entries
        .into_iter()
        .map(|(name, description, script)| DebugEntry {
            name,
            description,
            script,
            open: EntryOpen::Dialog(match name {
                "shortcut_overlay" => |_| dialog::SmallDialog::of(Page::Shortcuts).into(),
                "warnings" | "warnings_long" => |_| dialog::SmallDialog::of(Page::Warnings).into(),
                _ => |_| dialog::SmallDialog::of(Page::Shortcuts).into(),
            }),
        })
        .collect();
    all.extend([
        DebugEntry {
            name: "shortcut_overlay_custom_wsl",
            description: "the shortcut overlay with runtime bindings and WSL paste",
            script: SHORTCUT_OVERLAY_FIXTURE,
            open: EntryOpen::Route(|_| {
                ShortcutOverlayRoute {
                    panel: Panel {
                        running: false,
                        agents: true,
                        esc_primed: true,
                        enhanced: true,
                        modes: true,
                        voice: true,
                        is_wsl: true,
                        ..Panel::default()
                    },
                }
                .into()
            }),
        },
        DebugEntry {
            name: "shortcut_overlay_footer_small",
            description: "the shortcut overlay footer panel (default oracle props)",
            script: SHORTCUT_OVERLAY_FIXTURE,
            open: EntryOpen::Route(|_| {
                ShortcutOverlayRoute {
                    panel: oracle_footer_panel(),
                }
                .into()
            }),
        },
        DebugEntry {
            name: "shortcut_overlay_off_diagram",
            description: "the shortcut overlay with off-US-diagram keys (F13 and é)",
            script: SHORTCUT_OVERLAY_FIXTURE,
            open: EntryOpen::Route(|_| {
                ShortcutOverlayRoute {
                    panel: Panel {
                        overrides: OFF_DIAGRAM_OVERRIDES,
                        ..oracle_footer_panel()
                    },
                }
                .into()
            }),
        },
    ]);
    all.extend(prompt_entries::entries());
    all
}

/// Opens the dialog of `page` from the widget that asks (`show_dialog`); what the user decides
/// returns as intents.
pub fn open_page<S>(cx: &mut Cx<'_, S>, page: Page) -> DialogResult<()> {
    show_dialog(
        cx,
        move |_| dialog::SmallDialog::of(page).into(),
        crate::sheets::sheet_options(),
    )
}

/// F2 and `/warnings`: the viewer over the warnings the session retains (with none it shows
/// its empty page, `No warnings`).
pub fn open_warnings<S>(cx: &mut Cx<'_, S>) -> DialogResult<()> {
    open_page(cx, Page::Warnings)
}

/// Opens the dialogs with no seeded model (debug menu): nothing to show.
pub fn open_empty() -> DebugOpen {
    DebugOpen::Dialog(|_| AnyWidget::default())
}
