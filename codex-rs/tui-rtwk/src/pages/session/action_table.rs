//! The page's `Actions`: one per intent (`intents.rs`), each enabled by what it needs. The bodies
//! are `page_actions.rs` and `chat_keys.rs`; this is the table that ties them to the page's state.

use std::rc::Rc;

use rtwk::focus::{Action, ActionCx, Actions, CallbackAction, Intent};
use rtwk::provider::{Provider, select};
use rtwk::{AnyWidget, Cx, Rebuild};

use codex_tui_core::app::{Session, SessionSlice};
use codex_tui_core::commands::VoiceControl;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::threads::ThreadModel;

use super::chat_keys as keys;
use super::composer_slot;
use super::intents::*;
use super::page_actions as act;
use super::session_page::{SessionPage, SessionPageScope, St};
use super::side_pane;
use super::transcript::TranscriptModes;
use super::transcript::find::Phase;
use crate::app::start_page::ProvisionalDraft;
use crate::pages::session::thread_ui::ThreadUi;

impl SessionPageScope {
    /// The page's actions: one per intent, each enabled by what it needs. What the model says
    /// (`select`) is read here; what a controller of the thread says is asked when the key comes.
    pub(super) fn actions(
        &self,
        cx: &mut Cx<'_, St>,
        w: &SessionPage,
        child: AnyWidget,
    ) -> AnyWidget {
        let ui = &w.ui;
        let (can_interrupt, running) =
            select::<ThreadModel, _, _>(cx, |t| (t.can_interrupt(), t.task_running()));
        let voice = keys::voice_mutable(cx);
        let rest = at_rest(cx, ui, &self.ui.reader);
        let composer = composer_free(cx, ui, &self.ui.reader);
        let control = host_control(cx);
        let (browsing, closable) = (ui.clone(), ui.clone());
        let modes = self.ui.reader.clone();
        let guide_overlay = self.overlay.clone();
        let guide_ui = ui.clone();
        let guide_modes = self.ui.reader.clone();
        let (closing, browse) = (rest.clone(), rest.clone());
        Actions::new(child)
            .action(on(cx, |s, _: InterruptIntent, cx| act::ctrl_c(&s.ui, cx)))
            .action(on(cx, |s, _: QuitIntent, cx| act::ctrl_d(&s.ui, cx)))
            .action(on(cx, |s, _: EscapeIntent, cx| act::escape(s, cx)))
            .action(on(cx, |_, _: DebugMenuIntent, cx| act::debug_menu(cx)))
            .action(on(cx, |s, i: ScrollIntent, cx| act::scroll(&s.ui, cx, i.0)))
            .action(when(
                on(cx, |s, _: QueueDraftIntent, cx| act::queue(&s.ui, cx)),
                queue_ready(ui, running),
            ))
            .action(on(cx, |s, _: EditQueuedIntent, cx| {
                act::edit_queued(&s.ui, cx)
            }))
            .action(on(cx, |s, _: AgentsIntent, cx| act::agents(&s.ui, cx)))
            .action(on(cx, |s, _: ShortcutsIntent, _| {
                act::toggle_shortcuts(&s.overlay)
            }))
            .action(when(
                on(cx, |s, _: ToggleShortcutViewIntent, _| {
                    act::toggle_shortcut_view(&s.overlay)
                }),
                move || {
                    guide_overlay.value().is_shortcuts()
                        && !guide_ui.composer.history.searching()
                        && guide_modes.mode.value()
                            == crate::pages::session::transcript::Mode::Reading
                },
            ))
            .action(
                on(cx, |_, _: InterruptTurnIntent, cx| act::interrupt_turn(cx))
                    .enabled(can_interrupt),
            )
            .action(on(cx, |_, i: ReasoningIntent, cx| act::reasoning(cx, i.0)))
            .action(on(cx, |s, i: BannerIntent, cx| {
                act::banner(&s.banner, cx, i.0)
            }))
            .action(when(
                on(cx, |s, i: PresetsIntent, cx| {
                    act::presets(&s.ui, &s.overlay, cx, i.0)
                }),
                composer.clone(),
            ))
            .action(when(
                on(cx, |s, _: ChangeHostIntent, cx| {
                    act::change_host(&s.overlay, cx)
                })
                .enabled(control),
                composer,
            ))
            .action(on(cx, |s, i: SelectionIntent, cx| {
                act::selection(&s.ui.reader, cx, i.0)
            }))
            .action(when(
                on(cx, |s, i: BrowseIntent, cx| act::browse(&s.ui, cx, i.0)),
                move || browse() && browsing.modes.browsing(),
            ))
            .action(on(cx, |s, i: PagerIntent, cx| act::pager(&s.ui, cx, &i.0)))
            .action(
                on(cx, |_, i: WorkspaceIntent, cx| side_pane::take(cx, i.0))
                    .enabled(w.presentation.focused()),
            )
            .action(on(cx, |s, i: PickIntent, cx| {
                act::pick(&s.ui, &s.overlay, cx, &i.0)
            }))
            .action(on(cx, |_, i: VimToggledIntent, cx| {
                act::vim_toggled(cx, i.0)
            }))
            .action(on(cx, |s, _: OpenTranscriptIntent, _| {
                keys::open_transcript(&s.ui)
            }))
            .action(when(
                on(cx, |s, _: CloseTranscriptIntent, _| {
                    keys::close_transcript(&s.ui)
                }),
                move || closing() && act::may_close_transcript(&closable, &modes),
            ))
            .action(on(cx, |_, _: CycleModeIntent, cx| keys::cycle_mode(cx)))
            .action(on(cx, |_, i: PermissionsIntent, cx| {
                keys::permissions(cx, i.0)
            }))
            .action(on(cx, |_, _: RawOutputIntent, cx| keys::raw_output(cx)))
            .action(on(cx, |_, _: SideIntent, cx| keys::side(cx)))
            .action(when(
                on(cx, |_, _: VoiceIntent, cx| {
                    keys::voice(cx, VoiceControl::Toggle)
                }),
                rest.clone(),
            ))
            .action(when(
                on(cx, |_, _: VoiceMuteIntent, cx| {
                    keys::voice(cx, VoiceControl::Mute)
                })
                .enabled(voice),
                rest,
            ))
            .action(on(cx, |_, _: WarningsIntent, cx| keys::warnings(cx)))
            .action(on(cx, |s, i: FeatureKeyIntent, cx| {
                keys::feature(cx, &s.ui, i.0)
            }))
            .into()
    }
}

/// The action of an intent: its callback does `f` with the page's state.
fn on<T: Intent + Clone>(
    cx: &mut Cx<'_, St>,
    f: impl Fn(&St, T, &mut Cx<'_, St>) + 'static,
) -> CallbackAction<T> {
    CallbackAction::new(cx.callback_with::<T>(move |s, i, cx| {
        f(s, i, cx);
        Rebuild::No
    }))
}

// ------------------------------------------------------------ what enables an action --

/// `on` while `rule` holds, asked when the key comes (Flutter's `Action.isEnabled`): what it reads
/// is a controller of the thread, which changes without the page rebuilding. Shared helper for
/// conditional `Action`s across `pages::session`.
pub(crate) fn when<T: Intent + Clone>(
    on: CallbackAction<T>,
    rule: impl Fn() -> bool + 'static,
) -> impl Action<T> {
    When { on, rule }
}

struct When<T, F> {
    on: CallbackAction<T>,
    rule: F,
}

impl<T: Intent + Clone, F: Fn() -> bool + 'static> Action<T> for When<T, F> {
    fn is_enabled(&self, intent: &T) -> bool {
        self.on.is_enabled(intent) && (self.rule)()
    }
    fn invoke(&self, intent: &T, cx: &mut ActionCx<'_>) {
        self.on.invoke(intent, cx);
    }
}

/// Tab's queue is the page's only for a draft it may send (`queue_keys`).
pub(super) fn queue_ready(ui: &Rc<ThreadUi>, running: bool) -> impl Fn() -> bool + 'static {
    let ui = ui.clone();
    move || {
        let shell = ui.composer.draft.shell();
        (running || !shell)
            && !(ui.composer.text.text().is_empty() && !shell)
            && !ui.composer.history.searching()
    }
}

/// Neither a history search nor a Find query is being edited, and the startup gate is not
/// provisional: the keys that begin something wait for it.
pub(super) fn at_rest<S: 'static>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    modes: &TranscriptModes,
) -> impl Fn() -> bool + Clone + use<S> {
    let provisional = Provider::<ProvisionalDraft>::maybe_of(cx, true).is_some_and(|p| p.0);
    let (ui, find) = (ui.clone(), modes.find.phase.clone());
    move || !provisional && !ui.composer.history.searching() && find.value() != Phase::Editing
}

/// Nothing but the composer stands in its place: no read-only notice, no lock, no questions editor.
pub(super) fn composer_free<S: 'static>(
    cx: &mut Cx<'_, S>,
    ui: &Rc<ThreadUi>,
    modes: &TranscriptModes,
) -> impl Fn() -> bool + Clone + use<S> {
    let rest = at_rest(cx, ui, modes);
    let (id, read_only, locked) = select::<ThreadModel, _, _>(cx, |t| {
        (
            t.id().clone(),
            t.read_only(),
            composer_slot::lock_of(t).is_some(),
        )
    });
    let asked = composer_slot::asking(cx, &id);
    let ui = ui.clone();
    move || rest() && !read_only && !locked && !composer_slot::editing(&ui, asked)
}

/// The backend control is shown (`Local  ⌃x b to cycle`): the conversation is empty and idle, the
/// session ready, and another backend on offer.
pub(super) fn host_control<S: 'static>(cx: &mut Cx<'_, S>) -> bool {
    let (id, idle) = select::<ThreadModel, _, _>(cx, |t| {
        (
            t.id().clone(),
            t.transcript().is_empty()
                && !t.is_running()
                && t.queue().is_empty()
                && t.last_submit().is_none(),
        )
    });
    let ready = select::<SessionSlice, _, _>(cx, move |s| {
        s.status == Session::Ready && s.active.as_ref() == Some(&id)
    });
    let offered = select::<ScreenStates, _, _>(cx, |s| s.agents.cycle_offer().is_some());
    idle && ready && offered
}
