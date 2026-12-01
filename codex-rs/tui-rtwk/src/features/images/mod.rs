//! An artifact can use the host's validated snapshot while mounted. Native image placements
//! are layout only, outside all the text and selection surfaces of the transcript.

use rtwk::gestures::ExcludeSelection;
use rtwk::graphics::GraphicsScope;
use rtwk::layout::{Align, Alignment, BoxConstraints, ConstrainedBox};
use rtwk::provider::{Provider, select};
use rtwk::{AnyWidget, Cx, LayoutBuilder};
use rtwk_core::graphics::{GraphicsCaps, GraphicsProtocol};
use rtwk_rich::image::Image;

use codex_tui_core::app::effects::{ImagePreview, ImageSize, ImageSnapshot};
pub(crate) use codex_tui_core::features::images::Interest as ArtifactInterest;
use codex_tui_core::features::images::{Images, Readiness, Source, SourceKind};
use codex_tui_core::features::{Feature, FeatureStates};
use codex_tui_core::ids::ThreadId;
use codex_tui_core::threads::{Item, ItemKey};

use super::FeatureView;
use crate::pages::session::cells::text::Room;
use crate::pages::session::strings::Strings;
use crate::widgets::interest::Interest;

impl FeatureView for Images {
    fn note_words(note: &<Images as Feature>::Note, _: &Strings) -> String {
        note.absurd()
    }
}

pub(crate) fn source(thread: &ThreadId, key: &ItemKey, item: &Item) -> Option<Source> {
    let path = match item {
        Item::ImageView { path, .. } => path.as_str(),
        Item::Generated(image) if !image.failed => image.saved_path.as_deref()?,
        _ => return None,
    };
    (!path.is_empty()).then(|| Source {
        thread: thread.clone(),
        kind: SourceKind::Transcript(key.clone()),
        path: path.to_owned(),
    })
}

pub(crate) fn scope(source: Source, child: AnyWidget) -> AnyWidget {
    Provider::value(source)
        .update_should_notify(|old, new| old != new)
        .child(child)
        .into()
}

pub(crate) fn interest(
    source: Source,
    graphics: Option<GraphicsCaps>,
    preview: bool,
) -> ArtifactInterest {
    let preview = graphics
        .filter(|_| preview)
        .and_then(|caps| match caps.protocol {
            GraphicsProtocol::Kitty => Some(ImageSize {
                width: 384,
                height: 96,
            }),
            GraphicsProtocol::Sixel if caps.cell_pixel_width > 0 && caps.cell_pixel_height > 0 => {
                Some(ImageSize {
                    width: 160,
                    height: 80,
                })
            }
            _ => None,
        });
    ArtifactInterest { source, preview }
}

/// Whether the host has not answered yet for `interest`: a row of this artifact is not final.
pub(crate) fn pending(features: &FeatureStates, interest: &ArtifactInterest) -> bool {
    matches!(features.images.readiness(interest), Readiness::Pending)
}

/// What a cell of an artifact reads: its source (`scope`) as the cell wants it shown.
pub(crate) fn request<S>(cx: &mut Cx<'_, S>, preview: bool) -> Option<ArtifactInterest> {
    let source = Provider::<Source>::maybe_of(cx, true)?;
    Some(interest((*source).clone(), GraphicsScope::of(cx), preview))
}

pub(crate) fn snapshot<S>(cx: &mut Cx<'_, S>, read: &ArtifactInterest) -> Option<ImageSnapshot> {
    let read = read.clone();
    select::<FeatureStates, Option<ImageSnapshot>, _>(cx, move |features| {
        features.images.snapshot(&read).cloned()
    })
}

/// One visible draft attachment, read and watched through the same host snapshot door as the
/// artifacts: `child` is given its preview (none until the host has read the file) and wants it
/// read for as long as it is mounted.
pub(crate) fn attachment<S>(
    cx: &mut Cx<'_, S>,
    thread: ThreadId,
    sequence: u64,
    path: String,
    size: ImageSize,
    child: impl FnOnce(Option<ImagePreview>) -> AnyWidget,
) -> AnyWidget {
    let read = ArtifactInterest {
        source: Source {
            thread,
            kind: SourceKind::Attachment(sequence),
            path,
        },
        preview: Some(size),
    };
    let preview = snapshot(cx, &read).and_then(|snapshot| snapshot.preview);
    Interest::new(read, child(preview)).into()
}

/// `child`, for as long as it is mounted, wants the artifact read.
pub(crate) fn watch(read: Option<ArtifactInterest>, child: AnyWidget) -> AnyWidget {
    match read {
        Some(read) => Interest::new(read, child).into(),
        None => child,
    }
}

pub(crate) fn preview<S>(cx: &mut Cx<'_, S>, snapshot: ImagePreview) -> AnyWidget {
    // leave the two-column transcript inset and enough room to inspect the image
    let image = move |width: i32| {
        let columns = width.saturating_sub(2).min(48);
        if columns < 8 {
            return AnyWidget::default();
        }
        let image = ConstrainedBox::new(
            BoxConstraints::new(0, columns, 0, 6),
            Image::memory(snapshot.png.clone()),
        );
        ExcludeSelection::new(Align::new(Alignment::CENTER, image).height_factor(1)).into()
    };
    match Room::told(cx) {
        Some(width) => image(width),
        None => LayoutBuilder::new(move |_, room| image(room.max_width)).into(),
    }
}
