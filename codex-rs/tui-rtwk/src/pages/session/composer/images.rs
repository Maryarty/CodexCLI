//! The images of a draft above its field (mod.rs: `remote`): the URLs a resumed or edited message
//! brings, as rows `[Image #n]` the keyboard selects and deletes ([`RemoteImages`],
//! [`RemoteImageKeys`], [`RemoteImagesBar`]), and the thumbnails of the local attachments
//! ([`AttachmentThumbnails`]).
//!
//! The remote rows are numbered first; the local placeholders of the draft follow them
//! (`remote.len() + n`). The draft listens to `remote.listenable()` and relabels its own when the
//! count moves: the number of a local image is the draft's, this file never touches its text.

use std::path::PathBuf;
use std::rc::Rc;

use rtwk::AnyWidget;
use rtwk::Cx;
use rtwk::Key;
use rtwk::LayoutBuilder;
use rtwk::StatelessWidget;
use rtwk::binding::{AppBinding, InputListener, ScreenMode};
use rtwk::editing::EditingKeys;
use rtwk::editing::TextEditingController;
use rtwk::focus::KeyPress;
use rtwk::foundation::Listenable;
use rtwk::foundation::ListenableBuilder;
use rtwk::foundation::ValueListenableBuilder;
use rtwk::foundation::ValueNotifier;
use rtwk::gestures::ExcludeSelection;
use rtwk::gestures::Listener;
use rtwk::gestures::PointerEvent;
use rtwk::graphics::GraphicsScope;
use rtwk::hooks::{HookBuilder, use_value_notifier};
use rtwk::provider::Provider;
use rtwk::impl_widget;
use rtwk::layout::Column;
use rtwk::layout::EdgeInsets;
use rtwk::layout::Padding;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::style::Attrs;
use rtwk::style::Style;
use rtwk::text::Text;
use rtwk_core::graphics::GraphicsProtocol;
use rtwk_core::input::InputEvent;
use rtwk_rich::image::Image;

use codex_protocol::models::local_image_label_text;
use codex_tui_core::app::effects::ImageSize;
use codex_tui_core::ids::ThreadId;

use super::vim::VimController;
use crate::app::theme::Tokens;
use crate::features::attachment_thumbnail;
use crate::keymap::meaning;

// ------------------------------------------------------------------------ the controller --

/// What the rows are: the URLs and the selected row.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
struct Rows {
    urls: Vec<String>,
    selected: Option<usize>,
}

/// The remote images of a draft and the row selected among them (Flutter's controller: one
/// `ValueNotifier`, clones share it). The selection is the keyboard's only: setting or taking the
/// URLs ends it. The bar shows the selected row as the last of its window.
#[derive(Clone)]
pub struct RemoteImages(Rc<ValueNotifier<Rows>>);

impl Default for RemoteImages {
    fn default() -> Self {
        RemoteImages(Rc::new(ValueNotifier::new(Rows::default())))
    }
}

impl RemoteImages {
    /// The rows are `urls`, nothing selected.
    pub fn set(&self, urls: Vec<String>) {
        self.0.set_value(Rows {
            urls,
            selected: None,
        });
    }

    /// The URLs, in their order.
    pub fn urls(&self) -> Vec<String> {
        self.0.with(|rows| rows.urls.clone())
    }

    /// The URLs, and none left (a message takes them away to send them).
    pub fn take(&self) -> Vec<String> {
        let urls = self.urls();
        if !urls.is_empty() {
            self.set(Vec::new());
        }
        urls
    }

    pub fn len(&self) -> usize {
        self.0.with(|rows| rows.urls.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The selected row.
    pub fn selected(&self) -> Option<usize> {
        self.0.with(|rows| rows.selected)
    }

    /// Tells when the URLs or the selection move.
    pub fn listenable(&self) -> Rc<dyn Listenable> {
        self.0.clone()
    }

    /// The selection ends (it tells only when there was one).
    pub fn deselect(&self) {
        if self.selected().is_some() {
            self.0.update(|rows| rows.selected = None);
        }
    }

    fn up(&self) -> bool {
        let len = self.len();
        match self.selected() {
            Some(row) => self.select(Some(row.saturating_sub(1))),
            None if len > 0 => self.select(Some(len - 1)),
            None => false,
        }
    }

    fn down(&self) -> bool {
        let Some(row) = self.selected() else {
            return false;
        };
        let below = (row + 1 < self.len()).then_some(row + 1);
        self.select(below)
    }

    /// The selected row goes; the one now at its place (or the last) is selected.
    fn remove(&self) -> bool {
        let Some(row) = self.selected() else {
            return false;
        };
        self.0.update(|rows| {
            if row < rows.urls.len() {
                rows.urls.remove(row);
            }
            rows.selected = (!rows.urls.is_empty()).then(|| row.min(rows.urls.len() - 1));
        });
        true
    }

    /// The row is selected; none: the selection ends.
    pub fn select(&self, row: Option<usize>) -> bool {
        self.0.update(|rows| rows.selected = row);
        true
    }
}

// ----------------------------------------------------------------------------- the keys --

/// What a key of the rows does.
#[derive(Clone, Copy)]
enum Step {
    Up,
    Down,
    Remove,
}

/// The keys the rows take, as a keymap file spells them (a mode's hardwired keys, `meaning`).
const STEPS: &[(&[&str], Step)] = &[
    (&["up"], Step::Up),
    (&["down"], Step::Down),
    (&["delete", "backspace"], Step::Remove),
];

impl RemoteImages {
    /// A key at the field with its caret at the start or not: Up goes to the row above, or to the
    /// last from the start of the draft; Down to the row below, or leaves them; Delete and
    /// Backspace remove the selected one. True when it was this file's key; any other ends the
    /// selection and is the field's.
    fn key(&self, key: &KeyPress, caret_at_start: bool, vim: Option<&VimController>) -> bool {
        let took = match meaning(STEPS, key) {
            Some(Step::Up) if self.selected().is_some() || caret_at_start => self.up(),
            Some(Step::Down) => self.down(),
            Some(Step::Remove) => match vim.filter(|v| v.enabled()) {
                Some(vim) => vim.direct(|| self.remove()),
                None => self.remove(),
            },
            _ => false,
        };
        if !took {
            self.deselect();
        }
        took
    }
}

/// The rows' keys, an `EditingKeys` layer below the history's (an Up at the start of the draft
/// selects the last row before it walks the history): the field's own Delete and Backspace are
/// the rows' while one is selected, and that takes them before the field does. Always mounted
/// (a layer that came and went with the rows would move the field's render object under a new
/// parent as the first row arrives).
#[derive(Clone)]
pub struct RemoteImageKeys {
    pub text: TextEditingController,
    pub remote: RemoteImages,
    pub vim: Option<VimController>,
    pub child: AnyWidget,
}

impl PartialEq for RemoteImageKeys {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && Rc::ptr_eq(&self.remote.0, &other.remote.0)
            && self.vim == other.vim
            && self.child == other.child
    }
}

impl_widget!(stateless eq RemoteImageKeys);

impl StatelessWidget for RemoteImageKeys {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        let (remote, text, vim, child) = (
            self.remote.clone(),
            self.text.clone(),
            self.vim.clone(),
            self.child.clone(),
        );
        HookBuilder::new(move |h| {
            let (keys, vim) = (remote.clone(), vim.clone());
            let field = EditingKeys::new(
                move |text, key, _| {
                    let selection = text.selection();
                    // a mouse selection is the field's
                    if !selection.is_collapsed() {
                        keys.deselect();
                        return false;
                    }
                    keys.key(key, selection.extent_offset == 0, vim.as_ref())
                },
                child.clone(),
            )
            .controller(text.clone());
            // a press in the draft is the field's and ends the selection
            let rows = remote.clone();
            let pressed = h.callback(move |_: PointerEvent, _| rows.deselect());
            Listener::new().on_pointer_down(pressed).child(field).into()
        })
        .into()
    }
}

// ------------------------------------------------------------------------------ the rows --

/// The rows `[Image #n]` of the remote images, the selected one reversed, and a blank row under
/// them. Shows at most `max_rows` of them in a window that follows the selected one.
#[derive(Clone)]
pub struct RemoteImagesBar {
    pub remote: RemoteImages,
    pub max_rows: usize,
}

impl RemoteImagesBar {
    pub fn new(remote: RemoteImages) -> RemoteImagesBar {
        RemoteImagesBar {
            remote,
            max_rows: usize::MAX,
        }
    }

    #[must_use]
    pub fn max_rows(mut self, rows: usize) -> RemoteImagesBar {
        self.max_rows = rows;
        self
    }
}

impl PartialEq for RemoteImagesBar {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.remote.0, &other.remote.0) && self.max_rows == other.max_rows
    }
}

impl_widget!(stateless eq RemoteImagesBar);

impl StatelessWidget for RemoteImagesBar {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        let (remote, max_rows) = (self.remote.clone(), self.max_rows);
        ListenableBuilder::new(remote.0.clone(), move |cx, _| {
            let (len, selected) = (remote.len(), remote.selected());
            if len.min(max_rows) == 0 {
                return SizedBox::fixed(0, 0).into();
            }
            let label = Tokens::of(cx).info();
            // the selected row is the last of the window (the first rows when it is near the top)
            let shown = len.min(max_rows);
            let first = selected.unwrap_or_default().saturating_sub(shown - 1).min(len - shown);
            let rows = (first..first + shown).fold(
                Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Start),
                |column, index| {
                    let style = if selected == Some(index) {
                        label.clone().merge(&Style::new().attrs(Attrs::REVERSE))
                    } else {
                        label.clone()
                    };
                    column.child(Text::line(local_image_label_text(index + 1)).style(style))
                },
            );
            // one blank row between the rows and the draft
            rows.child(SizedBox::fixed(0, 1)).into()
        })
        .into()
    }
}

// -------------------------------------------------------------------------- thumbnails --

/// One local attachment as the strip shows it: its placeholder, its file and when it was
/// attached (the host reads a file for the number it was attached by).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Thumb {
    pub label: String,
    pub path: PathBuf,
    pub sequence: u64,
}

const TILE_WIDTH: usize = 6;
const TILE_HEIGHT: i32 = 3;
/// Where the field starts (the prompt mark's columns): the strip stands over the field.
const INSET: i32 = 2;
/// The rows the page needs for the strip: the tiles, a blank row under them, the field's row, the
/// composer's insets and a footer row. Under them the placeholders in the field stay alone.
const REQUIRED_PAGE_ROWS: i32 = TILE_HEIGHT + 1 + 4;

/// How many tiles fit `width` cells (one blank between them) with the `+N` badge for the rest.
pub fn visible_thumbnails(width: usize, count: usize) -> (usize, usize) {
    let mut visible = ((width + 1) / (TILE_WIDTH + 1)).min(count);
    while visible > 0 && visible < count {
        let badge = 2 + (count - visible).ilog10() as usize;
        if visible * (TILE_WIDTH + 1) + badge <= width {
            break;
        }
        visible -= 1;
    }
    (visible, count - visible)
}

/// The rows of the page the composer stands in (its terminal's, or the inline region's room).
#[derive(Clone, Copy, PartialEq)]
pub(in crate::pages::session) struct PageRows {
    pub rows: i32,
    pub inline: bool,
}

/// `child` knows how many rows the page has: what the composer shows of its images depends on it
/// (the fullscreen pane leaves the transcript a third of them; a strip of thumbnails wants a page
/// of [`REQUIRED_PAGE_ROWS`]). The inline region has only the rows it asks for, so there the
/// page is the terminal's, as its resizes tell it.
pub fn page_room(child: AnyWidget) -> AnyWidget {
    HookBuilder::new(move |h| {
        let terminal = use_value_notifier(h, None::<i32>, None);
        let resized = terminal.clone();
        let child = child.clone();
        let page = ValueListenableBuilder::new(terminal, move |_, reported: &Option<i32>, _| {
            let (reported, child) = (*reported, child.clone());
            LayoutBuilder::new(move |cx, room| {
                let inline = AppBinding::maybe_of(cx)
                    .is_some_and(|binding| binding.mode() == ScreenMode::Inline);
                let rows = reported.filter(|_| inline).unwrap_or(room.max_height);
                Provider::value(PageRows { rows, inline })
                    .update_should_notify(|old, new| old != new)
                    .child(child.clone())
                    .into()
            })
            .into()
        });
        InputListener::new(page, move |event| {
            if let InputEvent::Resize { height, .. } = event
                && let Ok(rows) = i32::try_from(*height)
            {
                resized.set_value(Some(rows));
            }
            false
        })
        .into()
    })
    .into()
}

/// The rows the fullscreen composer has of the page, none in the inline region (where it grows).
/// Remote image rows keep an 8-row floor (`side_pane::composer_height_limit`); a plain draft
/// shrinks to two-thirds of the page (at least 3 rows for a single prompt line plus insets) so the
/// transcript stays visible on short terminals.
fn owned_composer_rows<S>(cx: &mut Cx<'_, S>, floor: i32) -> Option<i32> {
    let page = Provider::<PageRows>::maybe_of(cx, true)?;
    if page.inline {
        return None;
    }
    // the pane leaves room above the composer for the transcript
    Some((page.rows.saturating_mul(2) / 3).max(floor).min(page.rows))
}

/// What the fullscreen composer leaves of its page to the `remote` image rows and the field.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::pages::session) struct Window {
    /// How many of the image rows are shown.
    pub rows_shown: usize,
    /// The lines the field may have.
    pub field_lines: usize,
    /// The rows the composer may take; none: it grows as it needs (inline).
    pub height: Option<i32>,
}

/// The composer keeps a blank row under the image rows and at least one row for the field; the
/// inline one shows them all.
pub(in crate::pages::session) fn remote_window<S>(cx: &mut Cx<'_, S>, remote: usize) -> Window {
    // the fullscreen pane's top and bottom insets are outside this column; keep at least 3 field
    // lines (5 rows with insets) when empty of remote images, 8 rows with remote images
    let floor = if remote > 0 { 8 } else { 5 };
    let height = owned_composer_rows(cx, floor).map(|rows| rows.saturating_sub(2).max(1));
    let Some(rows) = height else {
        return Window {
            rows_shown: remote,
            field_lines: 6,
            height,
        };
    };
    let shown = remote.min(usize::try_from(rows.saturating_sub(2)).unwrap_or(0));
    let lines = (rows - i32::try_from(shown).unwrap_or(0) - i32::from(shown > 0)).clamp(1, 6);
    Window {
        rows_shown: shown,
        field_lines: usize::try_from(lines).unwrap_or(1),
        height,
    }
}

/// The pixels a tile asks the host for, on a terminal that shows images.
fn image_bounds<S>(cx: &mut Cx<'_, S>) -> Option<ImageSize> {
    let caps = GraphicsScope::of(cx)?;
    let reported = caps.cell_pixel_width > 0 && caps.cell_pixel_height > 0;
    let (cell_width, cell_height) = match caps.protocol {
        GraphicsProtocol::Kitty | GraphicsProtocol::Sixel if reported => {
            (caps.cell_pixel_width, caps.cell_pixel_height)
        }
        GraphicsProtocol::Kitty => (8, 16),
        _ => return None,
    };
    Some(ImageSize {
        width: cell_width.saturating_mul(TILE_WIDTH as u32).min(384) as u16,
        height: cell_height.saturating_mul(TILE_HEIGHT as u32).min(160) as u16,
    })
}

/// The strip of the local attachments' thumbnails, in the order their placeholders are in the
/// draft (the draft's to give), 6 x 3 cells each, over the field; what does not fit is `+N`. Drawn
/// on a terminal that shows images and a page tall enough for it; each tile is the preview the
/// host read of its file (the placeholder's words until it has), and the host reads it for as long
/// as the tile is mounted.
#[derive(Clone, PartialEq, Eq)]
pub struct AttachmentThumbnails {
    pub thread: ThreadId,
    pub images: Vec<Thumb>,
}

impl_widget!(stateless eq AttachmentThumbnails);

impl StatelessWidget for AttachmentThumbnails {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tall = Provider::<PageRows>::maybe_of(cx, true)
            .is_some_and(|page| page.rows >= REQUIRED_PAGE_ROWS);
        let (Some(size), true, false) = (image_bounds(cx), tall, self.images.is_empty()) else {
            return SizedBox::shrink().into();
        };
        let (thread, images) = (self.thread.clone(), self.images.clone());
        LayoutBuilder::new(move |cx, room| {
            let columns = usize::try_from(room.max_width.saturating_sub(INSET)).unwrap_or(0);
            let (visible, hidden) = visible_thumbnails(columns, images.len());
            let dim = Tokens::of(cx).dim();
            let mut row = Row::new()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .main_axis_size(MainAxisSize::Min);
            for (at, thumb) in images.iter().take(visible).enumerate() {
                if at > 0 {
                    row = row.child(SizedBox::fixed(1, 0));
                }
                let label = thumb.label.clone();
                let words = dim.clone();
                let tile = attachment_thumbnail(
                    cx,
                    thread.clone(),
                    thumb.sequence,
                    thumb.path.to_string_lossy().into_owned(),
                    size,
                    move |preview| match preview {
                        Some(preview) => Image::memory(preview.png)
                            .width(TILE_WIDTH as i32)
                            .height(TILE_HEIGHT)
                            .into(),
                        None => SizedBox::fixed(
                            TILE_WIDTH as i32,
                            TILE_HEIGHT,
                        )
                        .child(Text::new(label).style(words))
                        .into(),
                    },
                );
                row = row.child(tile.with_key(Key::value(thumb.sequence)));
            }
            if hidden > 0 {
                let badge = format!("+{hidden}");
                if visible == 0 && columns < badge.len() {
                    return SizedBox::shrink().into();
                }
                if visible > 0 {
                    row = row.child(SizedBox::fixed(1, 0));
                }
                row = row.child(Text::new(badge).style(dim));
            }
            // a blank row between the strip and the draft
            ExcludeSelection::new(Padding::new(EdgeInsets::only(INSET, 0, 0, 1), row)).into()
        })
        .into()
    }
}
