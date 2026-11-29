//! One file of the conversation, read-only, in the side dock (oracle `sidebar_document.rs`):
//! waiting, failed, Markdown, source and picture. The reading is the documents feature's; the
//! tab, its position and its focus are the dock's (UI state, ADR-013).

use std::cell::Cell;
use std::rc::Rc;

use codex_tui_core::features::documents::{File, Location, is_markdown};
use rtwk::focus::{Focus, FocusNode, KeyEventResult};
use rtwk::gestures::SelectionArea;
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, Expanded, Positioned, SizedBox, Stack,
    StackFit,
};
use rtwk::scroll::SingleChildScrollView;
use rtwk::style::Theme;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, Str};
use rtwk_rich::highlight::{CodeView, CodeViewController, language_named};
use rtwk_rich::image::Image;

use crate::app::theme::Tokens;
use crate::features::documents::{self, Fail, Load, Source, strings};
use crate::keymap::press::{PaneActivationGuard, PaneActivationKey};
use crate::widgets::markdown;

use super::{DockState, Msg};

/// A link the transcript opened: the file it names and the chat whose transcript named it.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub thread: codex_tui_core::ids::ThreadId,
    pub file: File,
}

/// One open document tab.
#[derive(Clone)]
pub(super) struct Tab {
    pub id: u64,
    pub source: Source,
    pub location: Option<Location>,
    pub name: Str,
    pub controller: CodeViewController,
    pub focus: FocusNode,
    /// The position of the link was taken (once per open).
    pub positioned: Rc<Cell<bool>>,
}

impl Tab {
    pub(super) fn new(id: u64, open: &Open) -> Self {
        Self {
            id,
            source: Source {
                thread: open.thread.clone(),
                path: open.file.path.clone(),
                image: open.file.is_image(),
                nonce: id,
            },
            location: open.file.location,
            name: Str::copy(File::name(&open.file.path)),
            controller: CodeViewController::new(),
            focus: FocusNode::new(),
            positioned: Rc::new(Cell::new(false)),
        }
    }

    pub(super) fn dispose(&self) {
        self.focus.dispose();
    }
}

/// The failure as two lines: what happened and what to do (oracle `open_error::lines`).
fn failure(fail: &Fail) -> (&str, &str) {
    match fail {
        Fail::NotFound => (strings::NOT_FOUND, strings::NOT_FOUND_HINT),
        Fail::Denied => (strings::DENIED, strings::DENIED_HINT),
        Fail::Other(message) => (strings::COULD_NOT_OPEN, message.as_str()),
    }
}

const SOURCE_BYTES: usize = 1024 * 1024;
const SOURCE_LINES: usize = 10_000;

fn failed(cx: &mut Cx<'_, DockState>, detail: String) -> AnyWidget {
    let theme = Theme::of(cx);
    Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(Text::line(strings::COULD_NOT_OPEN).style(theme.error.clone()))
        .child(Text::new(detail))
        .into()
}

fn source_view(tab: &Tab, path: &str, text: Rc<str>) -> AnyWidget {
    let mut code = CodeView::new(text)
        .line_numbers(true)
        .controller(tab.controller.clone())
        .focus_node(tab.focus.clone())
        .autofocus(true);
    if let Some(language) = path
        .rsplit_once('.')
        .map(|(_, extension)| language_named(extension))
    {
        code = code.language(language);
    }
    SelectionArea::new(code).into()
}

fn body(cx: &mut Cx<'_, DockState>, tab: &Tab, cwd: &str) -> AnyWidget {
    match documents::load(cx, &tab.source) {
        Load::Loading => Text::line(strings::OPENING)
            .style(Theme::of(cx).muted.clone())
            .into(),
        Load::Failed { fail, .. } => {
            let (title, detail) = failure(&fail);
            let theme = Theme::of(cx);
            Column::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(Text::line(title.to_owned()).style(theme.error.clone()))
                .child(Text::new(detail.to_owned()))
                .into()
        }
        Load::Image { bytes, .. } => Image::memory(bytes.to_vec()).into(),
        Load::Text { path, text } => {
            let code = tab.location.is_some() || !is_markdown(&path);
            if code && text.len() > SOURCE_BYTES {
                return failed(cx, strings::SOURCE_LIMIT_BYTES.to_owned());
            }
            if code && text.lines().take(SOURCE_LINES + 1).count() > SOURCE_LINES {
                return failed(cx, strings::SOURCE_LIMIT_LINES.to_owned());
            }
            if !code {
                let theme = Tokens::of(cx).transcript_markdown(cx);
                let math = markdown::math_preference(cx);
                let view = markdown::themed(markdown::view_in(&text, Some(cwd), math), theme);
                let scroll = SingleChildScrollView::new(view).focus_node(tab.focus.clone());
                SelectionArea::new(scroll.autofocus(true)).into()
            } else {
                if let Some(location) = tab.location
                    && !tab.positioned.replace(true)
                {
                    tab.controller
                        .scroll_to_line(i64::try_from(location.line).unwrap_or(1), Some(0.0));
                }
                source_view(tab, &path, Rc::from(&*text))
            }
        }
    }
}

/// The document of `tab` as the side area's content: its title, Esc to close, and the reader.
pub(super) fn view(cx: &mut Cx<'_, DockState>, tab: &Tab, cwd: &str) -> AnyWidget {
    let theme = Theme::of(cx);
    let content = body(cx, tab, cwd);
    let tell = cx.local_sender();
    let guard = rtwk::provider::read::<PaneActivationGuard, _>(cx);
    let id = tab.id;
    let hint = Positioned::new(
        BoxWidget::new().child(Text::line(strings::CLOSE_HINT).style(theme.muted.clone())),
    )
    .left(0)
    .right(0)
    .bottom(0);
    let page = Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(
            BoxWidget::new()
                .padding(EdgeInsets::x(1))
                .child(Text::line(tab.name.clone()).style(theme.primary.clone())),
        )
        .child(Expanded::new(1, content));
    let body: AnyWidget = Stack::new()
        .fit(StackFit::Expand)
        .child(page)
        .child(hint)
        .child(SizedBox::shrink())
        .into();
    let watched = documents::watch(tab.source.clone(), body);
    Focus::new(watched)
        .can_request_focus(false)
        .on_key_event(move |_, key| match PaneActivationKey::of_press(&key) {
            Some(activation @ PaneActivationKey::Escape) => {
                guard.arm(activation);
                tell(Msg::CloseDocument(id));
                KeyEventResult::Handled
            }
            _ => KeyEventResult::Ignored,
        })
        .into()
}
