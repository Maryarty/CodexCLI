//! The debug-menu entries of the footer (`chat/footer_*`): one footer state
//! per oracle snapshot of `bottom_pane/footer.rs` `footer_snapshots`, drawn by
//! the real `Footer` widget over the model a fixture script makes (the oracle
//! builds `FooterProps` by hand; here a thread, a token count or a started
//! turn make the same state).

use std::rc::Rc;

use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::threads::ThreadModel;

use crate::app::debug::{DebugEntry, EntryOpen};
use crate::pages::session::thread_ui::ThreadUi;
use crate::sheets::dialogs::{Panel, shortcut_panel_fixed};

use super::FooterSlot;

const IDLE: &str = include_str!("fixtures/footer_idle.jsonl");
const RUNNING: &str = include_str!("fixtures/footer_running.jsonl");
const CONTEXT_72: &str = include_str!("fixtures/footer_context_72.jsonl");
const TOKENS_USED: &str = include_str!("fixtures/footer_tokens_used.jsonl");
const OVERLAY: &str = include_str!("fixtures/footer_overlay.jsonl");
const OVERLAY_MODES: &str = include_str!("fixtures/footer_overlay_modes.jsonl");
const OVERLAY_RUNNING: &str = include_str!("fixtures/footer_overlay_running.jsonl");

/// The shortcut overlay as the oracle's footer draws it for `ShortcutOverlay` (`lines`): the
/// panel alone, with the rows the model's flags decide; `esc_primed` is `esc_backtrack_hint`,
/// `enhanced` is the terminal telling Shift+Enter from Enter (`insert_newline` as `⇧enter`).
#[derive(Clone, PartialEq)]
struct Overlay {
    esc_primed: bool,
    enhanced: bool,
}

impl_widget!(stateless eq Overlay);

impl StatelessWidget for Overlay {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let running = select::<ThreadModel, bool, _>(cx, |thread| thread.is_running());
        let panel = Panel {
            running,
            esc_primed: self.esc_primed,
            enhanced: self.enhanced,
            ..Panel::default()
        }
        .with_flags(cx);
        shortcut_panel_fixed(cx, panel)
    }
}

/// The passive footer of a standalone composer with `draft_empty`; the page's agents hint is off
/// as in the oracle's default key hints.
fn passive_footer(draft_empty: bool) -> AnyWidget {
    let ui = Rc::new(ThreadUi::default());
    if !draft_empty {
        ui.composer.text.set_text("draft");
    }
    FooterSlot::new(ui).agents(false).into()
}

/// The entries of this directory.
pub fn debug_entries() -> Vec<DebugEntry> {
    let mut entries = vec![
        DebugEntry {
            name: "footer_shortcuts_default",
            description: "the idle footer: ? for shortcuts and the context left",
            script: IDLE,
            open: EntryOpen::Route(|_| passive_footer(true)),
        },
        DebugEntry {
            name: "footer_shortcuts_context_running",
            description: "a running turn with 72% of the context left",
            script: CONTEXT_72,
            open: EntryOpen::Route(|_| passive_footer(true)),
        },
        DebugEntry {
            name: "footer_context_tokens_used",
            description: "tokens counted, the window unknown: 123K used",
            script: TOKENS_USED,
            open: EntryOpen::Route(|_| passive_footer(true)),
        },
        DebugEntry {
            name: "footer_composer_has_draft_queue_hint_enabled",
            description: "a running turn and a draft: tab to queue message",
            script: RUNNING,
            open: EntryOpen::Route(|_| passive_footer(false)),
        },
        DebugEntry {
            name: "footer_ctrl_c_quit_idle",
            description: "the quit reminder: ctrl c again to quit",
            script: IDLE,
            open: EntryOpen::Route(|_| FooterSlot::quit(Rc::new(ThreadUi::default())).into()),
        },
        DebugEntry {
            name: "footer_esc_hint_idle",
            description: "esc esc to edit previous message",
            script: IDLE,
            open: EntryOpen::Route(|_| FooterSlot::esc_idle(Rc::new(ThreadUi::default())).into()),
        },
        DebugEntry {
            name: "footer_esc_hint_primed",
            description: "esc again to edit previous message",
            script: IDLE,
            open: EntryOpen::Route(|_| FooterSlot::esc_primed(Rc::new(ThreadUi::default())).into()),
        },
        DebugEntry {
            name: "footer_shortcuts_shift_and_esc",
            description: "the shortcut overlay with the backtrack primed and Shift+Enter for the new line",
            script: OVERLAY,
            open: EntryOpen::Route(|_| {
                Overlay {
                    esc_primed: true,
                    enhanced: true,
                }
                .into()
            }),
        },
        DebugEntry {
            name: "footer_shortcuts_collaboration_modes_enabled",
            description: "the shortcut overlay with the collaboration modes on (Change mode)",
            script: OVERLAY_MODES,
            open: EntryOpen::Route(|_| {
                Overlay {
                    esc_primed: false,
                    enhanced: false,
                }
                .into()
            }),
        },
        DebugEntry {
            name: "footer_shortcuts_running",
            description: "the shortcut overlay while a turn runs (Queue message, Interrupt)",
            script: OVERLAY_RUNNING,
            open: EntryOpen::Route(|_| {
                Overlay {
                    esc_primed: false,
                    enhanced: false,
                }
                .into()
            }),
        },
    ];
    entries.extend(super::effort::debug_entries());
    entries
}
