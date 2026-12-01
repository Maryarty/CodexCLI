//! The shortcut overlay: three columns of bindings (the list page) or the
//! keyboard diagram (the keyboard page). Oracle: `bottom_pane/shortcut_overlay.rs`
//! (`lines`, `guide_lines`, `ShortcutGuideKeys`, `ShortcutView`) and
//! `shortcut_overlay/keyboard.rs`.

use std::collections::HashSet;
use std::rc::Rc;

use rtwk::LayoutBuilder;
use rtwk::focus::Focus;
use rtwk::layout::{
    Axis, Border, BorderType, BoxWidget, Column, CrossAxisAlignment, Divider, EdgeInsets, Expanded,
    Flexible, Grid, GridPlacement, GridTrack, MainAxisSize, Row, SizedBox,
};
use rtwk::overlay::Dialog;
use rtwk::provider::Provider;
use rtwk::scroll::{NeverScrollableScrollPhysics, SingleChildScrollView};
use rtwk::style::{Span, Style};
use rtwk::text::segmenter_of;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx};
use rtwk_core::style::ColorMode;

use codex_tui_core::keymap::actions::{
    CHAT_TOGGLE_VOICE, COMPOSER_QUEUE, EDITOR_INSERT_NEWLINE, GLOBAL_OPEN_AGENTS,
};
use codex_tui_core::keymap::fixed::{self, CYCLE_COLLABORATION_MODE, PASTE_IMAGE};
use codex_tui_core::keymap::{Binding, Keymap, Stroke};

use super::Panel;
use super::dialog::{Msg, SmallDialogState};
use super::strings::{Keys, Strings};
use crate::app::theme::effort::{Colors, blend, is_light};
use crate::app::theme::{Rgb, Tokens, bold, color, fg, readable_on};
use crate::keymap::guide::{
    CapKey, base_cap_key, esc_stroke, plain_char_stroke, wsl_paste_stroke,
};
use crate::keymap::{
    bind_fixed, binding_label, label, newline_binding, stroke_for, stroke_label,
};
use crate::widgets::measure::Measure;

pub use crate::keymap::guide::ShortcutGuideKeys;

/// Inner width of the compact tenkeyless keyboard (`shortcut_overlay/keyboard.rs`).
const NAV_START: i32 = 52;
const INNER_WIDTH: i32 = NAV_START + 16;
/// Minimum inner width (after the 2-cell footer indent) for the keyboard diagram.
pub const KEYBOARD_WIDTH: i32 = INNER_WIDTH + 4;
const ROOMY_WIDTH: i32 = 92;
const ROOMY_INNER_WIDTH: i32 = ROOMY_WIDTH - 4;
const ROOMY_NAV_START: i32 = 69;
/// Rows of the keyboard box: top rail + F-row + blank + divider + 5*(key row + blank) + bottom rail.
const KEYBOARD_BOX_ROWS: i32 = 15;

/// Whether a panel of inner width `width` can draw the base keyboard diagram.
pub const fn keyboard_fits_width(width: i32) -> bool {
    width >= KEYBOARD_WIDTH
}

/// The two pages of the shortcut overlay (`bottom_pane/shortcut_overlay.rs`: `ShortcutView`):
/// the list of bindings and the keyboard diagram. Drawn state: the view key swaps them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShortcutView {
    #[default]
    List,
    Keyboard,
}

impl ShortcutView {
    pub fn other(self) -> Self {
        match self {
            ShortcutView::List => ShortcutView::Keyboard,
            ShortcutView::Keyboard => ShortcutView::List,
        }
    }
}

/// The dialog of the page `view`: Tab swaps the pages, `?` and Esc close.
pub(super) fn build(view: ShortcutView, s: &Strings, cx: &mut Cx<'_, SmallDialogState>) -> Focus {
    let tokens = Tokens::of(cx);
    let (title, rows) = match view {
        ShortcutView::List => (s.shortcuts_list_title, list_rows(s, &tokens)),
        ShortcutView::Keyboard => (s.shortcuts_keyboard_title, keyboard_rows(s, &tokens)),
    };
    let mut column = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(Text::new(String::new()));
    for row in rows {
        column = column.child(row);
    }
    let column = column
        .child(Text::line(s.keymap_customize).style(tokens.dim()))
        .child(Text::new(String::new()))
        .child(Text::line(s.shortcuts_close).style(tokens.dim()));
    let focus =
        Focus::new(Dialog::new(column).title(title).max_width(None)).can_request_focus(false);
    let focus = bind_fixed(focus, fixed::DISMISS, cx.send(Msg::Close));
    bind_fixed(
        bind_fixed(focus, fixed::OPEN_SHORTCUTS, cx.send(Msg::Close)),
        fixed::TAB,
        cx.send(Msg::Toggle),
    )
}

/// Palette of the keyboard diagram (`shortcut_overlay/keyboard.rs`: `keyboard_styles`).
#[derive(Clone)]
struct KeyboardStyles {
    panel: Style,
    frame: Style,
    cap: Style,
    bound: Style,
}

fn rgb_u32(c: Rgb) -> u32 {
    u32::from_be_bytes([0, c.0, c.1, c.2])
}

fn keyboard_styles<S>(cx: &mut Cx<'_, S>, tokens: &Tokens) -> KeyboardStyles {
    let fallback = KeyboardStyles {
        panel: Style::new(),
        frame: Style::new(),
        cap: Style::new(),
        bound: tokens.selected(),
    };
    let colors = Colors::of(cx);
    let (Some(background), Some(foreground)) = (colors.bg, colors.fg) else {
        return fallback;
    };
    let mode = Provider::<ColorMode>::maybe_of(cx, true)
        .as_deref()
        .copied()
        .unwrap_or(ColorMode::TrueColor);
    let (panel_rgb, cap_rgb, bound_rgb) = match mode {
        ColorMode::Ansi256 => {
            let (panel, alternate, cap, bound) = if is_light(background) {
                (
                    (228, 228, 228),
                    (218, 218, 218),
                    (198, 198, 198),
                    (175, 215, 255),
                )
            } else {
                ((48, 48, 48), (58, 58, 58), (78, 78, 78), (0, 95, 135))
            };
            let panel = if panel == background { alternate } else { panel };
            (panel, cap, bound)
        }
        ColorMode::TrueColor => {
            let panel = blend(foreground, background, 0.07);
            let cap = blend(foreground, background, 0.22);
            let bound = blend((35, 100, 140), panel, 0.63);
            (panel, cap, bound)
        }
        _ => return fallback,
    };
    let panel_fill = color(panel_rgb);
    let cap_fill = color(cap_rgb);
    let bound_fill = color(bound_rgb);
    let panel = Style::new().bg(panel_fill);
    let border_fg = readable_on(
        color(blend(foreground, background, 0.60)),
        Some(rgb_u32(panel_rgb)),
    );
    let frame = fg(border_fg).bg(panel_fill);
    let cap_fg = readable_on(color(foreground), Some(rgb_u32(cap_rgb)));
    let cap = fg(cap_fg).bg(cap_fill);
    let bound = if bound_rgb == panel_rgb || bound_rgb == cap_rgb {
        tokens.selected()
    } else {
        let bound_fg = readable_on(color((190, 228, 255)), Some(rgb_u32(bound_rgb)));
        bold(bound_fg).bg(bound_fill)
    };
    KeyboardStyles {
        panel,
        frame,
        cap,
        bound,
    }
}

/// The overlay as the oracle's bottom pane draws it (`lines`, `guide_lines`, `render`):
/// the bold title (with view switch hint), the groups or base keyboard diagram, and
/// `/keymap customize`, two cells in. Given less room than it has rows it keeps
/// `/keymap customize` and says `… resize to see all` over it.
pub(super) fn panel<S: 'static>(
    cx: &mut Cx<'_, S>,
    s: &'static Strings,
    tokens: &Tokens,
    sections: Vec<Resolved>,
    state: Panel,
    guide_keys: ShortcutGuideKeys,
    flexible: bool,
) -> AnyWidget {
    let view = state.view;
    let leave_room = state.leave_room;
    let tokens = tokens.clone();
    let styles = keyboard_styles(cx, &tokens);
    let inner = LayoutBuilder::new(move |cx, constraints| {
        let seg = segmenter_of(cx);
        let width = constraints.max_width;
        let room = constraints.max_height;
        if room <= 0 {
            return SizedBox::fixed(0, 0).into();
        }
        // `/keymap` in the accent, the rest dim.
        let (command, rest) = s
            .keymap_customize
            .split_at(s.keymap_customize.find(' ').unwrap_or(0));
        let customize = Row::new()
            .child(Text::line(command).style(tokens.accent()))
            .child(Text::line(rest).style(tokens.dim()));

        if view == ShortcutView::Keyboard && keyboard_fits_width(width) {
            let mut actions = base_actions(&sections);
            let empty = actions.is_empty();
            let diagram = keyboard_widget(s, &styles, &mut actions, width);
            let mut title_spans = vec![
                Span::styled(s.shortcuts_title, tokens.bold()),
                Span::new(s.shortcuts_base_gap),
                Span::styled(s.shortcuts_base, tokens.accent()),
            ];
            if !actions.is_empty() {
                title_spans.push(Span::styled(s.shortcuts_more_in_list, tokens.dim()));
            }
            if let Some(key) = guide_keys.view_label(s.shortcuts_tab_key) {
                title_spans.push(Span::styled(
                    format!("{}{key}{}", s.shortcuts_view_separator, s.shortcuts_view_list),
                    tokens.dim(),
                ));
            }
            // Title (1) + keyboard box (15) + optional empty notice + customize (1)
            let needed = 1 + KEYBOARD_BOX_ROWS + i32::from(empty) + 1;
            if needed <= room {
                let mut col = Column::new()
                    .main_axis_size(MainAxisSize::Min)
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .child(Text::rich(title_spans))
                    .child(diagram);
                if empty {
                    col = col.child(Text::line(s.shortcuts_no_layer).style(tokens.dim()));
                }
                return col.child(customize).into();
            }
        }

        // List view (or fallback when the keyboard does not fit width/height).
        let list_room = if leave_room {
            (room - OWNED_TRANSCRIPT_RESERVE).max(0)
        } else {
            room
        };
        if list_room <= 0 {
            return SizedBox::fixed(0, 0).into();
        }
        let mut heading_spans = vec![Span::styled(s.shortcuts_title, tokens.bold())];
        match view {
            ShortcutView::List if keyboard_fits_width(width) => {
                if let Some(key) = guide_keys.view_label(s.shortcuts_tab_key) {
                    heading_spans.push(Span::styled(
                        format!(
                            "{}{key}{}",
                            s.shortcuts_view_separator, s.shortcuts_view_keyboard
                        ),
                        tokens.dim(),
                    ));
                }
            }
            ShortcutView::Keyboard => {
                heading_spans.push(Span::styled(s.shortcuts_keyboard_unavailable, tokens.dim()));
                if let Some(key) = guide_keys.view_label(s.shortcuts_tab_key) {
                    heading_spans.push(Span::styled(
                        format!("{}{key}{}", s.shortcuts_view_separator, s.shortcuts_view_list),
                        tokens.dim(),
                    ));
                }
            }
            ShortcutView::List => {}
        }
        let (groups, group_rows) = groups(seg, &tokens, &sections, width);
        // the title, a blank, the groups, a blank
        let body_rows = 3 + group_rows;
        let body = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(Text::rich(heading_spans))
            .child(Text::new(String::new()))
            .child(groups)
            .child(Text::new(String::new()));
        if list_room > body_rows {
            return Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .child(body)
                .child(customize)
                .into();
        }
        let mut clipped = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .child(Flexible::new(
                1,
                SingleChildScrollView::new(body)
                    .physics(Rc::new(NeverScrollableScrollPhysics))
                    .can_request_focus(false),
            ));
        if list_room >= 2 {
            clipped = clipped.child(Text::line(s.shortcuts_resize).style(tokens.dim()));
        }
        let clipped = clipped.child(customize);
        if leave_room {
            SizedBox::new(None, Some(list_room), Some(clipped.into())).into()
        } else {
            clipped.into()
        }
    });
    let row = Row::new()
        .child(SizedBox::new(Some(2), None, None))
        .child(Expanded::new(1, inner));
    if flexible {
        Flexible::new(OUTWEIGHS_THE_GAP, row).into()
    } else {
        row.into()
    }
}

/// The panel's flex against the reader's gap (flex 1) in the bottom pane's
/// column: the panel takes the rows it needs and the gap keeps its one from
/// a free height of nine rows on.
const OUTWEIGHS_THE_GAP: i32 = 8;

/// Rows reserved above the action list inside the owned fullscreen transcript so conversation
/// rows remain visible when a narrow stacked list would otherwise fill the pane.
const OWNED_TRANSCRIPT_RESERVE: i32 = 2;

/// A column of the overlay with its keys resolved: what the user's keymap and
/// the running turn make of the table's rows.
pub(super) struct Resolved {
    heading: &'static str,
    rows: Vec<ResolvedRow>,
}

struct ResolvedRow {
    label: String,
    action: &'static str,
    strokes: Vec<Stroke>,
}

/// All unmodified base keys bound in the resolved shortcut sections.
fn base_actions(sections: &[Resolved]) -> HashSet<CapKey> {
    sections
        .iter()
        .flat_map(|section| &section.rows)
        .flat_map(|row| row.strokes.iter().copied())
        .filter_map(base_cap_key)
        .collect()
}

/// The key the new-line row names (`footer_insert_newline_key`).
fn newline_label(keymap: &Keymap, enhanced: bool) -> Option<(String, Stroke)> {
    let bindings = keymap.bindings(EDITOR_INSERT_NEWLINE);
    let binding = newline_binding(&bindings, enhanced)?;
    let stroke = match binding {
        Binding::Single(s) | Binding::Chord { prefix: s, .. } => *s,
    };
    Some((binding_label(binding), stroke))
}

fn first_stroke(keymap: &Keymap, id: codex_tui_core::keymap::ActionId) -> Option<Stroke> {
    let binding = keymap.bindings(id).into_iter().next()?;
    Some(match binding {
        Binding::Single(s) | Binding::Chord { prefix: s, .. } => s,
    })
}

/// The columns of `bindings` (`shortcut_overlay.rs`): a row whose action is
/// unbound is left out, `Send message` and `Quit` turn into `Queue message`
/// and `Interrupt` while a turn runs.
pub(super) fn resolve(s: &Strings, keymap: &Keymap, state: Panel) -> Vec<Resolved> {
    let Panel {
        running,
        agents,
        queue,
        esc_primed,
        enhanced,
        modes,
        voice,
        is_wsl,
        overrides,
        ..
    } = state;
    let spell = |stroke: &Stroke| stroke_label(stroke);
    s.shortcut_sections
        .iter()
        .map(|section| {
            let rows = section
                .rows
                .iter()
                .filter_map(|entry| {
                    let (keys, strokes) = match entry.keys {
                        Keys::Plain(text) => {
                            let strokes = text
                                .chars()
                                .next()
                                .map(plain_char_stroke)
                                .into_iter()
                                .collect();
                            (text.to_string(), strokes)
                        }
                        // `repeat_label`: the primed backtrack takes one more press, not two
                        Keys::Repeated(text) => {
                            let shown = if esc_primed {
                                text.to_string()
                            } else {
                                format!("{text} {text}")
                            };
                            (shown, vec![esc_stroke()])
                        }
                        // `Change mode` is a row while the collaboration modes are on
                        Keys::Fixed(id) if id == CYCLE_COLLABORATION_MODE && !modes => return None,
                        Keys::Fixed(id) if id == PASTE_IMAGE && is_wsl => {
                            let stroke = wsl_paste_stroke();
                            (spell(&stroke), vec![stroke])
                        }
                        Keys::Fixed(id) => {
                            let stroke = stroke_for(id)?;
                            (spell(&stroke), vec![stroke])
                        }
                        Keys::FixedPair(a, b) => {
                            let sa = stroke_for(a)?;
                            let sb = stroke_for(b)?;
                            (
                                format!("{}{}{}", spell(&sa), s.shortcut_either, spell(&sb)),
                                vec![sa, sb],
                            )
                        }
                        Keys::Bound(id) => {
                            if let Some((_, stroke)) =
                                overrides.iter().find(|(oid, _)| *oid == id)
                            {
                                (spell(stroke), vec![*stroke])
                            } else if agents && id == GLOBAL_OPEN_AGENTS {
                                let stroke = stroke_for(fixed::OPEN_AGENTS_FROM_LEFT)?;
                                (spell(&stroke), vec![stroke])
                            } else if id == EDITOR_INSERT_NEWLINE {
                                let (shown, stroke) = newline_label(keymap, enhanced)?;
                                (shown, vec![stroke])
                            } else if id == CHAT_TOGGLE_VOICE && !voice {
                                return None;
                            } else {
                                let shown = label(keymap, id)?;
                                let strokes = first_stroke(keymap, id).into_iter().collect();
                                (shown, strokes)
                            }
                        }
                    };
                    // the send key queues while a turn runs or the session is not configured
                    let action = match (entry.running, running) {
                        (Some(queued), true) => queued,
                        (Some(queued), false)
                            if queue && entry.keys == Keys::Bound(COMPOSER_QUEUE) =>
                        {
                            queued
                        }
                        _ => entry.label,
                    };
                    Some(ResolvedRow {
                        label: keys,
                        action,
                        strokes,
                    })
                })
                .collect();
            Resolved {
                heading: section.heading,
                rows,
            }
        })
        .collect()
}

// ------------------------------------------------------------------ keyboard diagram --

#[derive(Clone, Copy)]
enum Geometry {
    Compact,
    Roomy,
}

impl Geometry {
    fn for_width(width: i32) -> Self {
        if width >= ROOMY_WIDTH {
            Self::Roomy
        } else {
            Self::Compact
        }
    }

    fn inner_width(self) -> i32 {
        match self {
            Self::Compact => INNER_WIDTH,
            Self::Roomy => ROOMY_INNER_WIDTH,
        }
    }

    fn nav_start(self, row_index: usize) -> i32 {
        match (self, row_index) {
            (Self::Roomy, 0) => 66,
            (Self::Compact, 4) => NAV_START + 5,
            (Self::Roomy, 4) => ROOMY_NAV_START + 6,
            (Self::Compact, _) => NAV_START,
            (Self::Roomy, _) => ROOMY_NAV_START,
        }
    }
}

#[derive(Clone, Copy)]
struct Cap<'a> {
    key: Option<CapKey>,
    label: &'a str,
    cells: i32,
    compact_width: i32,
}

impl<'a> Cap<'a> {
    const fn of(key: Option<CapKey>, label: &'a str, cells: i32, compact_width: i32) -> Self {
        Self {
            key,
            label,
            cells,
            compact_width,
        }
    }

    const fn auto(key: Option<CapKey>, label: &'a str, cells: i32) -> Self {
        Self::of(key, label, cells, cells + 2)
    }

    fn width(self, geometry: Geometry) -> i32 {
        match geometry {
            Geometry::Compact => self.compact_width,
            Geometry::Roomy => match self.key {
                Some(CapKey::Space) => 12,
                Some(CapKey::Fn(1..=4)) => self.cells + 2,
                Some(CapKey::Up | CapKey::Down | CapKey::Left | CapKey::Right) => 6,
                _ => self.cells + 3,
            },
        }
    }
}

fn key_cap(
    row: Row,
    col: &mut i32,
    cap: Cap<'_>,
    actions: &mut HashSet<CapKey>,
    styles: &KeyboardStyles,
    geometry: Geometry,
) -> Row {
    let is_bound = cap.key.is_some_and(|key| actions.remove(&key));
    let style = if is_bound {
        styles.bound.clone()
    } else {
        styles.cap.clone()
    };
    let width = cap.width(geometry);
    let face_width = width - 1;
    let lead = (face_width - cap.cells).max(0) / 2;
    let mut face = Row::new();
    if lead > 0 {
        face = face.child(SizedBox::new(Some(lead), Some(1), None));
    }
    face = face.child(Text::line(cap.label.to_owned()).style(style.clone()));
    let box_widget = BoxWidget::new()
        .style(style)
        .child(SizedBox::new(Some(face_width), Some(1), Some(face.into())));
    *col += width;
    row.child(box_widget)
        .child(SizedBox::new(Some(1), Some(1), None))
}

fn keyboard_row(
    index: usize,
    s: &Strings,
    styles: &KeyboardStyles,
    actions: &mut HashSet<CapKey>,
    geometry: Geometry,
) -> AnyWidget {
    let c = &s.keyboard_caps;
    let mut row = Row::new();
    let mut col = 0;

    if index == 0 {
        row = key_cap(
            row,
            &mut col,
            Cap::auto(Some(CapKey::Esc), c.esc, 3),
            actions,
            styles,
            geometry,
        );
        for (first, gap) in [(1usize, 3i32), (5, 2), (9, 1)] {
            if matches!(geometry, Geometry::Compact) {
                row = row.child(SizedBox::new(Some(gap), Some(1), None));
                col += gap;
            }
            for number in first..first + 4 {
                let legend = c.fn_keys[number - 1];
                let cells = if number >= 10 { 3 } else { 2 };
                row = key_cap(
                    row,
                    &mut col,
                    Cap::of(Some(CapKey::Fn(number as u8)), legend, cells, cells + 1),
                    actions,
                    styles,
                    geometry,
                );
            }
        }
    }

    let (left, letters, right): (&[Cap<'_>], &str, &[Cap<'_>]) = match index {
        0 => (&[], "", &[]),
        1 => (
            &[],
            "`1234567890-=",
            &[Cap::of(Some(CapKey::Backspace), c.bksp, 4, 9)],
        ),
        2 => (
            &[Cap::of(Some(CapKey::Tab), c.tab, 3, 6)],
            "qwertyuiop[]\\",
            &[],
        ),
        3 => (
            &[Cap::of(None, c.caps, 4, 7)],
            "asdfghjkl;'",
            &[Cap::of(Some(CapKey::Enter), c.enter, 5, 8)],
        ),
        4 => (
            &[Cap::of(None, c.shift, 5, 8)],
            "zxcvbnm,./",
            &[Cap::of(None, c.shift, 5, 10)],
        ),
        _ => (
            &[
                Cap::of(None, c.ctrl, 4, 5),
                Cap::of(None, c.super_key, 5, 6),
                Cap::auto(None, c.alt, 3),
                Cap::of(Some(CapKey::Space), c.space, 5, 11),
                Cap::auto(None, c.alt, 3),
                Cap::of(None, c.super_key, 5, 6),
                Cap::of(None, c.menu, 4, 5),
                Cap::of(None, c.ctrl, 4, 5),
            ],
            "",
            &[],
        ),
    };

    for &cap in left {
        row = key_cap(row, &mut col, cap, actions, styles, geometry);
    }
    for letter in letters.chars() {
        let mut buf = [0u8; 4];
        let legend = letter.to_ascii_uppercase().encode_utf8(&mut buf);
        let width = if letter == '\\' { 6 } else { 3 };
        row = key_cap(
            row,
            &mut col,
            Cap::of(Some(CapKey::Char(letter)), legend, 1, width),
            actions,
            styles,
            geometry,
        );
    }
    for &cap in right {
        row = key_cap(row, &mut col, cap, actions, styles, geometry);
    }

    let nav: &[Cap<'_>] = match index {
        0 => &[
            Cap::of(None, c.prt_sc, 5, 6),
            Cap::of(None, c.scr_lk, 5, 6),
            Cap::of(None, c.pau, 3, 4),
        ],
        1 => &[
            Cap::auto(Some(CapKey::Insert), c.ins, 3),
            Cap::auto(Some(CapKey::Home), c.home, 4),
            Cap::auto(Some(CapKey::PageUp), c.pgu, 3),
        ],
        2 => &[
            Cap::auto(Some(CapKey::Delete), c.del, 3),
            Cap::of(Some(CapKey::End), c.end, 3, 6),
            Cap::auto(Some(CapKey::PageDown), c.pgd, 3),
        ],
        4 => &[Cap::of(Some(CapKey::Up), c.up, 1, 6)],
        5 => &[
            Cap::of(Some(CapKey::Left), c.left, 1, 5),
            Cap::of(Some(CapKey::Down), c.down, 1, 6),
            Cap::of(Some(CapKey::Right), c.right, 1, 5),
        ],
        _ => &[],
    };

    if !nav.is_empty() {
        let gap = (geometry.nav_start(index) - col).max(0);
        if gap > 0 {
            row = row.child(SizedBox::new(Some(gap), Some(1), None));
            col += gap;
        }
        for &cap in nav {
            row = key_cap(row, &mut col, cap, actions, styles, geometry);
        }
    }

    SizedBox::new(Some(geometry.inner_width()), Some(1), Some(row.into())).into()
}

/// The framed tenkeyless keyboard diagram (`shortcut_overlay/keyboard.rs`: `lines`).
/// Leaves keys without a keycap in `actions` so the guide can show `More keys in list`.
fn keyboard_widget(
    s: &Strings,
    styles: &KeyboardStyles,
    actions: &mut HashSet<CapKey>,
    width: i32,
) -> AnyWidget {
    let geometry = Geometry::for_width(width);
    let inner_width = geometry.inner_width();
    let box_width = inner_width + 4;
    let blank = || SizedBox::new(Some(inner_width), Some(1), None);

    let top_content = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(keyboard_row(0, s, styles, actions, geometry))
        .child(blank());
    let top_box = BoxWidget::new()
        .style(styles.panel.clone())
        .border(Border {
            kind: Some(BorderType::Single),
            top: Some(styles.frame.clone()),
            left: Some(styles.frame.clone()),
            right: Some(styles.frame.clone()),
            bottom: None,
            merge: false,
        })
        .padding(EdgeInsets::only(1, 0, 1, 0))
        .child(top_content);

    let divider = SizedBox::new(
        Some(box_width),
        Some(1),
        Some(
            Row::new()
                .child(Text::line(s.keyboard_tee_left).style(styles.frame.clone()))
                .child(Expanded::new(
                    1,
                    Divider::new()
                        .kind(BorderType::Single)
                        .style(styles.frame.clone())
                        .merge(false),
                ))
                .child(Text::line(s.keyboard_tee_right).style(styles.frame.clone()))
                .into(),
        ),
    );

    let mut bottom_content = Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start);
    for index in 1..6 {
        bottom_content = bottom_content
            .child(keyboard_row(index, s, styles, actions, geometry))
            .child(blank());
    }
    let bottom_box = BoxWidget::new()
        .style(styles.panel.clone())
        .border(Border {
            kind: Some(BorderType::Single),
            top: None,
            left: Some(styles.frame.clone()),
            right: Some(styles.frame.clone()),
            bottom: Some(styles.frame.clone()),
            merge: false,
        })
        .padding(EdgeInsets::only(1, 0, 1, 0))
        .child(bottom_content);

    Column::new()
        .main_axis_size(MainAxisSize::Min)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .child(top_box)
        .child(divider)
        .child(bottom_box)
        .into()
}

// ------------------------------------------------------------------ list columns --

/// Cells between the columns (`shortcut_help.rs`, `COLUMN_GAP`).
const COLUMN_GAP: i32 = 4;

/// The groups in as many columns as `room` holds (`group_lines`): three; the
/// first and the other two stacked; or all stacked.
fn groups(seg: Measure, tokens: &Tokens, sections: &[Resolved], room: i32) -> (AnyWidget, i32) {
    let cells = |text: &str| seg.width(text) as i32;
    let widths: Vec<i32> = sections
        .iter()
        .map(|group| {
            let keys = group
                .rows
                .iter()
                .map(|row| cells(&row.label))
                .max()
                .unwrap_or(0);
            let rows = group.rows.iter().map(|row| keys + 2 + cells(row.action));
            rows.chain([cells(group.heading)]).max().unwrap_or(0)
        })
        .collect();
    let section = |index: usize| -> AnyWidget {
        let group = &sections[index];
        let mut grid = Grid::new()
            .columns([GridTrack::content(), GridTrack::content()])
            .column_gap(2)
            .child(GridPlacement::new(Text::line(group.heading).style(tokens.bold())).span(1, 2));
        for row in &group.rows {
            grid = grid
                .child(Text::line(row.label.clone()).style(tokens.accent()))
                .child(Text::line(row.action));
        }
        grid.into()
    };
    let stack = |indexes: &[usize]| -> AnyWidget {
        let mut column = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start);
        for (at, index) in indexes.iter().enumerate() {
            if at > 0 {
                column = column.child(Text::new(String::new()));
            }
            column = column.child(section(*index));
        }
        column.into()
    };
    let side = |columns: Vec<AnyWidget>| -> AnyWidget {
        let mut row = Row::new().cross_axis_alignment(CrossAxisAlignment::Start);
        for (at, column) in columns.into_iter().enumerate() {
            if at > 0 {
                row = row.child(SizedBox::new(Some(COLUMN_GAP), None, None));
            }
            row = row.child(column);
        }
        row.into()
    };
    // a section is its heading and its rows; stacked ones have a blank between
    let heights: Vec<i32> = sections
        .iter()
        .map(|group| 1 + group.rows.len() as i32)
        .collect();
    if widths.iter().sum::<i32>() + COLUMN_GAP * 2 <= room {
        let rows = heights.iter().copied().max().unwrap_or(0);
        (side(vec![stack(&[0]), stack(&[1]), stack(&[2])]), rows)
    } else if widths[0] + COLUMN_GAP + widths[1].max(widths[2]) <= room {
        let rows = heights[0].max(heights[1] + 1 + heights[2]);
        (side(vec![stack(&[0]), stack(&[1, 2])]), rows)
    } else {
        // Narrower than the widest row the oracle wraps by word (`word_wrap_lines`);
        // here the rows are clipped at the right edge (a horizontal view that does
        // not scroll), one row each.
        let rows = heights.iter().sum::<i32>() + 2;
        let clipped = SingleChildScrollView::new(stack(&[0, 1, 2]))
            .scroll_direction(Axis::Horizontal)
            .physics(Rc::new(NeverScrollableScrollPhysics))
            .can_request_focus(false);
        (clipped.into(), rows)
    }
}

/// The headings and the rows of the three columns, the keys in bold: a
/// `Grid` of a key track and a label track per group, rtwk sizes the tracks
/// to their content; a group is two cells (the gap) from the next.
fn list_rows(s: &Strings, tokens: &Tokens) -> Vec<AnyWidget> {
    let groups = &s.shortcut_groups;
    let mut tracks = Vec::new();
    for index in 0..groups.len() {
        tracks.extend([GridTrack::content(), GridTrack::content()]);
        if index + 1 < groups.len() {
            tracks.push(GridTrack::fixed(0));
        }
    }
    let mut grid = Grid::new().columns(tracks).column_gap(2);
    let between = |grid: Grid, index: usize| {
        if index + 1 < groups.len() {
            grid.child(SizedBox::fixed(0, 1))
        } else {
            grid
        }
    };
    for (index, group) in groups.iter().enumerate() {
        grid = grid
            .child(GridPlacement::new(Text::line(group.heading).style(tokens.bold())).span(1, 2));
        grid = between(grid, index);
    }
    let height = groups
        .iter()
        .map(|group| group.rows.len())
        .max()
        .unwrap_or(0);
    for row in 0..height {
        for (index, group) in groups.iter().enumerate() {
            grid = match group.rows.get(row) {
                Some((key, label)) => grid
                    .child(Text::line(*key).style(tokens.accent()))
                    .child(Text::line(*label)),
                None => grid
                    .child(SizedBox::fixed(0, 1))
                    .child(SizedBox::fixed(0, 1)),
            };
            grid = between(grid, index);
        }
    }
    vec![grid.into(), Text::new(String::new()).into()]
}

/// The keyboard diagram, as the oracle draws the base layout.
fn keyboard_rows(s: &Strings, tokens: &Tokens) -> Vec<AnyWidget> {
    let mut out: Vec<AnyWidget> = s
        .keyboard
        .iter()
        .map(|line| Text::line(*line).style(tokens.dim()).into())
        .collect();
    out.push(Text::new(String::new()).into());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtwk::prelude::ThemeData;
    use rtwk_core::unicode::TextSegmenter;

    fn sections() -> Vec<Resolved> {
        // the first group's label is `ｶﾞ`: 4 cells clustered, 5 in legacy, as wide as
        // the others' rows, so three columns need 4 + 4 + 4 + 2 gaps of 4 = 20
        let group = |label: &'static str| Resolved {
            heading: "h",
            rows: vec![ResolvedRow {
                label: "a".to_string(),
                action: label,
                strokes: Vec::new(),
            }],
        };
        vec![group("\u{ff76}\u{ff9e}"), group("x"), group("x")]
    }

    /// The rows the arrangement takes: the three columns are as tall as the tallest group,
    /// the first and the other two stacked are the second's and third's and a blank.
    fn rows(seg: TextSegmenter) -> i32 {
        let tokens = Tokens::new(Rc::new(ThemeData::DARK));
        groups(seg, &tokens, &sections(), 20).1
    }

    #[test]
    fn the_groups_are_arranged_by_the_terminals_count() {
        assert_eq!(rows(TextSegmenter::default()), 2);
        assert_eq!(rows(TextSegmenter::legacy()), 5);
    }
}
