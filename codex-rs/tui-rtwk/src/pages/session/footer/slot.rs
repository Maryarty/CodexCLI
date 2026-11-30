//! The footer slot of the Session Page (`docs/rtwk-port/session-page-tree.md` §1):
//! `FooterSlot = ListenableBuilder(find) → FindBar | Footer`.
//!
//! Nothing passes footer props (`line`, `agents`, `draft_empty`, `shell`, `vim`, `flash`,
//! `cloud_switch`, or tap handlers) from `session/slot.rs`:
//! - `FooterSlot` composes `transcript::find_footer::slot` (FindBar, activity, copy, select),
//!   Ctrl+R reverse history search, Vim `/` query, Esc-primed backtrack (`ui.modes`),
//!   browsing/follow rows, and `SessionFooter` (`LiveFlash` + `CloudHint` + `AdaptiveRow` of
//!   self-selecting indicators).
//! - `FooterActions` mounts the `rtwk::focus::Actions` layer for the footer's clickable
//!   indicators (`QueueDraftIntent`, `OpenWarningsIntent`, `CloseShortcutsIntent`) with `eq`
//!   stability so `Actions` never rebuilds on unrelated page updates.

use std::rc::Rc;

use rtwk::focus::{Action, ActionCx, Actions, FocusNode, Intent};
use rtwk::foundation::ListenableBuilder;
use rtwk::provider::select;
use rtwk::{AnyWidget, Cx, Handler, StatelessWidget, impl_widget};

use codex_tui_core::kit::vim::{VimMode, VimPending};
use codex_tui_core::screens::backtrack::Targets;
use codex_tui_core::threads::ThreadModel;

use crate::pages::session::composer::search as composer_search;
use crate::pages::session::transcript;
use crate::widgets::composer_draft::ComposerDraft;
use crate::widgets::thread_ui::ThreadUi;

use super::flash::LiveFlash;
use super::{CloseShortcutsIntent, FooterBody, Line, OpenWarningsIntent, QueueDraftIntent};

/// Bridges a unit `Handler<()>` to an `rtwk::focus::Action<T>` without allocating a fresh
/// closure per rebuild.
struct UnitAction {
    handler: Handler<()>,
}

impl<T: Intent> Action<T> for UnitAction {
    fn is_enabled(&self, _: &T) -> bool {
        true
    }

    fn invoke(&self, _: &T, cx: &mut ActionCx<'_>) {
        cx.emit(&self.handler, ());
    }
}

/// Mounts the page's intent actions for clickable footer indicators (`GestureDetector` →
/// `Actions::maybe_invoke`) with `eq` stability.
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
        Actions::new(self.child.clone())
            .action::<QueueDraftIntent, _>(UnitAction {
                handler: self.on_queue.clone(),
            })
            .action::<OpenWarningsIntent, _>(UnitAction {
                handler: self.on_warnings.clone(),
            })
            .action::<CloseShortcutsIntent, _>(UnitAction {
                handler: self.on_close.clone(),
            })
            .into()
    }
}

/// Draft-mode fingerprint read from `ui.draft` inside [`FooterSlot::composer`]. Keeps
/// `FooterSlot` equal across usage/model updates while rebuilding when shell mode, Vim mode,
/// or reverse history search changes (until `ComposerDraft` grows a `Listenable` in Slice 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct DraftStamp {
    pub shell: bool,
    pub vim: Option<VimMode>,
    pub vim_normal: bool,
    pub vim_operator: bool,
    pub search_rev: u64,
}

impl DraftStamp {
    fn of(draft: &ComposerDraft) -> DraftStamp {
        let (vim, vim_normal, vim_operator) = draft.with_vim(|v| {
            let enabled = v.is_enabled();
            (
                enabled.then(|| v.mode()),
                enabled && v.is_normal(),
                matches!(v.pending(), VimPending::Operator(_)),
            )
        });
        DraftStamp {
            shell: draft.shell(),
            vim,
            vim_normal,
            vim_operator,
            search_rev: draft.search_rev(),
        }
    }
}

/// What stands in the footer slot below the composer (or lock/read-only notice).
#[derive(Clone, PartialEq)]
enum SlotKind {
    /// The composer is open: Ctrl+R search, Vim `/` query, or `Footer` (wrapped with Esc-primed,
    /// browsing, and follow hints).
    Composer {
        composer_node: FocusNode,
        on_search_changed: Handler<Rc<str>>,
        shortcuts: bool,
        hint_override: Option<Vec<(String, String)>>,
        stamp: DraftStamp,
    },
    /// The composer is replaced (fork wait, provider lock, read-only notice, questions editor,
    /// shutting down): show the replacement footer directly (still wrapped by Find/activity/copy/select).
    Replaced(AnyWidget),
}

/// The tree's `FooterSlot` node (`session-page-tree.md` §1):
/// `ListenableBuilder(find) → FindBar | Footer`.
#[derive(Clone)]
pub struct FooterSlot {
    ui: Rc<ThreadUi>,
    kind: SlotKind,
}

impl PartialEq for FooterSlot {
    fn eq(&self, other: &FooterSlot) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui) && self.kind == other.kind
    }
}

impl FooterSlot {
    /// Footer slot for an active composer.
    pub fn composer(
        ui: Rc<ThreadUi>,
        composer_node: FocusNode,
        on_search_changed: Handler<Rc<str>>,
        shortcuts: bool,
        hint_override: Option<Vec<(String, String)>>,
    ) -> FooterSlot {
        let stamp = DraftStamp::of(&ui.draft);
        FooterSlot {
            ui,
            kind: SlotKind::Composer {
                composer_node,
                on_search_changed,
                shortcuts,
                hint_override,
                stamp,
            },
        }
    }

    /// Footer slot when the composer is replaced by another widget (lock, read-only, fork,
    /// questions editor, or shutdown).
    pub fn replaced(ui: Rc<ThreadUi>, footer: AnyWidget) -> FooterSlot {
        FooterSlot {
            ui,
            kind: SlotKind::Replaced(footer),
        }
    }
}

impl_widget!(stateless eq FooterSlot);

impl StatelessWidget for FooterSlot {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let base: AnyWidget = match &self.kind {
            SlotKind::Replaced(widget) => widget.clone(),
            SlotKind::Composer {
                composer_node,
                on_search_changed,
                shortcuts,
                hint_override,
                stamp,
            } => {
                if let Some((query, status)) = self.ui.draft.search_state() {
                    composer_search::footer(
                        &self.ui,
                        composer_node.clone(),
                        on_search_changed.clone(),
                        query,
                        status,
                    )
                } else if let Some(row) = composer_search::query_footer(cx, &self.ui.draft) {
                    row
                } else if *shortcuts {
                    LiveFlash {
                        body: FooterBody::session(
                            &self.ui,
                            *stamp,
                            Line::Close,
                            hint_override.clone(),
                        ),
                    }
                    .into()
                } else {
                    ModeFooter {
                        ui: self.ui.clone(),
                        stamp: *stamp,
                        hint_override: hint_override.clone(),
                    }
                    .into()
                }
            }
        };
        transcript::find_footer::slot(cx, &self.ui.find, &self.ui.selection, base)
    }
}

/// Chooses between `Line::EscPrimed` (when backtrack is primed with targets) and the passive
/// footer wrapped by browsing/follow hints. Rebuilds only when `ui.modes` fires or whether
/// backtrack targets exist flips.
#[derive(Clone)]
struct ModeFooter {
    ui: Rc<ThreadUi>,
    stamp: DraftStamp,
    hint_override: Option<Vec<(String, String)>>,
}

impl PartialEq for ModeFooter {
    fn eq(&self, other: &ModeFooter) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.stamp == other.stamp
            && self.hint_override == other.hint_override
    }
}

impl_widget!(stateless eq ModeFooter);

impl StatelessWidget for ModeFooter {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let has_targets = select::<ThreadModel, bool, _>(cx, |thread| {
            Targets::of(thread.transcript(), thread.can_load_history()).count > 0
        });
        let ui = self.ui.clone();
        let stamp = self.stamp;
        let hint_override = self.hint_override.clone();
        let listened = ui.modes.listenable();
        ListenableBuilder::new(listened, move |_, _| {
            let primed = ui.modes.primed();
            if primed && has_targets {
                LiveFlash {
                    body: FooterBody::session(&ui, stamp, Line::EscPrimed, hint_override.clone()),
                }
                .into()
            } else {
                PassiveWrap {
                    ui: ui.clone(),
                    stamp,
                    hint_override: hint_override.clone(),
                    primed,
                }
                .into()
            }
        })
        .into()
    }
}

/// Wraps the passive `LiveFlash` footer in `follow::footer` (observing `ui.composer` for the
/// empty-draft Enter-to-latest hint) and `browsing::footer`.
#[derive(Clone)]
struct PassiveWrap {
    ui: Rc<ThreadUi>,
    stamp: DraftStamp,
    hint_override: Option<Vec<(String, String)>>,
    primed: bool,
}

impl PartialEq for PassiveWrap {
    fn eq(&self, other: &PassiveWrap) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.stamp == other.stamp
            && self.hint_override == other.hint_override
            && self.primed == other.primed
    }
}

impl_widget!(stateless eq PassiveWrap);

impl StatelessWidget for PassiveWrap {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let footer: AnyWidget = LiveFlash {
            body: FooterBody::session(
                &self.ui,
                self.stamp,
                Line::Passive,
                self.hint_override.clone(),
            ),
        }
        .into();
        let follow = FollowEnterWrap {
            ui: self.ui.clone(),
            shell: self.stamp.shell,
            primed: self.primed,
            footer,
        }
        .into();
        transcript::browsing::footer(cx, self.ui.modes.clone(), follow)
    }
}

#[derive(Clone)]
struct FollowEnterWrap {
    ui: Rc<ThreadUi>,
    shell: bool,
    primed: bool,
    footer: AnyWidget,
}

impl PartialEq for FollowEnterWrap {
    fn eq(&self, other: &FollowEnterWrap) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.shell == other.shell
            && self.primed == other.primed
            && self.footer == other.footer
    }
}

impl_widget!(stateless eq FollowEnterWrap);

impl StatelessWidget for FollowEnterWrap {
    fn build(&self, _: &mut Cx<'_>) -> AnyWidget {
        let ui = self.ui.clone();
        let shell = self.shell;
        let primed = self.primed;
        let footer = self.footer.clone();
        let listened = ui.composer.listenable();
        ListenableBuilder::new(listened, move |cx, _| {
            let enter = !primed && !shell && ui.composer.text().is_empty();
            transcript::follow::footer(
                cx,
                ui.follow.clone(),
                ui.selection.clone(),
                enter,
                footer.clone(),
            )
        })
        .into()
    }
}
