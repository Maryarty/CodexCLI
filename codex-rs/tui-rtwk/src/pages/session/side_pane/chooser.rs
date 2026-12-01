//! Native selection for the visible conversations and this parent's saved side history.

use std::rc::Rc;

use codex_tui_core::ids::ThreadId;
use rtwk::controls::{Button, SelectionController, SelectionList};
use rtwk::focus::{AnyIntent, Focus, FocusNode, FocusScope, Shortcuts};
use rtwk::gestures::{Listener, PointerEvent};
use rtwk::layout::{Column, Expanded};
use rtwk::prelude::HitTestBehavior;
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Handler, State, Str};

use crate::features::{self, SavedChats};
use crate::keymap::press::PaneActivationKey;

use super::{ConsumeChooserKeyIntent, DismissChooserIntent, Dock, HideFromChooserIntent, Msg};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum SideChoice {
    Create,
    Open(ThreadId),
    File(Box<features::DocumentFile>),
    Retry,
    /// The heading over the files: no row to choose.
    Files,
}

struct Row {
    choice: SideChoice,
    label: Str,
    press: Handler<PointerEvent>,
}

impl Row {
    /// The heading of a group of rows, which a tap and the cursor pass.
    fn heading<S: State<Msg = Msg>>(cx: &mut Cx<'_, S>, label: Str) -> Self {
        Self {
            choice: SideChoice::Files,
            label,
            press: cx.map(|_: PointerEvent| Msg::Ignore),
        }
    }

    fn new<S: State<Msg = Msg>>(cx: &mut Cx<'_, S>, choice: SideChoice, label: Str) -> Self {
        let target = choice.clone();
        let press = cx.map(move |pointer: PointerEvent| {
            if pointer.button == 0 {
                Msg::Choose(target.clone(), false)
            } else {
                Msg::Ignore
            }
        });
        Self {
            choice,
            label,
            press,
        }
    }
}

pub(super) struct ChooserControls {
    pub(super) focus: FocusNode,
    selection: SelectionController<SideChoice>,
}

impl ChooserControls {
    pub(super) fn new(selected: Option<&ThreadId>) -> Self {
        let cursor = selected.map_or(SideChoice::Create, |child| SideChoice::Open(child.clone()));
        Self {
            focus: FocusNode::new(),
            selection: SelectionController::with(false, [], Some(cursor)),
        }
    }

    pub(super) fn view<S: State<Msg = Msg>>(&self, w: &Dock, cx: &mut Cx<'_, S>) -> AnyWidget {
        let words = crate::pages::session::strings::of(cx);
        if !w.parent.model.has_turn_history() {
            let cancel =
                Button::new(words.side_close_cancel).on_pressed(cx.map(|()| Msg::DismissChooser));
            let notice = Column::new()
                .child(Text::line(words.side_saved_title))
                .child(Text::new(words.side_saved_wait_for_first))
                .child(cancel);
            let shortcuts = Shortcuts::new(
                [
                    (
                        "escape",
                        AnyIntent::new(DismissChooserIntent::with_key(PaneActivationKey::Escape)),
                    ),
                    (
                        "ctrl+c",
                        AnyIntent::new(HideFromChooserIntent::with_key(PaneActivationKey::CtrlC)),
                    ),
                    ("enter", AnyIntent::new(ConsumeChooserKeyIntent)),
                ],
                Focus::new(notice).focus_node(self.focus.clone()).autofocus(),
            )
            .include_repeats(false)
            .debug_label("side-chooser-cold");
            return FocusScope::new(shortcuts).into();
        }
        let mut rows = vec![Row::new(
            cx,
            SideChoice::Create,
            Str::Static(words.side_saved_new),
        )];
        for child in w.children.iter() {
            rows.push(Row::new(
                cx,
                SideChoice::Open(child.clone()),
                w.name(child)
                    .unwrap_or_else(|| Str::Static(words.side_chat.trim())),
            ));
        }
        let mut title = Column::new().child(Text::line(words.side_saved_title));
        match &w.saved {
            None | Some(SavedChats::Loading) => {
                title = title.child(Text::line(words.side_saved_loading));
            }
            Some(SavedChats::Unavailable) => {
                title = title.child(Text::line(words.side_saved_unavailable));
            }
            Some(SavedChats::Failed(error)) => {
                title = title.child(Text::new(error.clone()));
                rows.push(Row::new(
                    cx,
                    SideChoice::Retry,
                    Str::Static(words.side_saved_retry),
                ));
            }
            Some(SavedChats::Ready(saved)) => {
                rows.extend(
                    saved
                        .iter()
                        .filter(|row| !w.children.contains(&row.id))
                        .map(|row| {
                            Row::new(
                                cx,
                                SideChoice::Open(row.id.clone()),
                                w.name(&row.id)
                                    .unwrap_or_else(|| Str::Static(words.side_chat.trim())),
                            )
                        }),
                );
            }
        }
        let files = features::document_files(&w.parent.model, &w.cwd);
        if !files.is_empty() {
            let heading = Str::from(features::document_heading(&files));
            rows.push(Row::heading(cx, heading));
        }
        for file in files {
            let label = Str::from(features::document_row(&file, &w.cwd));
            rows.push(Row::new(cx, SideChoice::File(Box::new(file)), label));
        }
        let rows: Rc<[Row]> = rows.into();
        let muted = Theme::of(cx).muted.clone();
        let enabled = rows.clone();
        let list = SelectionList::of_with(
            rows,
            muted,
            |row| row.choice.clone(),
            |row, muted| {
                let label = Text::line(row.label.clone());
                let label = if row.choice == SideChoice::Files {
                    label.style(muted.clone())
                } else {
                    label
                };
                Listener::new()
                    .behavior(HitTestBehavior::Translucent)
                    .on_pointer_down(row.press.clone())
                    .child(label)
                    .into()
            },
        )
        .item_enabled(move |index| {
            enabled
                .get(index)
                .is_some_and(|row| row.choice != SideChoice::Files)
        })
        .controller(self.selection.clone())
        .focus_node(self.focus.clone())
        .autofocus(true)
        .on_submitted(cx.map(|choice| Msg::Choose(choice, true)));
        let content = title.child(Expanded::new(1, list));
        let mut keys = vec![
            (
                "escape",
                AnyIntent::new(DismissChooserIntent::with_key(PaneActivationKey::Escape)),
            ),
            (
                "ctrl+c",
                AnyIntent::new(HideFromChooserIntent::with_key(PaneActivationKey::CtrlC)),
            ),
        ];
        if w.child.is_some() {
            keys.push((
                "left",
                AnyIntent::new(DismissChooserIntent::with_key(PaneActivationKey::Left)),
            ));
            keys.push((
                "right",
                AnyIntent::new(DismissChooserIntent::with_key(PaneActivationKey::Right)),
            ));
        }
        FocusScope::new(
            Shortcuts::new(keys, content)
                .include_repeats(false)
                .debug_label("side-chooser"),
        )
        .into()
    }
}

impl Drop for ChooserControls {
    fn drop(&mut self) {
        self.selection.dispose();
        self.focus.dispose();
    }
}
