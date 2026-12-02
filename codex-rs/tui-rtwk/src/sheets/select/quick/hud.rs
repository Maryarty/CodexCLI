//! The shortcut menu of `/presets` (oracle `chatwidget/quick_dials.rs` `quick_dial_hud`, the
//! `ShortcutHud` of `bottom_pane/shortcut_hud.rs`): a block over the composer that lists the
//! saved presets in columns and the keys that work on them (`n` new, `s` from settings, `e` edit,
//! `d` delete, a digit recalls its preset or starts one, Esc closes). Whether it is open is the
//! page's drawn state (ADR-013), what it lists is the model's `Quick`, and a key that leads on says
//! a typed preset action. In Flutter this is a `Material` banner built by a `LayoutBuilder` into a
//! grid of `Expanded` columns over a `Wrap` of key hints.

use rtwk::focus::{Focus, KeyBindings, KeyCombo, KeyPress};
use rtwk::layout::{BoxWidget, Column, CrossAxisAlignment, EdgeInsets, MainAxisSize, Wrap};
use rtwk::provider::select;
use rtwk::style::Span;
use rtwk::widgets::Text;
use rtwk::{
    AnyWidget, Cx, Handler, LayoutBuilder, Rebuild, State, StatefulWidget, StatelessWidget,
    impl_widget,
};

use codex_tui_core::keymap::{ActionId, Stroke, fixed};
use codex_tui_core::screens::ScreenStates;
use codex_tui_core::screens::select::quick_dials::{
    Composer, Open, PickerMode, Quick, Settings, Target,
};

use super::strings;
use crate::app::theme::Tokens;
use crate::keymap::{combo_of, fixed_presses, pressed_fixed, same_press};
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
    /// What `press` is for the open menu. Only a plain key leads on.
    pub fn of(press: &KeyPress) -> Step {
        if pressed_fixed(fixed::DISMISS, press) {
            return Step::Close;
        }
        if pressed_fixed(fixed::ENTER, press) {
            return Step::Hold;
        }
        let step = |id| pressed_fixed(id, press);
        if step(fixed::QUICK_NEW) {
            Step::New
        } else if step(fixed::QUICK_SETTINGS) {
            Step::Settings
        } else if step(fixed::QUICK_EDIT) {
            Step::Edit
        } else if step(fixed::QUICK_DELETE) {
            Step::Delete
        } else {
            // the digit keys of `QUICK_SLOT` are the slots `0` to `9` in order
            fixed_presses(fixed::QUICK_SLOT)
                .iter()
                .position(|digit| same_press(digit, press))
                .and_then(|slot| u8::try_from(slot).ok())
                .map_or(Step::Other, Step::Slot)
        }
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

/// The presets HUD over the composer (`ShortcutHud::render`): the menu surface with two cells at
/// the sides and a row above and below, the title, a blank row, the entries in columns, a blank
/// row and the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuickHud;

impl_widget!(stateless eq QuickHud);

impl QuickHud {
    /// Wraps `child` in the presets HUD's declarative key layer: bound keys (`Esc`, `Enter`,
    /// `n`, `s`, `e`, `d`, `0`–`9`) are consumed by `KeyBindings` (dropping key repeats so held
    /// keys never bubble to the composer), and any other key notifies `Step::Other` via a passing
    /// `Focus::on_key` so it continues up to the composer.
    pub fn key_layer<S>(
        cx: &Cx<'_, S>,
        map: impl Fn(Step) -> S::Msg + 'static,
        child: impl Into<AnyWidget>,
    ) -> AnyWidget
    where
        S: State,
    {
        QuickHudKeys {
            on_step: cx.map(map),
            child: child.into(),
        }
        .into()
    }
}

#[derive(Clone, PartialEq)]
struct QuickHudKeys {
    on_step: Handler<Step>,
    child: AnyWidget,
}

#[derive(Default)]
struct QuickHudKeysState;

impl StatefulWidget for QuickHudKeys {
    type State = QuickHudKeysState;

    fn create_state(&self) -> QuickHudKeysState {
        QuickHudKeysState
    }
}

impl_widget!(stateful eq QuickHudKeys);

impl State for QuickHudKeysState {
    type Widget = QuickHudKeys;
    type Msg = Step;

    fn update(&mut self, step: Step, w: &QuickHudKeys, cx: &mut Cx<'_, Self>) -> Rebuild {
        if cx.key_repeat().is_repeat() {
            return Rebuild::No;
        }
        cx.emit(&w.on_step, step);
        Rebuild::No
    }

    fn build(&self, w: &QuickHudKeys, cx: &mut Cx<'_, Self>) -> AnyWidget {
        let mut combos = Vec::new();
        for (id, step) in [
            (fixed::DISMISS, Step::Close),
            (fixed::ENTER, Step::Hold),
            (fixed::QUICK_NEW, Step::New),
            (fixed::QUICK_SETTINGS, Step::Settings),
            (fixed::QUICK_EDIT, Step::Edit),
            (fixed::QUICK_DELETE, Step::Delete),
        ] {
            let handler = cx.send(step);
            for combo in fixed_combos(id) {
                combos.push((combo, handler.clone()));
            }
        }
        for (slot, combo) in fixed_combos(fixed::QUICK_SLOT).into_iter().enumerate() {
            if let Ok(slot) = u8::try_from(slot) {
                combos.push((combo, cx.send(Step::Slot(slot))));
            }
        }
        let bound = KeyBindings::combos(combos, w.child.clone());
        Focus::new(bound)
            .can_request_focus(false)
            .on_key(cx.keys(|_| Some(Step::Other)).passing())
            .into()
    }
}

fn fixed_combos(id: ActionId) -> Vec<KeyCombo> {
    fixed::bindings_of(id)
        .unwrap_or_default()
        .iter()
        .filter_map(|binding| combo_of(&Stroke::new(binding.key, binding.mods.pressed())))
        .collect()
}

impl StatelessWidget for QuickHud {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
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
            keys = keys.child(Text::rich(vec![
                Span::styled(key, accent.clone()),
                Span::styled(words.hud_separator, dim.clone()),
                Span::new(label),
            ]));
        }
        let empty = Text::line(words.hud_empty).style(dim.clone());
        let content = LayoutBuilder::new(move |_, constraints| {
            let columns = column_count(constraints.max_width, entries.len());
            let middle: AnyWidget = if entries.is_empty() {
                empty.clone().into()
            } else {
                grid(&entries, columns)
            };
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .spacing(1)
                .child(Text::line(words.hud_title).style(bold.clone()))
                .child(middle)
                .child(keys.clone())
                .into()
        });
        BoxWidget::new()
            .style(tokens.prompt_surface(cx, false))
            .padding(EdgeInsets::only(2, 1, 2, 1))
            .child(content)
            .into()
    }
}

/// The menu as a block over the composer (`ShortcutHud::render`).
pub fn view<S: 'static>(_cx: &mut Cx<'_, S>) -> AnyWidget {
    QuickHud.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::typed;
    use rtwk::focus::KeyRepeat;
    use rtwk::layout::SizedBox;
    use rtwk_test::{Options, Tester};

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct KeyHarness;

    #[derive(Default)]
    struct KeyHarnessState {
        steps: Vec<Step>,
        passed: Vec<KeyPress>,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum HarnessMsg {
        Step(Step),
        Passed(KeyPress),
    }

    impl StatefulWidget for KeyHarness {
        type State = KeyHarnessState;

        fn create_state(&self) -> KeyHarnessState {
            KeyHarnessState::default()
        }
    }

    impl_widget!(stateful eq KeyHarness);

    impl State for KeyHarnessState {
        type Widget = KeyHarness;
        type Msg = HarnessMsg;

        fn update(&mut self, msg: HarnessMsg, _: &KeyHarness, _: &mut Cx<'_, Self>) -> Rebuild {
            match msg {
                HarnessMsg::Step(step) => self.steps.push(step),
                HarnessMsg::Passed(key) => self.passed.push(key),
            }
            Rebuild::No
        }

        fn build(&self, _: &KeyHarness, cx: &mut Cx<'_, Self>) -> AnyWidget {
            let inner = QuickHud::key_layer(
                cx,
                HarnessMsg::Step,
                Focus::new(SizedBox::shrink()).autofocus(),
            );
            Focus::new(inner)
                .can_request_focus(false)
                .on_key(cx.keys(|k| Some(HarnessMsg::Passed(k))))
                .into()
        }
    }

    #[test]
    fn a_plain_letter_or_digit_leads_on_and_the_rest_goes_to_the_composer() {
        assert_eq!(Step::of(&typed('n')), Step::New);
        assert_eq!(Step::of(&typed('7')), Step::Slot(7));
        assert_eq!(Step::of(&typed('x')), Step::Other);
        assert!(!Step::Other.is_taken());
        assert!(Step::Hold.is_taken());
    }

    #[test]
    fn key_layer_takes_bound_keys_and_passes_others_up() {
        let mut t = Tester::with(Options::new().size(20, 4));
        t.pump_widget(KeyHarness);
        t.press("n 7 enter escape x");
        t.pump();
        let tree = t.tree().expect("mounted tree");
        let id = tree.states_of::<KeyHarnessState>()[0];
        let (steps, passed) = tree
            .with_state(id, |s: &KeyHarnessState| {
                (s.steps.clone(), s.passed.clone())
            })
            .unwrap();
        assert_eq!(
            steps,
            vec![
                Step::New,
                Step::Slot(7),
                Step::Hold,
                Step::Close,
                Step::Other,
            ]
        );
        assert_eq!(passed, vec![typed('x')]);
    }

    #[test]
    fn key_layer_consumes_bound_repeats_without_firing_or_passing_up() {
        let mut t = Tester::with(Options::new().size(20, 4));
        t.pump_widget(KeyHarness);
        let enter = fixed_presses(fixed::ENTER)[0].clone();
        let esc = fixed_presses(fixed::DISMISS)[0].clone();
        assert!(t.tree_mut().key_as(enter, KeyRepeat::Reported));
        assert!(t.tree_mut().key_as(esc, KeyRepeat::Guessed));
        assert!(t.tree_mut().key_as(typed('n'), KeyRepeat::Reported));
        assert!(t.tree_mut().key_as(typed('7'), KeyRepeat::Reported));
        t.pump();
        let tree = t.tree().expect("mounted tree");
        let id = tree.states_of::<KeyHarnessState>()[0];
        let (steps, passed) = tree
            .with_state(id, |s: &KeyHarnessState| {
                (s.steps.clone(), s.passed.clone())
            })
            .unwrap();
        assert!(
            steps.is_empty(),
            "bound repeats must not emit steps: {steps:?}"
        );
        assert!(
            passed.is_empty(),
            "bound repeats must not pass up to outer focus: {passed:?}"
        );
    }
}
