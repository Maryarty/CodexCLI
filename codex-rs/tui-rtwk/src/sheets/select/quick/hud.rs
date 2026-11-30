//! The shortcut menu of `/presets` (oracle `chatwidget/quick_dials.rs` `quick_dial_hud`, the
//! `ShortcutHud` of `bottom_pane/shortcut_hud.rs`): a block over the composer that lists the
//! saved presets in columns and the keys that work on them (`n` new, `s` from settings, `e` edit,
//! `d` delete, a digit recalls its preset or starts one, Esc closes). Whether it is open is the
//! page's drawn state (ADR-013), what it lists is the model's `Quick`, and a key that leads on says
//! a typed preset action. In Flutter this is a `Material` banner built by a `LayoutBuilder` into a
//! grid of `Expanded` columns over a `Wrap` of key hints.

use rtwk::focus::KeyPress;
use rtwk::layout::{BoxWidget, Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, Row, Wrap};
use rtwk::provider::select;
use rtwk::style::Span;
use rtwk::widgets::Text;
use rtwk::{AnyWidget, Cx, LayoutBuilder};

use codex_tui_core::keymap::fixed;
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::select::quick_dials::{
    Composer, Open, PickerMode, Quick, Settings, Target,
};

use super::strings;
use crate::app::theme::Tokens;
use crate::keymap::{first_of_each, fixed_names, taken};
use crate::widgets::hud::{self, column_count, grid};

/// The gap between two keys of the last row (`COMMAND_SEPARATOR`).
const COMMAND_GAP: i32 = 3;

/// What a press is for the menu while it is open (`handle_quick_dial_menu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `/presets` was run: the menu opens where presets can be used.
    Open,
    /// `n`: a new preset.
    New,
    /// `s`: a preset from the current settings.
    Settings,
    /// `e`: edit one.
    Edit,
    /// `d`: delete one.
    Delete,
    /// A digit: the slot's preset runs, or the slot gets one.
    Slot(u8),
    /// Esc: the menu closes.
    Close,
    /// Enter: nothing happens, the menu stays (the draft is not submitted behind it).
    Hold,
    /// Any other key closes the menu and goes on to the composer.
    Other,
}

impl Step {
    /// The keys of the open menu, by name (the oracle's fixed keys).
    fn table() -> Vec<(String, Step)> {
        let one = |id, step| fixed_names(id).into_iter().map(move |name| (name, step));
        let mut keys: Vec<(String, Step)> = one(fixed::DISMISS, Step::Close)
            .chain(one(fixed::ENTER, Step::Hold))
            .chain(one(fixed::QUICK_NEW, Step::New))
            .chain(one(fixed::QUICK_SETTINGS, Step::Settings))
            .chain(one(fixed::QUICK_EDIT, Step::Edit))
            .chain(one(fixed::QUICK_DELETE, Step::Delete))
            .collect();
        // the digit keys of `QUICK_SLOT` are the slots `0` to `9` in order
        keys.extend(
            fixed_names(fixed::QUICK_SLOT)
                .into_iter()
                .zip(0u8..)
                .map(|(name, slot)| (name, Step::Slot(slot))),
        );
        first_of_each(keys)
    }

    /// What `press` is for the open menu. Only a plain key leads on.
    pub fn of(press: &KeyPress) -> Step {
        taken(&Step::table())(press).unwrap_or(Step::Other)
    }

    /// Whether the menu took the key: it does not reach the composer.
    pub fn is_taken(self) -> bool {
        self != Step::Other
    }

    /// Whether the page the key opens starts from the composer's text.
    pub fn wants_composer(self) -> bool {
        matches!(self, Step::New | Step::Slot(_))
    }

    /// Whether the page the key opens starts from the current settings.
    pub fn wants_settings(self) -> bool {
        self == Step::Settings
    }
}

/// The verb a key says to the model: the page of the presets it opens. The composer's text and the
/// current settings are given when the key wants them (`wants_composer`, `wants_settings`). A digit
/// with a valid preset runs it (`recalled`) and says nothing here; one with a broken preset says
/// so (`Open::Recall`).
pub fn opening(
    key: Step,
    quick: &Quick,
    settings: Option<Settings>,
    composer: Option<Composer>,
) -> Option<Open> {
    let composer = composer.unwrap_or_default();
    let open = match key {
        Step::New => Open::Editor {
            target: Target::PickSlot,
            dial: None,
            composer,
        },
        Step::Settings => Open::Prefills(Box::new(settings?)),
        Step::Edit => Open::Picker(PickerMode::Edit),
        Step::Delete => Open::Picker(PickerMode::Clear),
        Step::Slot(slot) => match quick.get(slot) {
            None => Open::Editor {
                target: Target::Slot(slot),
                dial: None,
                composer,
            },
            Some(saved) if saved.dial.validate().is_err() => Open::Recall(slot),
            Some(_) => return None,
        },
        Step::Open | Step::Close | Step::Hold | Step::Other => return None,
    };
    Some(open)
}

/// The input of the preset a digit recalls, when it is a valid one (`recall_quick_dial`).
pub fn recalled(key: Step, quick: &Quick) -> Option<String> {
    let Step::Slot(slot) = key else {
        return None;
    };
    quick
        .get(slot)
        .filter(|saved| saved.dial.validate().is_ok())
        .map(|saved| saved.dial.input.clone())
}

/// The menu as a block over the composer (`ShortcutHud::render`): the menu surface with two cells
/// at the sides and a row above and below, the title, a blank row, the entries in columns, a
/// blank row and the keys.
pub fn view<S: 'static>(cx: &mut Cx<'_, S>) -> AnyWidget {
    let words = strings::of(cx);
    let tokens = Tokens::of(cx);
    let quick = select::<ScreenStates, Quick, _>(cx, |states| states.select.quick.clone());
    let (accent, dim, bold) = (tokens.accent(), tokens.dim(), tokens.bold());
    let item = |key: &str, label: &str| -> AnyWidget {
        hud::item(
            key.to_owned(),
            label.to_owned(),
            words.hud_separator,
            &accent,
            &dim,
        )
    };
    let entries: Vec<AnyWidget> = quick
        .saved()
        .iter()
        .map(|saved| item(&saved.slot.to_string(), &saved.dial.label_line()))
        .collect();
    let mut keys = Wrap::new().spacing(COMMAND_GAP).run_spacing(0);
    for (key, label) in words.hud_commands {
        keys = keys.child(
            Row::new()
                .main_axis_size(MainAxisSize::Min)
                .child(Text::rich(vec![
                    Span::styled(key, accent.clone()),
                    Span::styled(words.hud_separator, dim.clone()),
                    Span::new(label),
                ])),
        );
    }
    let empty = Text::line(words.hud_empty).style(dim.clone());
    let content = LayoutBuilder::new(move |_, constraints| {
        let columns = column_count(constraints.max_width, entries.len());
        let rows = Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .child(Text::line(words.hud_title).style(bold.clone()))
            .child(Text::new(String::new()));
        let rows = if entries.is_empty() {
            rows.child(empty.clone())
        } else {
            rows.child(grid(&entries, columns))
        };
        rows.child(Text::new(String::new()))
            .child(keys.clone())
            .into()
    });
    BoxWidget::new()
        .style(tokens.prompt_surface(cx, false))
        .padding(EdgeInsets::only(2, 1, 2, 1))
        .child(content)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::typed;

    #[test]
    fn a_plain_letter_or_digit_leads_on_and_the_rest_goes_to_the_composer() {
        assert_eq!(Step::of(&typed('n')), Step::New);
        assert_eq!(Step::of(&typed('7')), Step::Slot(7));
        assert_eq!(Step::of(&typed('x')), Step::Other);
        assert!(!Step::Other.is_taken());
        assert!(Step::Hold.is_taken());
    }
}
