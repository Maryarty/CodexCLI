//! The tree's `FooterSlot` node (`docs/rtwk-port/session-page-tree.md` §1):
//! one `ListenableBuilder` over `modes`, `draft` and `composer` choosing one child, in the
//! reader's mode footers (`footers::in_modes`: Find, select, copy, a fold in focus). The
//! composer's own searches (Ctrl+R, Vim's `/`) are `ComposerFooter`'s, around the slot.
//! `Targets::of` is selected only while `ui.modes.primed()` is true (zero `O(transcript)` work
//! during streaming).

use std::rc::Rc;

use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::gestures::SelectionAreaController;
use rtwk::provider::{Provider, select};
use rtwk::{AnyWidget, Cx, StatelessWidget, impl_widget};

use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::pages::session::thread_ui::ThreadUi;
use crate::pages::session::transcript::follow::Back;
use crate::pages::session::transcript::{self, TranscriptModes, footers};

use super::flash::{Flash, Lead};
use super::{close_hint, esc_idle_line, esc_primed_line, quit_line};

#[derive(Clone, PartialEq)]
enum Mode {
    Live,
    Replaced(AnyWidget),
    Quit,
    EscIdle,
    EscPrimed,
}

/// The tree's `FooterSlot` node (`session-page-tree.md` §1).
#[derive(Clone)]
pub struct FooterSlot {
    ui: Rc<ThreadUi>,
    mode: Mode,
    show_agents: bool,
    shortcuts: bool,
    hint_override: Option<Vec<(String, String)>>,
    flash: Option<Flash>,
}

impl PartialEq for FooterSlot {
    fn eq(&self, other: &FooterSlot) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.mode == other.mode
            && self.show_agents == other.show_agents
            && self.shortcuts == other.shortcuts
            && self.hint_override == other.hint_override
            && self.flash == other.flash
    }
}

impl FooterSlot {
    /// Active-composer footer slot.
    pub fn new(ui: Rc<ThreadUi>) -> FooterSlot {
        FooterSlot {
            ui,
            mode: Mode::Live,
            show_agents: true,
            shortcuts: false,
            hint_override: None,
            flash: None,
        }
    }

    /// Replacement footer when the composer is replaced (lock/read-only/fork/editor/shutdown).
    pub fn replaced(ui: Rc<ThreadUi>, footer: AnyWidget) -> FooterSlot {
        FooterSlot {
            mode: Mode::Replaced(footer),
            ..FooterSlot::new(ui)
        }
    }

    /// `⌃c again to quit` reminder row (standalone composer / footer entries).
    pub fn quit(ui: Rc<ThreadUi>) -> FooterSlot {
        FooterSlot {
            mode: Mode::Quit,
            ..FooterSlot::new(ui)
        }
    }

    /// `esc esc to edit previous message` row (standalone composer / footer entries).
    pub fn esc_idle(ui: Rc<ThreadUi>) -> FooterSlot {
        FooterSlot {
            mode: Mode::EscIdle,
            ..FooterSlot::new(ui)
        }
    }

    /// `esc again to edit previous message` row (standalone composer / footer entries).
    pub fn esc_primed(ui: Rc<ThreadUi>) -> FooterSlot {
        FooterSlot {
            mode: Mode::EscPrimed,
            ..FooterSlot::new(ui)
        }
    }

    /// Whether the `← for agents` leaf is included in the passive row (defaults to `true`).
    #[must_use]
    pub fn agents(mut self, show: bool) -> FooterSlot {
        self.show_agents = show;
        self
    }

    /// Whether the shortcut overlay is open (`? / esc close`).
    #[must_use]
    pub fn shortcuts(mut self, open: bool) -> FooterSlot {
        self.shortcuts = open;
        self
    }

    /// Explicit hint override items in place of the passive hints (presets menu, startup wait,
    /// standalone composer tests).
    #[must_use]
    pub fn hint_override(mut self, items: Option<Vec<(String, String)>>) -> FooterSlot {
        self.hint_override = items;
        self
    }

    /// Explicit timed flash override (standalone composer tests).
    #[must_use]
    pub fn flash(mut self, flash: Option<Flash>) -> FooterSlot {
        self.flash = flash;
        self
    }
}

impl_widget!(stateless eq FooterSlot);

impl StatelessWidget for FooterSlot {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        match &self.mode {
            Mode::Replaced(footer) => {
                return in_modes(cx, &self.ui, footer.clone());
            }
            Mode::Quit => {
                let row = quit_line(cx);
                return in_modes(cx, &self.ui, row);
            }
            Mode::EscIdle => {
                let row = esc_idle_line(cx);
                return in_modes(cx, &self.ui, row);
            }
            Mode::EscPrimed => {
                let row = esc_primed_line(cx);
                return in_modes(cx, &self.ui, row);
            }
            Mode::Live => {}
        }
        let ui = self.ui.clone();
        let merged = Rc::new(<dyn Listenable>::merge([
            Some(ui.modes.listenable() as Rc<dyn Listenable>),
            Some(Rc::new(ui.composer.draft.clone()) as Rc<dyn Listenable>),
            Some(ui.composer.text.listenable() as Rc<dyn Listenable>),
        ]));
        let show_agents = self.show_agents;
        let shortcuts = self.shortcuts;
        let hint_override = self.hint_override.clone();
        let flash = self.flash.clone();
        let inner: AnyWidget = ListenableBuilder::new(merged, move |cx, _| {
            if shortcuts {
                return close_hint(cx);
            }
            let primed = ui.modes.primed();
            if primed
                && select::<ThreadModel, bool, _>(cx, |t| {
                    Targets::of(t.transcript(), t.can_load_history()).count > 0
                })
            {
                return esc_primed_line(cx);
            }
            // Browsing/follow hints belong to slice 5 mode layers; keep minimal call until then.
            let enter = if !primed && !ui.composer.draft.shell() && ui.composer.text.text().is_empty() {
                Back::Enter
            } else {
                Back::Esc
            };
            let area = Provider::<TranscriptModes>::maybe_of(cx, false)
                .map_or_else(SelectionAreaController::new, |modes| modes.area.clone());
            let follow = transcript::follow::footer(
                cx,
                ui.follow.clone(),
                area,
                enter,
                Lead {
                    ui: ui.clone(),
                    hint_override: hint_override.clone(),
                    static_flash: flash.clone(),
                    show_agents,
                }
                .into(),
            );
            transcript::browsing::footer(cx, ui.modes.clone(), follow)
        })
        .into();
        in_modes(cx, &self.ui, inner)
    }
}

/// `normal` under the reader's mode footers; the keys of Find are over its query's field.
pub(in crate::pages::session) fn in_modes(
    cx: &mut Cx<'_>,
    ui: &Rc<ThreadUi>,
    normal: AnyWidget,
) -> AnyWidget {
    footers::in_modes(cx, normal, Some(ui.clone()))
}
