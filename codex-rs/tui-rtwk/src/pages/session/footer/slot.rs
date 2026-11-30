//! The tree's `FooterSlot` node (`docs/rtwk-port/session-page-tree.md` §1):
//! one `ListenableBuilder` over `modes` + draft/composer (inside `find_footer::slot` for
//! `find`/`selection`/activity/copy/select) choosing one child. `Targets::of` is selected
//! only while `ui.modes.primed()` is true (zero `O(transcript)` work during streaming).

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

use super::flash::Lead;
use super::{close_hint, compat, esc_primed_line};

/// The tree's `FooterSlot` node (`session-page-tree.md` §1): `ui` and `replaced` only.
#[derive(Clone)]
pub struct FooterSlot {
    ui: Rc<ThreadUi>,
    replaced: Option<AnyWidget>,
}

impl PartialEq for FooterSlot {
    fn eq(&self, other: &FooterSlot) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.replaced == other.replaced
    }
}

impl FooterSlot {
    /// Active-composer footer slot (no footer props).
    pub fn new(ui: Rc<ThreadUi>) -> FooterSlot {
        FooterSlot { ui, replaced: None }
    }

    /// Replacement footer when the composer is replaced (lock/read-only/fork/editor/shutdown).
    pub fn replaced(ui: Rc<ThreadUi>, footer: AnyWidget) -> FooterSlot {
        FooterSlot {
            ui,
            replaced: Some(footer),
        }
    }

    /// Compat entry for `session/session/slot.rs` until `sp-slot` switches to [`FooterSlot::new`].
    pub fn composer(
        ui: Rc<ThreadUi>,
        composer_node: FocusNode,
        on_search_changed: Handler<Rc<str>>,
        shortcuts: bool,
        hint_override: Option<Vec<(String, String)>>,
    ) -> compat::ComposerSlot {
        compat::composer_slot(
            ui,
            composer_node,
            on_search_changed,
            shortcuts,
            hint_override,
        )
    }
}

impl_widget!(stateless eq FooterSlot);

impl StatelessWidget for FooterSlot {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        if let Some(replaced) = &self.replaced {
            return transcript::find_footer::slot(
                cx,
                &self.ui.find,
                &self.ui.selection,
                replaced.clone(),
            );
        }
        let ui = self.ui.clone();
        let merged = Rc::new(<dyn Listenable>::merge([
            Some(ui.modes.listenable() as Rc<dyn Listenable>),
            Some(compat::draft_listenable(cx, &ui) as Rc<dyn Listenable>),
        ]));
        let inner: AnyWidget = ListenableBuilder::new(merged, move |cx, _| {
            if let (Some((query, status)), Some((back, changed))) =
                (ui.draft.search_state(), compat::search_hooks(cx))
            {
                return composer_search::footer(&ui, back, changed, query, status);
            }
            if let Some(row) = composer_search::query_footer(cx, &ui.draft) {
                return row;
            }
            if compat::shortcuts(cx) {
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
                Lead(ui.clone()).into(),
            );
            transcript::browsing::footer(cx, ui.modes.clone(), follow)
        })
        .into();
        transcript::find_footer::slot(cx, &self.ui.find, &self.ui.selection, inner)
    }
}
