//! The host of the small dialogs: one widget over the page it was opened for. The page is the
//! widget's own (ADR-013: which dialog is up, the keyboard page of the shortcut overlay, the
//! warnings viewer's page are drawn state, `State` here); the model holds
//! the warnings the session retains, the host's attachments and the prompt a feature asked for,
//! and takes the verbs the user's decisions are (`Decide`...). `/feedback` is the feature's own
//! flow (`features/feedback`).

use rtwk::focus::KeyBindings;
use rtwk::overlay::close_dialog;
use rtwk::provider::read;
use rtwk::scroll::ScrollController;
use rtwk::{AnyWidget, Cx, Rebuild, State, StatefulWidget, impl_widget};

use codex_tui_core::keymap::actions::{
    GLOBAL_COPY, GLOBAL_OPEN_WARNINGS, LIST_CANCEL, LIST_JUMP_BOTTOM, LIST_JUMP_TOP,
    LIST_MOVE_DOWN, LIST_MOVE_LEFT, LIST_MOVE_RIGHT, LIST_MOVE_UP, LIST_PAGE_DOWN, LIST_PAGE_UP,
};
use codex_tui_core::screens::ScreenIntent;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::dialogs::Intent;

use super::shortcuts::ShortcutView;
use super::warnings::{Pages, ScrollMove, Turn};
use super::{shortcuts, strings, warnings};
use crate::app::copy::CopyJob;
use crate::app::view::Hs;
use crate::keymap::{bindings, first_of_each, keymap};

/// The dialog a `SmallDialog` is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The shortcut overlay, list page.
    Shortcuts,
    /// The warnings viewer over the warnings the session retains when it opened.
    Warnings,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SmallDialog {
    pub(super) page: Page,
}

impl SmallDialog {
    pub fn of(page: Page) -> Self {
        Self { page }
    }
}

pub struct SmallDialogState {
    /// The shortcut overlay's page.
    shortcuts: ShortcutView,
    /// The warnings viewer's pages (frozen when it opened).
    warnings: Option<Pages>,
    /// The warnings body's scroll position (shared with the footer's scroll hint).
    scroll: ScrollController,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    Toggle,
    Turn(Turn),
    Scroll(ScrollMove),
}

impl StatefulWidget for SmallDialog {
    type State = SmallDialogState;

    fn create_state(&self) -> SmallDialogState {
        SmallDialogState {
            shortcuts: ShortcutView::List,
            warnings: None,
            scroll: ScrollController::new(),
        }
    }
}

impl_widget!(stateful eq SmallDialog);

impl SmallDialogState {
    /// Closes the dialog, the warnings viewer first saying what the user decided.
    fn finish(&mut self, page: Page, cx: &mut Cx<'_, Self>) {
        let hs = read::<Hs, _>(cx);
        match page {
            Page::Warnings => {
                if let Some(decision) = self.warnings.as_ref().and_then(Pages::decision) {
                    cx.emit(&hs.screen, ScreenIntent::Dialogs(Intent::Decide(decision)));
                }
            }
            Page::Shortcuts => {}
        }
        close_dialog::<_, ()>(cx, None);
    }
}

impl State for SmallDialogState {
    type Widget = SmallDialog;
    type Msg = Msg;

    fn did_change_dependencies(&mut self, widget: &SmallDialog, cx: &mut Cx<'_, Self>) {
        match widget.page {
            Page::Warnings => {
                if self.warnings.is_none() {
                    let retained = read::<ScreenStates, _>(cx).dialogs.retained.clone();
                    self.warnings = Some(Pages::new(retained));
                }
            }
            Page::Shortcuts => {}
        }
    }

    fn update(&mut self, msg: Msg, widget: &SmallDialog, cx: &mut Cx<'_, Self>) -> Rebuild {
        let hs = read::<Hs, _>(cx);
        match msg {
            Msg::Close => {
                self.finish(widget.page, cx);
                Rebuild::No
            }
            Msg::Toggle => {
                self.shortcuts = self.shortcuts.other();
                Rebuild::Yes
            }
            Msg::Turn(turn) => {
                let Some(pages) = &mut self.warnings else {
                    return Rebuild::No;
                };
                let before = pages.current();
                match pages.turn(turn) {
                    warnings::Outcome::Stay => {
                        if pages.current() != before {
                            self.scroll.jump_to(0);
                        }
                        Rebuild::Yes
                    }
                    warnings::Outcome::Copy(text) => {
                        // the clipboard verb (oracle `AppEvent::CopyWarning`); the page's
                        // gap shows what came of it
                        cx.emit(&hs.copy, CopyJob::plain(text));
                        Rebuild::No
                    }
                    warnings::Outcome::Finish => {
                        self.finish(widget.page, cx);
                        Rebuild::No
                    }
                }
            }
            Msg::Scroll(mv) => {
                if let Ok(pos) = self.scroll.try_position() {
                    let offset = pos.pixels();
                    let max = pos.max_scroll_extent();
                    let page = pos.viewport_dimension().max(1);
                    let next = match mv {
                        ScrollMove::Up => (offset - 1).max(0),
                        ScrollMove::Down => (offset + 1).min(max),
                        ScrollMove::PageUp => (offset - page).max(0),
                        ScrollMove::PageDown => (offset + page).min(max),
                        ScrollMove::Top => 0,
                        ScrollMove::Bottom => max,
                    };
                    pos.jump_to(next);
                }
                Rebuild::No
            }
        }
    }

    fn build(&self, widget: &SmallDialog, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let s = strings::of(cx);
        match widget.page {
            Page::Shortcuts => shortcuts::build(self.shortcuts, s, cx).into(),
            Page::Warnings => match &self.warnings {
                Some(pages) => {
                    let keys = keymap(cx);
                    let mut named = Vec::new();
                    let keep_filtered = |id, msg: Msg| {
                        bindings(&keys, id, &cx.send(msg))
                            .into_iter()
                            .filter(|(name, _)| name != "k" && !name.starts_with("k "))
                    };
                    named.extend(bindings(&keys, GLOBAL_OPEN_WARNINGS, &cx.send(Msg::Close)));
                    named.extend(bindings(
                        &keys,
                        GLOBAL_COPY,
                        &cx.send(Msg::Turn(Turn::Copy)),
                    ));
                    // The list keymap's pages, scroll and cancel; plain k is the viewer's own (keep).
                    named.extend(keep_filtered(LIST_MOVE_LEFT, Msg::Turn(Turn::Previous)));
                    named.extend(keep_filtered(LIST_MOVE_RIGHT, Msg::Turn(Turn::Next)));
                    named.extend(keep_filtered(LIST_MOVE_UP, Msg::Scroll(ScrollMove::Up)));
                    named.extend(keep_filtered(LIST_MOVE_DOWN, Msg::Scroll(ScrollMove::Down)));
                    named.extend(keep_filtered(LIST_PAGE_UP, Msg::Scroll(ScrollMove::PageUp)));
                    named.extend(keep_filtered(
                        LIST_PAGE_DOWN,
                        Msg::Scroll(ScrollMove::PageDown),
                    ));
                    named.extend(keep_filtered(LIST_JUMP_TOP, Msg::Scroll(ScrollMove::Top)));
                    named.extend(keep_filtered(
                        LIST_JUMP_BOTTOM,
                        Msg::Scroll(ScrollMove::Bottom),
                    ));
                    named.extend(keep_filtered(LIST_CANCEL, Msg::Close));
                    KeyBindings::new(
                        first_of_each(named),
                        warnings::build(pages, &self.scroll, s, cx),
                    )
                    .into()
                }
                None => AnyWidget::default(),
            },
        }
    }
}
