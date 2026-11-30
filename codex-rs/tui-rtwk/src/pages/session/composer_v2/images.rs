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
use rtwk::LayoutBuilder;
use rtwk::StatelessWidget;
use rtwk::editing::EditingKeys;
use rtwk::editing::TextEditingController;
use rtwk::focus::KeyPress;
use rtwk::foundation::Listenable;
use rtwk::foundation::ListenableBuilder;
use rtwk::foundation::ValueNotifier;
use rtwk::graphics::GraphicsScope;
use rtwk::impl_widget;
use rtwk::layout::BoxConstraints;
use rtwk::layout::Column;
use rtwk::layout::ConstrainedBox;
use rtwk::layout::CrossAxisAlignment;
use rtwk::layout::MainAxisSize;
use rtwk::layout::Row;
use rtwk::layout::SizedBox;
use rtwk::layout::UNBOUNDED;
use rtwk::scroll::ListController;
use rtwk::scroll::ListView;
use rtwk::style::Attrs;
use rtwk::style::Style;
use rtwk::text::Text;
use rtwk_core::graphics::GraphicsProtocol;

use codex_protocol::models::local_image_label_text;

use crate::app::theme::Tokens;
use crate::keymap::meaning;

// ------------------------------------------------------------------------ the controller --

/// What the rows are: the URLs and the selected row.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
struct Rows {
    urls: Vec<String>,
    selected: Option<usize>,
}

/// The remote images of a draft and the row selected among them (Flutter's controller: one
/// `ValueNotifier` and the `ListController` of the rows' window, clones share them). The
/// selection is the keyboard's only: setting or taking the URLs ends it. Selecting a row shows it.
#[derive(Clone)]
pub struct RemoteImages(Rc<ValueNotifier<Rows>>, ListController);

impl Default for RemoteImages {
    fn default() -> Self {
        RemoteImages(
            Rc::new(ValueNotifier::new(Rows::default())),
            ListController::new(),
        )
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
        if let Some(row) = self.selected() {
            self.1.ensure_index_visible(row);
        }
        true
    }

    fn select(&self, row: Option<usize>) -> bool {
        self.0.update(|rows| rows.selected = row);
        if let Some(row) = row {
            self.1.ensure_index_visible(row);
        }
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
    fn key(&self, key: &KeyPress, caret_at_start: bool) -> bool {
        let took = match meaning(STEPS, key) {
            Some(Step::Up) if self.selected().is_some() || caret_at_start => self.up(),
            Some(Step::Down) => self.down(),
            Some(Step::Remove) => self.remove(),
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
/// the rows' while one is selected, and that takes them before the field does. Mounted while
/// there are rows.
#[derive(Clone)]
pub struct RemoteImageKeys {
    pub text: TextEditingController,
    pub remote: RemoteImages,
    pub child: AnyWidget,
}

impl PartialEq for RemoteImageKeys {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && Rc::ptr_eq(&self.remote.0, &other.remote.0)
            && self.child == other.child
    }
}

impl_widget!(stateless eq RemoteImageKeys);

impl StatelessWidget for RemoteImageKeys {
    fn build(&self, _cx: &mut Cx<'_>) -> AnyWidget {
        let remote = self.remote.clone();
        EditingKeys::new(
            move |text, key, _| {
                let selection = text.selection();
                // a mouse selection is the field's
                if !selection.is_collapsed() {
                    remote.deselect();
                    return false;
                }
                remote.key(key, selection.extent_offset == 0)
            },
            self.child.clone(),
        )
        .controller(self.text.clone())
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
        let (remote, max_rows) = (self.remote.clone(), self.max_rows.max(1));
        let height = i32::try_from(max_rows).map_or(UNBOUNDED, |rows| rows.min(UNBOUNDED));
        ListenableBuilder::new(remote.0.clone(), move |cx, _| {
            let (len, selected) = (remote.len(), remote.selected());
            if len == 0 {
                return SizedBox::fixed(0, 0).into();
            }
            let label = Tokens::of(cx).info();
            let rows = ListView::builder(len, move |index| {
                let style = if selected == Some(index) {
                    label.clone().merge(&Style::new().attrs(Attrs::REVERSE))
                } else {
                    label.clone()
                };
                Text::line(local_image_label_text(index + 1))
                    .style(style)
                    .into()
            })
            .item_extent(1)
            .shrink_wrap(true)
            .controller(remote.1.clone());
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(ConstrainedBox::new(
                    BoxConstraints::new(0, UNBOUNDED, 0, height),
                    rows,
                ))
                .child(SizedBox::fixed(0, 1))
                .into()
        })
        .into()
    }
}

// -------------------------------------------------------------------------- thumbnails --

/// One local attachment as the strip shows it: its placeholder and its file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Thumb {
    pub label: String,
    pub path: PathBuf,
}

const TILE_WIDTH: usize = 6;
const TILE_HEIGHT: i32 = 3;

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

/// The strip of the local attachments' thumbnails, in the order their placeholders are in the
/// draft (the draft's to give), 6 x 3 cells each; what does not fit is `+N`. Drawn only on a
/// terminal that shows images; a file that can't be read is the image's own error in its tile.
#[derive(Clone, PartialEq, Eq)]
pub struct AttachmentThumbnails {
    pub images: Vec<Thumb>,
}

impl_widget!(stateless eq AttachmentThumbnails);

impl StatelessWidget for AttachmentThumbnails {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let graphics =
            GraphicsScope::of(cx).is_some_and(|caps| caps.protocol != GraphicsProtocol::None);
        if !graphics || self.images.is_empty() {
            return SizedBox::fixed(0, 0).into();
        }
        let images = self.images.clone();
        let dim = Tokens::of(cx).dim();
        LayoutBuilder::new(move |_, constraints| {
            let width = usize::try_from(constraints.max_width).unwrap_or(0);
            let (visible, hidden) = visible_thumbnails(width, images.len());
            let badge = Text::line(format!("+{hidden}")).style(dim.clone());
            let strip: AnyWidget = if visible > 0 {
                let mut row = Row::new().cross_axis_alignment(CrossAxisAlignment::Start);
                for (index, thumb) in images.iter().take(visible).enumerate() {
                    if index > 0 {
                        row = row.child(SizedBox::fixed(1, 0));
                    }
                    let tile = rtwk_rich::image::Image::file(thumb.path.clone())
                        .width(TILE_WIDTH as i32)
                        .height(TILE_HEIGHT);
                    row = row.child(SizedBox::fixed(TILE_WIDTH as i32, TILE_HEIGHT).child(tile));
                }
                if hidden > 0 {
                    row = row.child(SizedBox::fixed(1, 0)).child(badge);
                }
                row.into()
            } else if hidden > 0 && width >= 2 + hidden.ilog10() as usize {
                badge.into()
            } else {
                return SizedBox::fixed(0, 0).into();
            };
            // a blank row between the strip and the draft
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(strip)
                .child(SizedBox::fixed(0, 1))
                .into()
        })
        .into()
    }
}
