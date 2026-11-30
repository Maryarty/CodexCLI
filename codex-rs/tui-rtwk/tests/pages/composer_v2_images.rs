// test root: pages
//! `composer_v2::images` mounted alone: the remote rows above a `TextArea` with their keys, and
//! the thumbnail strip. Spec: the oracle's `attachment_state` and `transcript_image::composer`
//! (`[Image #n]` rows, the selected one reversed, Up at the start selects the last, Down leaves
//! them, Delete removes; tiles of 6 x 3 cells with `+N` for what does not fit).
#![allow(clippy::expect_used, clippy::disallowed_methods)]

use rtwk::editing::{TextArea, TextEditingController};
use rtwk::graphics::GraphicsScope;
use rtwk::layout::{Column, CrossAxisAlignment, MainAxisSize};
use rtwk::style::Attrs;
use rtwk::text::Text;
use rtwk_core::graphics::{GraphicsCaps, GraphicsProtocol};
use rtwk_test::{Options, Tester};

use codex_tui_rtwk::pages::session::composer_v2::images::{
    AttachmentThumbnails, RemoteImageKeys, RemoteImages, RemoteImagesBar, Thumb, visible_thumbnails,
};

use crate::common::ms;

fn urls(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("https://x/{n}.png")).collect()
}

struct Rig {
    t: Tester,
    text: TextEditingController,
    remote: RemoteImages,
}

fn rig(rows: &[&str], max_rows: usize) -> Rig {
    let text = TextEditingController::default();
    let remote = RemoteImages::default();
    remote.set(urls(rows));
    let mut t = Tester::with(Options::new().size(30, 8));
    let area = TextArea::new()
        .controller(text.clone())
        .max_lines(2)
        .autofocus(true);
    let tree = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(RemoteImagesBar::new(remote.clone()).max_rows(max_rows))
        .child(RemoteImageKeys {
            text: text.clone(),
            remote: remote.clone(),
            child: area.into(),
        });
    t.pump_widget(tree);
    Rig { t, text, remote }
}

impl Rig {
    fn keys(&mut self, keys: &str) {
        self.t.press(keys);
        self.t.pump_for(ms(20));
    }
    fn rows(&self) -> Vec<String> {
        self.t
            .lines()
            .into_iter()
            .map(|row| row.trim_end().to_owned())
            .filter(|row| !row.is_empty())
            .collect()
    }
}

#[test]
fn the_rows_are_numbered_from_one_with_a_blank_row_under_them() {
    let r = rig(&["a", "b"], usize::MAX);
    let lines = r.t.lines();
    assert_eq!(lines[0].trim_end(), "[Image #1]");
    assert_eq!(lines[1].trim_end(), "[Image #2]");
    assert!(lines[2].trim().is_empty(), "{lines:?}");
}

#[test]
fn up_at_the_start_selects_the_last_row_reversed() {
    let mut r = rig(&["a", "b", "c"], usize::MAX);
    r.keys("up");
    assert_eq!(r.remote.selected(), Some(2));
    assert!(r.t.cell(0, 2).attrs.intersects(Attrs::REVERSE));
    assert!(!r.t.cell(0, 1).attrs.intersects(Attrs::REVERSE));
    r.keys("up");
    assert_eq!(r.remote.selected(), Some(1));
    // the first row is the top
    r.keys("up up");
    assert_eq!(r.remote.selected(), Some(0));
}

#[test]
fn up_in_the_text_is_the_fields_not_the_rows() {
    let mut r = rig(&["a"], usize::MAX);
    r.t.type_text("ab");
    r.keys("up");
    assert_eq!(r.remote.selected(), None);
}

#[test]
fn down_goes_through_the_rows_and_out_of_them() {
    let mut r = rig(&["a", "b"], usize::MAX);
    r.keys("up up");
    assert_eq!(r.remote.selected(), Some(0));
    r.keys("down");
    assert_eq!(r.remote.selected(), Some(1));
    r.keys("down");
    assert_eq!(r.remote.selected(), None);
}

#[test]
fn delete_removes_the_selected_row_and_keeps_the_text() {
    let mut r = rig(&["a", "b", "c"], usize::MAX);
    r.t.type_text("hi");
    r.keys("ctrl+a");
    r.keys("up up");
    assert_eq!(r.remote.selected(), Some(1));
    r.keys("delete");
    assert_eq!(r.remote.urls(), urls(&["a", "c"]));
    // the one that took its place is selected
    assert_eq!(r.remote.selected(), Some(1));
    assert_eq!(&*r.text.text(), "hi");
    r.keys("backspace");
    assert_eq!(r.remote.urls(), urls(&["a"]));
    assert_eq!(r.remote.selected(), Some(0));
    r.keys("delete");
    assert!(r.remote.is_empty());
    assert_eq!(r.remote.selected(), None);
    assert!(
        r.rows().iter().all(|row| !row.contains("Image")),
        "{:?}",
        r.rows()
    );
}

#[test]
fn any_other_key_ends_the_selection_and_is_the_fields() {
    let mut r = rig(&["a", "b"], usize::MAX);
    r.keys("up");
    assert_eq!(r.remote.selected(), Some(1));
    r.t.type_text("x");
    assert_eq!(r.remote.selected(), None);
    assert_eq!(&*r.text.text(), "x");
    assert!(!r.t.cell(0, 1).attrs.intersects(Attrs::REVERSE));
}

#[test]
fn the_rows_that_fit_end_at_the_selected_one() {
    let mut r = rig(&["a", "b", "c", "d"], 2);
    let rows = r.rows();
    assert_eq!(&rows[..2], ["[Image #1]", "[Image #2]"]);
    r.keys("up");
    assert_eq!(r.remote.selected(), Some(3));
    let rows = r.rows();
    assert_eq!(&rows[..2], ["[Image #3]", "[Image #4]"]);
}

#[test]
fn setting_or_taking_the_urls_ends_the_selection() {
    let remote = RemoteImages::default();
    remote.set(urls(&["a", "b"]));
    assert_eq!(remote.len(), 2);
    assert_eq!(remote.take(), urls(&["a", "b"]));
    assert!(remote.is_empty());
    assert!(remote.take().is_empty());
}

// ------------------------------------------------------------------------ thumbnails --

#[test]
fn tiles_that_fit_and_the_badge_for_the_rest() {
    // six cells and a blank between tiles; the badge needs its own room
    assert_eq!(visible_thumbnails(30, 3), (3, 0));
    assert_eq!(visible_thumbnails(30, 20), (3, 17));
    assert_eq!(visible_thumbnails(5, 2), (0, 2));
    assert_eq!(visible_thumbnails(6, 1), (1, 0));
    assert_eq!(visible_thumbnails(13, 2), (2, 0));
    assert_eq!(visible_thumbnails(13, 3), (1, 2));
}

/// Pictures of this process, in a directory of its own.
fn thumbs(count: usize) -> Vec<Thumb> {
    let dir = std::env::temp_dir().join(format!("codex-composer-v2-images-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    (1..=count)
        .map(|n| {
            let path = dir.join(format!("{n}.png"));
            image::RgbaImage::new(4, 4).save(&path).expect("png");
            Thumb {
                label: format!("[Image #{n}]"),
                path,
            }
        })
        .collect()
}

fn strip(graphics: GraphicsProtocol, count: usize) -> Tester {
    let mut t = Tester::with(Options::new().size(30, 8).graphics(graphics));
    let tree = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(AttachmentThumbnails {
            images: thumbs(count),
        })
        .child(Text::new("below"));
    let caps = GraphicsCaps {
        protocol: graphics,
        ..GraphicsCaps::default()
    };
    t.pump_widget(GraphicsScope::new(caps, tree));
    t.pump_for(ms(50));
    t
}

#[test]
fn a_terminal_without_images_has_no_strip() {
    let t = strip(GraphicsProtocol::None, 3);
    assert_eq!(t.lines()[0].trim_end(), "below");
}

#[test]
fn the_strip_is_three_rows_and_a_blank_one() {
    let t = strip(GraphicsProtocol::Kitty, 2);
    let lines = t.lines();
    assert_eq!(lines[4].trim_end(), "below", "{lines:?}");
}

#[test]
fn what_does_not_fit_is_a_badge() {
    let t = strip(GraphicsProtocol::Kitty, 20);
    assert!(t.lines()[0].contains("+17"), "{:?}", t.lines());
}
