//! One file of the conversation, read-only, in the side dock (oracle `sidebar_document.rs`):
//! waiting, failed, Markdown, source and picture. The reading is the core feature's; the tab, its
//! position and its focus are the dock's state (ADR-013), kept here as a value the dock holds.
//! The dock says what closing the tab and tapping a link mean in its own messages.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use codex_tui_core::features::documents::{Destination, File, Location, is_markdown};
use codex_tui_core::ids::ThreadId;
use rtwk::binding::AppBinding;
use rtwk::focus::{Focus, FocusNode, KeyEventResult};
use rtwk::foundation::{ListenableBuilder, ValueNotifier};
use rtwk::gestures::SelectionArea;
use rtwk::layout::{Column, CrossAxisAlignment, EdgeInsets, Expanded, Padding, Row, SizedBox};
use rtwk::provider::Provider;
use rtwk::scroll::{ScrollController, ScrollNotification, ScrollPosition, SingleChildScrollView};
use rtwk::style::{Style, Theme};
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, NotificationListener, Rebuild, State, Str};
use rtwk_rich::highlight::{CodeView, CodeViewController, language_named};
use rtwk_rich::image::Image;
use rtwk_rich::markdown::MarkdownLinkTap;

use crate::app::theme::Tokens;
use crate::keymap::press::{PaneActivationGuard, PaneActivationKey};
use crate::widgets::markdown::{self, LinkTaps};

use super::{self as documents, Fail, Load, Source, strings};

/// A link the transcript opened: the file it names and the chat whose transcript named it.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub thread: ThreadId,
    pub file: File,
}

impl Open {
    pub fn new(thread: ThreadId, file: File) -> Self {
        Self { thread, file }
    }

    /// The file a link destination of `thread`'s transcript names, none for a destination that is
    /// not a file this reader opens.
    pub fn link(thread: ThreadId, destination: &str) -> Option<Self> {
        match Destination::parse(destination)? {
            Destination::File(file) => Some(Self::new(thread, file)),
            Destination::Web(_) => None,
        }
    }
}

/// One open document tab.
#[derive(Clone)]
pub(crate) struct Tab {
    pub id: u64,
    pub source: Source,
    pub location: Option<Location>,
    pub name: Str,
    /// The scroll of the Markdown reader. A tab that is not shown has no reader, so `park` hands
    /// the next one a controller that starts where this one stood.
    scroll: Rc<RefCell<ScrollController>>,
    pub controller: CodeViewController,
    /// Whether text lies above and below the window of the reader (what the arrows are drawn
    /// from).
    reach: Rc<ValueNotifier<(bool, bool)>>,
    /// The tab's own node, there from the first frame (waiting, failure and picture have no
    /// reader): the dock gives it the focus when the tab opens, and Esc closes from it.
    pub focus: FocusNode,
    /// The reader's node (the scrolling Markdown or source), below `focus`.
    pub reader: FocusNode,
    /// The line the source reader is to show at its top, taken once the reader is there: the
    /// link's line, or the line the reader stood at when the tab was parked.
    goto: Rc<Cell<Option<i64>>>,
    /// The focus went from `focus` to the reader (once per open, when there is a reader).
    pub settled: Rc<Cell<bool>>,
}

impl Tab {
    pub(crate) fn new(id: u64, open: &Open) -> Self {
        let mut tab = Self {
            id,
            source: Source {
                thread: open.thread.clone(),
                path: open.file.path.clone(),
                image: open.file.is_image(),
                nonce: id,
            },
            location: None,
            name: Str::copy(File::name(&open.file.path)),
            scroll: Rc::new(RefCell::new(ScrollController::new())),
            controller: CodeViewController::new(),
            reach: Rc::new(ValueNotifier::new((false, false))),
            focus: FocusNode::new(),
            reader: FocusNode::new(),
            goto: Rc::new(Cell::new(None)),
            settled: Rc::new(Cell::new(false)),
        };
        tab.open(open.file.location);
        tab
    }

    /// The link is tapped again (or the file chosen): the position it names is taken, and the
    /// focus comes to the reader anew. A link with no position leaves the reader where it is.
    pub(crate) fn open(&mut self, location: Option<Location>) {
        self.location = location;
        if let Some(location) = location {
            self.goto
                .set(Some(i64::try_from(location.line).unwrap_or(1)));
        }
        self.settled.set(false);
    }

    /// The tab is read again from a new start (its read failed and the link was tapped again).
    pub(crate) fn read_again(&mut self, nonce: u64) {
        self.source.nonce = nonce;
    }

    /// The dock stops showing the tab: where its reader stood is kept, for the reader that
    /// shows it next. The loaded file is the feature's and stays while the tab is open.
    pub(crate) fn park(&self) {
        let offset = self
            .scroll
            .borrow()
            .try_position()
            .ok()
            .map(|position| position.pixels());
        if let Some(offset) = offset {
            *self.scroll.borrow_mut() = ScrollController::with(offset, false);
        }
        if let Some((first, _)) = self.controller.lines_in_view() {
            self.goto.set(Some(first));
        }
        self.settled.set(false);
    }

    pub(crate) fn dispose(&self) {
        self.reader.dispose();
        self.focus.dispose();
    }

    /// The reader is there: the focus the dock put on the tab's node goes to it, once, when
    /// nothing took it meanwhile, and the arrows learn where the reader stands (its first layout
    /// sends no scroll notification). `lines` is the number of lines of a source reader.
    fn settle<S: State>(&self, cx: &mut Cx<'_, S>, lines: Option<i64>) {
        if self.settled.replace(true) {
            return;
        }
        let (home, reader) = (self.focus.clone(), self.reader.clone());
        let (scroll, controller, reach) = (
            self.scroll.borrow().clone(),
            self.controller.clone(),
            self.reach.clone(),
        );
        if let Some(binding) = AppBinding::maybe_of(cx) {
            binding.add_post_frame_callback(cx.callback_with(move |_, _, _| {
                if home.has_primary_focus() {
                    reader.request_focus();
                }
                let reached = match lines {
                    None => scroll
                        .try_position()
                        .ok()
                        .filter(ScrollPosition::has_extents)
                        .map(|position| {
                            (
                                position.pixels() > 0,
                                position.pixels() < position.max_scroll_extent(),
                            )
                        }),
                    Some(lines) => controller
                        .lines_in_view()
                        .map(|(first, last)| (first > 1, last < lines)),
                };
                if let Some(reached) = reached {
                    reach.set_value(reached);
                }
                Rebuild::No
            }));
        }
    }
}

/// The failure as the oracle's `open_error::lines` tells it: what happened, the file the read
/// tried (its name, then the folder), and what to do.
fn failure(fail: &Fail) -> (&str, &str) {
    match fail {
        Fail::NotFound => (strings::NOT_FOUND, strings::NOT_FOUND_HINT),
        Fail::Denied => (strings::DENIED, strings::DENIED_HINT),
        Fail::Server(message) => (strings::COULD_NOT_OPEN, message.as_str()),
        Fail::NoWorkspace => (strings::COULD_NOT_OPEN, strings::NO_WORKSPACE),
        Fail::WindowsHost => (strings::COULD_NOT_OPEN, strings::WINDOWS_HOST),
        Fail::NoHostPath => (strings::COULD_NOT_OPEN, strings::NO_HOST_PATH),
        Fail::Changed => (strings::COULD_NOT_OPEN, strings::CHANGED),
        Fail::Connection => (strings::COULD_NOT_OPEN, strings::CONNECTION),
        Fail::Mismatch => (strings::COULD_NOT_OPEN, strings::MISMATCH),
        Fail::NotUtf8 => (strings::COULD_NOT_OPEN, strings::NOT_UTF8),
        Fail::NotText => (strings::COULD_NOT_OPEN, strings::NOT_TEXT),
    }
}

fn failed_lines<S: State>(
    cx: &mut Cx<'_, S>,
    heading: &str,
    heading_style: Option<Style>,
    path: &str,
    hint: &str,
) -> AnyWidget {
    let theme = Theme::of(cx);
    let bold = Tokens::of(cx).bold();
    let (directory, name) = path
        .rsplit_once('/')
        .map_or(("", path), |(directory, name)| (directory, name));
    let mut column = Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(Text::line(""))
        .child(Text::line(heading.to_owned()).style(heading_style.unwrap_or(theme.error.clone())))
        .child(Text::line(""))
        .child(Text::new(name.to_owned()).style(bold));
    if !directory.is_empty() {
        column = column.child(Text::new(strings::in_folder(directory)).style(theme.muted.clone()));
    }
    column
        .child(Text::line(""))
        .child(Text::new(hint.to_owned()))
        .into()
}

const SOURCE_BYTES: usize = 1024 * 1024;
const SOURCE_LINES: usize = 10_000;

fn failed<S: State>(cx: &mut Cx<'_, S>, path: &str, detail: &str) -> AnyWidget {
    failed_lines(cx, strings::COULD_NOT_OPEN, None, path, detail)
}

/// The reader and, in the column the oracle keeps free at its right, the arrows of
/// `paint_document_scroll_indicators`: "↑" on the first row while text lies above, "↓" on the
/// last while text lies below. `reach` holds which, as the reader's own scroll notifications
/// tell it (the first layout sends none: `Tab::settle` seeds it).
fn with_arrows<S: State>(
    cx: &mut Cx<'_, S>,
    reader: AnyWidget,
    reach: Rc<ValueNotifier<(bool, bool)>>,
) -> AnyWidget {
    let muted = Theme::of(cx).muted.clone();
    let (tell, read) = (reach.clone(), reach.clone());
    let reader =
        NotificationListener::<ScrollNotification>::new(reader).on_notification(move |note| {
            tell.set_value((
                note.metrics.pixels > 0,
                note.metrics.pixels < note.metrics.max_scroll_extent,
            ));
            false
        });
    let arrows = ListenableBuilder::new(reach, move |_, _| {
        let (above, below) = read.value();
        let arrow = |shown: bool, glyph: &'static str| -> AnyWidget {
            Text::line(if shown { glyph } else { " " })
                .style(muted.clone())
                .into()
        };
        Column::new()
            .child(arrow(above, "↑"))
            .child(Expanded::new(1, SizedBox::shrink()))
            .child(arrow(below, "↓"))
            .into()
    });
    Row::new()
        .child(Expanded::new(1, reader))
        .child(SizedBox::new(Some(1), None, Some(arrows.into())))
        .into()
}

fn source_view(tab: &Tab, path: &str, text: Rc<str>) -> AnyWidget {
    let mut code = CodeView::new(text)
        .line_numbers(true)
        .controller(tab.controller.clone())
        .focus_node(tab.reader.clone());
    if let Some(language) = path
        .rsplit_once('.')
        .map(|(_, extension)| language_named(extension))
    {
        code = code.language(language);
    }
    SelectionArea::new(code).into()
}

fn body<S: State>(
    cx: &mut Cx<'_, S>,
    tab: &Tab,
    cwd: &str,
    link: impl Fn(ThreadId, String) -> S::Msg + 'static,
) -> (AnyWidget, Option<&'static str>) {
    match documents::load(cx, &tab.source) {
        Load::Loading => (
            Text::line(strings::OPENING)
                .style(Theme::of(cx).muted.clone())
                .into(),
            None,
        ),
        Load::Failed { path, fail } => {
            let (title, detail) = failure(&fail);
            let style = matches!(fail, Fail::NotFound).then(|| Theme::of(cx).warning.clone());
            let path = path.unwrap_or_else(|| tab.source.path.clone());
            (
                failed_lines(cx, title, style, &path, detail),
                Some(strings::HINT_FAILED),
            )
        }
        Load::Image { bytes, .. } => (
            Image::memory(bytes.to_vec()).into(),
            Some(strings::HINT_IMAGE),
        ),
        Load::Text { path, text } => {
            let code = tab.location.is_some() || !is_markdown(&path);
            if code && text.len() > SOURCE_BYTES {
                return (
                    failed(cx, &path, strings::SOURCE_LIMIT_BYTES),
                    Some(strings::HINT_FAILED),
                );
            }
            if code && text.lines().take(SOURCE_LINES + 1).count() > SOURCE_LINES {
                return (
                    failed(cx, &path, strings::SOURCE_LIMIT_LINES),
                    Some(strings::HINT_FAILED),
                );
            }
            if !code {
                let theme = Tokens::of(cx).transcript_markdown(cx);
                let math = markdown::math_preference(cx);
                let thread = tab.source.thread.clone();
                let view = markdown::themed(markdown::view_in(&text, Some(cwd), math), theme);
                let taps =
                    cx.map(move |tap: MarkdownLinkTap| link(thread.clone(), tap.destination));
                tab.settle(cx, None);
                let scroll = SingleChildScrollView::new(view)
                    .controller(tab.scroll.borrow().clone())
                    .focus_node(tab.reader.clone());
                let reader = SelectionArea::new(scroll);
                let reader = with_arrows(
                    cx,
                    Provider::value(LinkTaps(taps)).child(reader).into(),
                    tab.reach.clone(),
                );
                (reader, Some(strings::HINT_READ))
            } else {
                if let Some(line) = tab.goto.take() {
                    tab.controller.scroll_to_line(line, Some(0.0));
                }
                tab.settle(
                    cx,
                    Some(i64::try_from(text.lines().count()).unwrap_or(i64::MAX)),
                );
                let reader = with_arrows(
                    cx,
                    source_view(tab, &path, Rc::from(&*text)),
                    tab.reach.clone(),
                );
                (reader, Some(strings::HINT_READ))
            }
        }
    }
}

/// The document of `tab` as the side area's content: the reader and its hints, Esc says `close`
/// and a Markdown link a tap says `link` of (the chat that named the file, the destination).
pub(crate) fn view<S: State>(
    cx: &mut Cx<'_, S>,
    tab: &Tab,
    cwd: &str,
    close: S::Msg,
    link: impl Fn(ThreadId, String) -> S::Msg + 'static,
) -> AnyWidget
where
    S::Msg: Clone,
{
    let theme = Theme::of(cx);
    let (content, hint) = body(cx, tab, cwd, link);
    let tell = cx.local_sender();
    let guard = rtwk::provider::read::<PaneActivationGuard, _>(cx);
    // One column of margin each side, the reader, a blank row and the hint (oracle `paint`).
    let mut page = Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(Expanded::new(1, Padding::new(EdgeInsets::x(1), content)));
    if let Some(hint) = hint {
        page = page.child(Text::line("")).child(Padding::new(
            EdgeInsets::x(1),
            Text::line(hint).style(theme.muted.clone()),
        ));
    }
    Focus::new(page)
        .focus_node(tab.focus.clone())
        .skip_traversal(true)
        .on_key_event(move |_, key| match PaneActivationKey::of_press(&key) {
            Some(activation @ PaneActivationKey::Escape) => {
                guard.arm(activation);
                tell(close.clone());
                KeyEventResult::Handled
            }
            _ => KeyEventResult::Ignored,
        })
        .into()
}
