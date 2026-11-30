//! The tree's `FooterSlot` node (`docs/rtwk-port/session-page-tree.md` §1):
//! one `ListenableBuilder` over `modes` + `composer` (inside `find_footer::slot` for
//! `find`/`selection`/activity/copy/select) picking one child. Backtrack `Targets::of` is
//! selected only while `ui.modes.primed()` is true (zero `O(transcript)` work during streaming).

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::provider::{Provider, select};
use rtwk::{AnyWidget, Cx, Handler, StatelessWidget, impl_widget};

use codex_tui_core::kit::vim::VimPending;
use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::pages::session::composer::search as composer_search;
use crate::pages::session::transcript;
use crate::widgets::composer_draft::ComposerDraft;
use crate::widgets::thread_ui::ThreadUi;

use super::flash::Lead;
use super::{close_hint, esc_primed_line, live_modes, passive_row};

/// Revision token for draft mode changes (`shell`/`vim`/`search`) provided to footer leaves
/// until `ComposerDraft` exposes its own `Listenable` in `sp-composer`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DraftRev(pub u64);

fn draft_rev(draft: &ComposerDraft) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    draft.shell().hash(&mut h);
    draft.search_rev().hash(&mut h);
    draft.with_vim(|v| {
        let on = v.is_enabled();
        on.hash(&mut h);
        if on {
            std::mem::discriminant(&v.mode()).hash(&mut h);
            matches!(v.pending(), VimPending::Operator(_)).hash(&mut h);
        }
    });
    h.finish()
}

/// The tree's `FooterSlot` node (`session-page-tree.md` §1).
#[derive(Clone)]
pub struct FooterSlot {
    ui: Rc<ThreadUi>,
    composer_node: Option<FocusNode>,
    on_search_changed: Option<Handler<Rc<str>>>,
    replaced: Option<AnyWidget>,
    shortcuts: bool,
    hint_override: Option<Vec<(String, String)>>,
    rev: u64,
}

impl PartialEq for FooterSlot {
    fn eq(&self, other: &FooterSlot) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.composer_node == other.composer_node
            && self.on_search_changed == other.on_search_changed
            && self.replaced == other.replaced
            && self.shortcuts == other.shortcuts
            && self.hint_override == other.hint_override
            && self.rev == other.rev
    }
}

impl FooterSlot {
    /// Prop-free constructor for `sp-slot` once `session/slot.rs` drops footer props.
    #[allow(dead_code)]
    pub fn new(ui: Rc<ThreadUi>) -> FooterSlot {
        let rev = draft_rev(&ui.draft);
        FooterSlot {
            ui,
            composer_node: None,
            on_search_changed: None,
            replaced: None,
            shortcuts: false,
            hint_override: None,
            rev,
        }
    }

    /// Active-composer footer slot (called by `session/slot.rs` until `sp-slot` simplifies it).
    pub fn composer(
        ui: Rc<ThreadUi>,
        composer_node: FocusNode,
        on_search_changed: Handler<Rc<str>>,
        shortcuts: bool,
        hint_override: Option<Vec<(String, String)>>,
    ) -> FooterSlot {
        let rev = draft_rev(&ui.draft);
        FooterSlot {
            ui,
            composer_node: Some(composer_node),
            on_search_changed: Some(on_search_changed),
            replaced: None,
            shortcuts,
            hint_override,
            rev,
        }
    }

    /// Replacement footer when the composer is replaced (lock/read-only/fork/editor/shutdown).
    pub fn replaced(ui: Rc<ThreadUi>, footer: AnyWidget) -> FooterSlot {
        FooterSlot {
            ui,
            composer_node: None,
            on_search_changed: None,
            replaced: Some(footer),
            shortcuts: false,
            hint_override: None,
            rev: 0,
        }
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
        let node = self.composer_node.clone();
        let on_changed = self.on_search_changed.clone();
        let shortcuts = self.shortcuts;
        let hint_override = self.hint_override.clone();
        let merged = Rc::new(<dyn Listenable>::merge([
            Some(ui.modes.listenable() as Rc<dyn Listenable>),
            Some(ui.composer.listenable()),
        ]));
        let inner: AnyWidget = ListenableBuilder::new(merged, move |cx, _| {
            if let (Some((query, status)), Some(back), Some(changed)) =
                (ui.draft.search_state(), &node, &on_changed)
            {
                return composer_search::footer(&ui, back.clone(), changed.clone(), query, status);
            }
            if let Some(row) = composer_search::query_footer(cx, &ui.draft) {
                return row;
            }
            if shortcuts {
                return Lead {
                    hint_override: hint_override.clone(),
                    explicit_flash: None,
                    live: true,
                    modes: Vec::new(),
                    child: close_hint(cx),
                }
                .into();
            }
            let primed = ui.modes.primed();
            // Select backtrack targets ONLY while primed (no O(transcript) work during streaming).
            if primed
                && select::<ThreadModel, bool, _>(cx, |t| {
                    Targets::of(t.transcript(), t.can_load_history()).count > 0
                })
            {
                return Lead {
                    hint_override: hint_override.clone(),
                    explicit_flash: None,
                    live: true,
                    modes: Vec::new(),
                    child: esc_primed_line(cx),
                }
                .into();
            }
            let passive: AnyWidget = Lead {
                hint_override: hint_override.clone(),
                explicit_flash: None,
                live: true,
                modes: live_modes(&ui),
                child: passive_row(cx, &ui),
            }
            .into();
            // Browsing/follow hints belong to slice 5 mode layers; keep minimal call until then.
            let enter = !primed && !ui.draft.shell() && ui.composer.text().is_empty();
            let follow = transcript::follow::footer(
                cx,
                ui.follow.clone(),
                ui.selection.clone(),
                enter,
                passive,
            );
            transcript::browsing::footer(cx, ui.modes.clone(), follow)
        })
        .into();
        let slot = transcript::find_footer::slot(cx, &self.ui.find, &self.ui.selection, inner);
        Provider::value(DraftRev(self.rev))
            .update_should_notify(|old, new| old != new)
            .child(slot)
            .into()
    }
}

/// Deprecated pass-through retained only until `sp-slot` deletes its call in `session/slot.rs`.
/// Clicks now press keys directly via `KeyHintsBar::pressable(true)` and `GestureDetector` (`f2`).
#[derive(Clone, PartialEq)]
pub struct FooterActions {
    pub on_queue: Handler<()>,
    pub on_warnings: Handler<()>,
    pub on_close: Handler<()>,
    pub child: AnyWidget,
}

impl_widget!(stateless eq FooterActions);

impl StatelessWidget for FooterActions {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        self.child.clone()
    }
}
