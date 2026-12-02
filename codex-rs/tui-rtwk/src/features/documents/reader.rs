//! One file of the conversation, read-only, in the side dock (oracle `sidebar_document.rs`):
//! waiting, failed, Markdown, source and picture. The reading is the core feature's; the tab, its
//! position and its focus are the dock's state (ADR-013), kept here as a value the dock holds.
//! The dock says what closing the tab and tapping a link mean in its own messages.

use std::rc::Rc;

use codex_tui_core::features::documents::{Destination, File, Location, is_markdown};
use codex_tui_core::ids::ThreadId;
use rtwk::focus::{Focus, FocusNode, FocusScope, KeyBindings};
use rtwk::foundation::{ListenableBuilder, Listening, ValueNotifier};
use rtwk::gestures::SelectionArea;
use rtwk::layout::{Column, CrossAxisAlignment, EdgeInsets, Expanded, Padding, Row, SizedBox};
use rtwk::provider::Provider;
use rtwk::scroll::{ScrollController, ScrollNotification, ScrollPosition, SingleChildScrollView};
use rtwk::style::{Style, Theme};
use rtwk::widgets::Text;
use rtwk::{
    AnyWidget, Cx, Handler, Key, LayoutBuilder, NotificationListener, Rebuild, State,
    StatefulWidget, Str, impl_widget,
};
use rtwk_rich::highlight::{CodeView, CodeViewController, language_named};
use rtwk_rich::image::Image;
use rtwk_rich::markdown::MarkdownLinkTap;

use crate::app::theme::Tokens;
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

/// Compatibility no-op kept for `side_pane.rs` while it is edited in another branch.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Settled;

impl Settled {
    pub(crate) fn set(self, _: bool) {}
}

/// One open document tab.
#[derive(Clone)]
pub(crate) struct Tab {
    pub id: u64,
    pub source: Source,
    pub location: Option<Location>,
    pub name: Str,
    /// Where the Markdown reader stood when the tab was last scrolled (restored on remount).
    markdown_offset: Rc<ValueNotifier<i64>>,
    /// Where the source reader stood when the tab was parked (restored on remount).
    parked_line: Rc<ValueNotifier<Option<i64>>>,
    pub controller: CodeViewController,
    /// The tab's own node, there from the first frame (waiting, failure and picture have no
    /// reader): the dock gives it the focus when the tab opens, and Esc closes from it.
    pub focus: FocusNode,
    /// The reader's node (the scrolling Markdown or source), below `focus`.
    pub reader: FocusNode,
    /// No-op compatibility field for `side_pane.rs`.
    pub settled: Settled,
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
            markdown_offset: Rc::new(ValueNotifier::new(0)),
            parked_line: Rc::new(ValueNotifier::new(None)),
            controller: CodeViewController::new(),
            focus: FocusNode::new(),
            reader: FocusNode::new(),
            settled: Settled,
        };
        tab.open(open.file.location);
        tab
    }

    /// The link is tapped again (or the file chosen): the position it names is taken directly by
    /// `CodeViewController::scroll_to_line`. A link with no position leaves the reader where it
    /// is.
    pub(crate) fn open(&mut self, location: Option<Location>) {
        self.location = location;
        if let Some(location) = location {
            self.parked_line.set_value(None);
            self.controller
                .scroll_to_line(i64::try_from(location.line).unwrap_or(1), Some(0.0));
        }
    }

    /// The tab is read again from a new start (its read failed and the link was tapped again).
    pub(crate) fn read_again(&mut self, nonce: u64) {
        self.source.nonce = nonce;
    }

    /// The dock stops showing the tab: where its source reader stood is kept, for the reader that
    /// shows it next. The Markdown offset is tracked continuously by [`MarkdownPane`].
    pub(crate) fn park(&self) {
        if let Some((first, _)) = self.controller.lines_in_view() {
            self.parked_line.set_value(Some(first));
        }
    }

    pub(crate) fn dispose(&self) {
        self.controller.dispose();
        self.reader.dispose();
        self.focus.dispose();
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

fn arrow_column(above: bool, below: bool, muted: &Style) -> AnyWidget {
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
}

/// Scrolling Markdown reader: owns its `ScrollController`, observes it with `ListenableBuilder`
/// for the scroll arrows (no `ScrollNotification`) and persists its offset into `offset` via
/// `Listening` so tab switches resume at the same row.
#[derive(Clone)]
struct MarkdownPane {
    offset: Rc<ValueNotifier<i64>>,
    reader: FocusNode,
    autofocus: bool,
    view: AnyWidget,
    taps: Handler<MarkdownLinkTap>,
}

impl PartialEq for MarkdownPane {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.offset, &other.offset)
            && self.reader == other.reader
            && self.autofocus == other.autofocus
            && self.view == other.view
            && self.taps == other.taps
    }
}

struct MarkdownPaneState {
    scroll: ScrollController,
    listening: Option<Listening>,
}

impl StatefulWidget for MarkdownPane {
    type State = MarkdownPaneState;

    fn create_state(&self) -> MarkdownPaneState {
        MarkdownPaneState {
            scroll: ScrollController::with(self.offset.value(), false),
            listening: None,
        }
    }
}

impl_widget!(stateful eq MarkdownPane);

impl State for MarkdownPaneState {
    type Widget = MarkdownPane;
    type Msg = ();

    fn init_state(&mut self, _: &MarkdownPane, cx: &mut Cx<'_, Self>) {
        self.listening = Some(Listening::new(cx, Rc::new(self.scroll.clone()), ()));
    }

    fn dispose(&mut self) {
        self.listening = None;
        self.scroll.dispose();
    }

    fn update(&mut self, (): (), w: &MarkdownPane, _: &mut Cx<'_, Self>) -> Rebuild {
        if let Ok(position) = self.scroll.try_position()
            && position.has_extents()
        {
            w.offset.set_value(position.pixels());
        }
        Rebuild::No
    }

    fn build(&self, w: &MarkdownPane, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let muted = Theme::of(cx).muted.clone();
        let scroll_view = SingleChildScrollView::new(w.view.clone())
            .controller(self.scroll.clone())
            .focus_node(w.reader.clone())
            .autofocus(w.autofocus);
        let reader = Provider::value(LinkTaps(w.taps.clone()))
            .child(SelectionArea::new(scroll_view));
        let scroll = self.scroll.clone();
        let arrows = ListenableBuilder::new(Rc::new(self.scroll.clone()), move |_, _| {
            let (above, below) = scroll
                .try_position()
                .ok()
                .filter(ScrollPosition::has_extents)
                .map_or((false, false), |position| {
                    (
                        position.pixels() > 0,
                        position.pixels() < position.max_scroll_extent(),
                    )
                });
            arrow_column(above, below, &muted)
        });
        FocusScope::new(
            Row::new()
                .child(Expanded::new(1, reader))
                .child(SizedBox::new(Some(1), None, Some(arrows.into()))),
        )
        .into()
    }
}

/// Source code reader: restores a parked line on mount, relies on `CodeView::autofocus`, and
/// drives the right-edge scroll arrows from `ScrollNotification` with an immediate initial
/// fallback derived from viewport height and line count (no post-frame callback).
#[derive(Clone)]
struct SourcePane {
    path: String,
    text: Rc<str>,
    lines: i64,
    controller: CodeViewController,
    parked_line: Rc<ValueNotifier<Option<i64>>>,
    reader: FocusNode,
    autofocus: bool,
}

impl PartialEq for SourcePane {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.text == other.text
            && self.lines == other.lines
            && self.controller == other.controller
            && Rc::ptr_eq(&self.parked_line, &other.parked_line)
            && self.reader == other.reader
            && self.autofocus == other.autofocus
    }
}

struct SourcePaneState {
    reach: Rc<ValueNotifier<Option<(bool, bool)>>>,
}

impl StatefulWidget for SourcePane {
    type State = SourcePaneState;

    fn create_state(&self) -> SourcePaneState {
        SourcePaneState {
            reach: Rc::new(ValueNotifier::new(None)),
        }
    }
}

impl_widget!(stateful eq SourcePane);

fn observe_source_scroll(
    reader: AnyWidget,
    reach: Rc<ValueNotifier<Option<(bool, bool)>>>,
) -> AnyWidget {
    NotificationListener::<ScrollNotification>::new(reader)
        .on_notification(move |note| {
            reach.set_value(Some((
                note.metrics.pixels > 0,
                note.metrics.pixels < note.metrics.max_scroll_extent,
            )));
            false
        })
        .into()
}

impl State for SourcePaneState {
    type Widget = SourcePane;
    type Msg = ();

    fn init_state(&mut self, w: &SourcePane, _: &mut Cx<'_, Self>) {
        if let Some(line) = w.parked_line.value() {
            w.parked_line.set_value(None);
            w.controller.scroll_to_line(line, Some(0.0));
        }
    }

    fn build(&self, w: &SourcePane, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let muted = Theme::of(cx).muted.clone();
        let mut code = CodeView::new(w.text.clone())
            .line_numbers(true)
            .controller(w.controller.clone())
            .focus_node(w.reader.clone())
            .autofocus(w.autofocus);
        if let Some(language) = w
            .path
            .rsplit_once('.')
            .map(|(_, extension)| language_named(extension))
        {
            code = code.language(language);
        }
        let reader = observe_source_scroll(SelectionArea::new(code).into(), self.reach.clone());
        let reach = self.reach.clone();
        let lines = w.lines;
        let arrows = LayoutBuilder::new(move |_, constraints| {
            let viewport = i64::from(constraints.max_height.max(0));
            let (read, muted) = (reach.clone(), muted.clone());
            ListenableBuilder::new(reach.clone(), move |_, _| {
                let (above, below) = read.value().unwrap_or((false, lines > viewport));
                arrow_column(above, below, &muted)
            })
            .into()
        });
        FocusScope::new(
            Row::new()
                .child(Expanded::new(1, reader))
                .child(SizedBox::new(Some(1), None, Some(arrows.into()))),
        )
        .into()
    }
}

/// Transfers primary focus from `tab.focus` to `tab.reader` whenever the dock focuses an
/// already-loaded tab, without any post-frame callback.
#[derive(Clone, PartialEq)]
struct DocumentFocusRelay {
    focus: FocusNode,
    reader: FocusNode,
    child: AnyWidget,
}

struct DocumentFocusRelayState;

impl StatefulWidget for DocumentFocusRelay {
    type State = DocumentFocusRelayState;

    fn create_state(&self) -> DocumentFocusRelayState {
        DocumentFocusRelayState
    }
}

impl_widget!(stateful eq DocumentFocusRelay);

impl State for DocumentFocusRelayState {
    type Widget = DocumentFocusRelay;
    type Msg = bool;

    fn update(&mut self, focused: bool, w: &DocumentFocusRelay, _: &mut Cx<'_, Self>) -> Rebuild {
        if focused && w.focus.has_primary_focus() && w.reader.attached() {
            w.reader.request_focus();
        }
        Rebuild::No
    }

    fn build(&self, w: &DocumentFocusRelay, cx: &mut Cx<'_, Self>) -> AnyWidget {
        Focus::new(w.child.clone())
            .focus_node(w.focus.clone())
            .skip_traversal(true)
            .on_focus_change(cx.map(|focused| focused))
            .into()
    }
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
            let autofocus = tab.focus.has_primary_focus();
            if !code {
                let theme = Tokens::of(cx).transcript_markdown(cx);
                let math = markdown::math_preference(cx);
                let thread = tab.source.thread.clone();
                let view = markdown::reader(markdown::reader_view(&text, Some(cwd), math), theme);
                let taps =
                    cx.map(move |tap: MarkdownLinkTap| link(thread.clone(), tap.destination));
                let pane = AnyWidget::from(MarkdownPane {
                    offset: tab.markdown_offset.clone(),
                    reader: tab.reader.clone(),
                    autofocus,
                    view: view.into(),
                    taps,
                })
                .with_key(Key::value(tab.id));
                (pane, Some(strings::HINT_READ))
            } else {
                let lines = i64::try_from(text.lines().count()).unwrap_or(i64::MAX);
                let pane = AnyWidget::from(SourcePane {
                    path,
                    text: Rc::from(&*text),
                    lines,
                    controller: tab.controller.clone(),
                    parked_line: tab.parked_line.clone(),
                    reader: tab.reader.clone(),
                    autofocus,
                })
                .with_key(Key::value(tab.id));
                (pane, Some(strings::HINT_READ))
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
    let focus = DocumentFocusRelay {
        focus: tab.focus.clone(),
        reader: tab.reader.clone(),
        child: page.into(),
    };
    KeyBindings::new([("escape", cx.map(move |()| close.clone()))], focus)
        .include_repeats(false)
        .debug_label("document-reader")
        .into()
}
