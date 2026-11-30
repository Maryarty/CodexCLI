//! The tree's `FooterSlot` node (`docs/rtwk-port/session-page-tree.md` §1):
//! one `ListenableBuilder` over `modes`, `draft` (`ComposerDraft::listenable()`), and `composer`
//! (inside `find_footer::slot` for `find`/`selection`/activity/copy/select) choosing one child.
//! `Targets::of` is selected only while `ui.modes.primed()` is true (zero `O(transcript)` work
//! during streaming).

use std::rc::Rc;

use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Handler, StatelessWidget, impl_widget};

use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::pages::session::composer::search as composer_search;
use crate::pages::session::transcript;
use crate::widgets::thread_ui::ThreadUi;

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
    search_hooks: Option<(FocusNode, Handler<Rc<str>>)>,
}

impl PartialEq for FooterSlot {
    fn eq(&self, other: &FooterSlot) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.mode == other.mode
            && self.show_agents == other.show_agents
            && self.shortcuts == other.shortcuts
            && self.hint_override == other.hint_override
            && self.flash == other.flash
            && self.search_hooks == other.search_hooks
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
            search_hooks: None,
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

    /// Focus return node and change callback for Ctrl+R reverse history search.
    #[must_use]
    pub fn search_hooks(mut self, back: FocusNode, on_changed: Handler<Rc<str>>) -> FooterSlot {
        self.search_hooks = Some((back, on_changed));
        self
    }
}

impl_widget!(stateless eq FooterSlot);

impl StatelessWidget for FooterSlot {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        match &self.mode {
            Mode::Replaced(footer) => {
                return transcript::find_footer::slot(cx, &self.ui, footer.clone());
            }
            Mode::Quit => {
                let row = quit_line(cx);
                return transcript::find_footer::slot(cx, &self.ui, row);
            }
            Mode::EscIdle => {
                let row = esc_idle_line(cx);
                return transcript::find_footer::slot(cx, &self.ui, row);
            }
            Mode::EscPrimed => {
                let row = esc_primed_line(cx);
                return transcript::find_footer::slot(cx, &self.ui, row);
            }
            Mode::Live => {}
        }
        let ui = self.ui.clone();
        let merged = Rc::new(<dyn Listenable>::merge([
            Some(ui.modes.listenable() as Rc<dyn Listenable>),
            Some(ui.draft.listenable() as Rc<dyn Listenable>),
            Some(ui.composer.listenable() as Rc<dyn Listenable>),
        ]));
        let show_agents = self.show_agents;
        let shortcuts = self.shortcuts;
        let hint_override = self.hint_override.clone();
        let flash = self.flash.clone();
        let search_hooks = self.search_hooks.clone();
        let inner: AnyWidget = ListenableBuilder::new(merged, move |cx, _| {
            if let (Some((query, status)), Some((back, changed))) =
                (ui.draft.search_state(), search_hooks.clone())
            {
                return composer_search::footer(&ui, back, changed, query, status);
            }
            if let Some(row) = composer_search::query_footer(cx, &ui.draft) {
                return row;
            }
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
            let enter = !primed && !ui.draft.shell() && ui.composer.text().is_empty();
            let follow = transcript::follow::footer(
                cx,
                ui.follow.clone(),
                ui.selection.clone(),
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
        transcript::find_footer::slot(cx, &self.ui, inner)
    }
}
