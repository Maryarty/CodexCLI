//! Keymap helpers for the shortcut guide overlay (`sheets/dialogs/shortcuts.rs`):
//! selecting the free view-toggle key (`ShortcutGuideKeys`) and mapping resolved
//! key strokes onto physical US tenkeyless keycap identifiers (`CapKey`).

use rtwk::focus::KeyPress;

use codex_tui_core::keymap::actions::{
    COMPOSER_QUEUE, GLOBAL_OPEN_AGENTS, GLOBAL_OPEN_TRANSCRIPT,
};
use codex_tui_core::keymap::catalogue::{Context, ROWS as KEYMAP_ROWS};
use codex_tui_core::keymap::{ActionId, Binding, Key, Keymap, Mods, Stroke};

const UNSHIFTED: &str = r"`1234567890-=[]\;',./";
const SHIFTED: &str = r#"~!@#$%^&*()_+{}|:"<>?"#;

/// Physical keycap identity on the shortcut keyboard diagram (plus any off-diagram
/// function or character key so unrepresented base bindings stay detectable).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapKey {
    Esc,
    Fn(u8),
    Backspace,
    Tab,
    Enter,
    Space,
    Insert,
    Home,
    PageUp,
    Delete,
    End,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Char(char),
}

fn unshift(ch: char) -> Option<char> {
    if ch.is_ascii_uppercase() {
        return Some(ch.to_ascii_lowercase());
    }
    SHIFTED
        .find(ch)
        .map(|index| char::from(UNSHIFTED.as_bytes()[index]))
}

/// If `stroke` lies on the unmodified base layer of a US QWERTY keyboard, return
/// its physical keycap identity (`key_position` + `mods.is_empty()`).
pub fn base_cap_key(stroke: Stroke) -> Option<CapKey> {
    let (key, mods) = stroke.normalized();
    let (key, mods) = match key {
        Key::BackTab => (Key::Tab, mods.with(Mods::SHIFT)),
        Key::Char(ch) => unshift(ch).map_or((key, mods), |base| {
            (Key::Char(base), mods.with(Mods::SHIFT))
        }),
        _ => (key, mods),
    };
    if !mods.is_empty() {
        return None;
    }
    Some(match key {
        Key::Esc => CapKey::Esc,
        Key::F(n) => CapKey::Fn(n),
        Key::Backspace => CapKey::Backspace,
        Key::Tab | Key::BackTab => CapKey::Tab,
        Key::Enter => CapKey::Enter,
        Key::Char(' ') => CapKey::Space,
        Key::Char(ch) => CapKey::Char(ch),
        Key::Insert => CapKey::Insert,
        Key::Home => CapKey::Home,
        Key::PageUp => CapKey::PageUp,
        Key::Delete => CapKey::Delete,
        Key::End => CapKey::End,
        Key::PageDown => CapKey::PageDown,
        Key::Up => CapKey::Up,
        Key::Down => CapKey::Down,
        Key::Left => CapKey::Left,
        Key::Right => CapKey::Right,
    })
}

/// Unmodified stroke for a plain literal trigger shown in the shortcut guide (e.g. `/`, `@`, `!`).
pub fn plain_char_stroke(ch: char) -> Stroke {
    Stroke::new(Key::Char(ch), Mods::NONE)
}

/// Unmodified `Esc` stroke for the backtrack shortcut entry.
pub fn esc_stroke() -> Stroke {
    Stroke::new(Key::Esc, Mods::NONE)
}

/// `Ctrl+Alt+V` stroke used for image paste under WSL.
pub fn wsl_paste_stroke() -> Stroke {
    Stroke::new(Key::Char('v'), Mods::CTRL.with(Mods::ALT))
}

/// Debug-entry override strokes outside the US tenkeyless keyboard (`F13`, `é`).
pub const OFF_DIAGRAM_OVERRIDES: &[(ActionId, Stroke)] = &[
    (GLOBAL_OPEN_AGENTS, Stroke::new(Key::F(13), Mods::NONE)),
    (
        GLOBAL_OPEN_TRANSCRIPT,
        Stroke::new(Key::Char('é'), Mods::NONE),
    ),
];

/// The view switch takes the first free key (`ShortcutGuideKeys::from_keymap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutGuideKeys {
    view: Option<Key>,
}

impl ShortcutGuideKeys {
    pub fn from_keymap(keymap: &Keymap) -> Self {
        let conflicts = |context: Context| {
            context == Context::Pager || context.overlaps(Context::Composer)
        };
        let view = std::iter::once(Key::Tab)
            .chain((1..=12).map(Key::F))
            .find(|&key| {
                let stroke = Stroke::new(key, Mods::NONE);
                // The guide opens on an empty draft, so queue has nothing to send.
                !KEYMAP_ROWS.iter().any(|row| {
                    conflicts(row.id.context)
                        && row.id != COMPOSER_QUEUE
                        && keymap.bindings(row.id).iter().any(|binding| {
                            let first = match binding {
                                Binding::Single(s) | Binding::Chord { prefix: s, .. } => s,
                            };
                            first.same_key(&stroke)
                        })
                })
            });
        Self { view }
    }

    /// The `KeyPress` that triggers this view switch in rtwk `Shortcuts`.
    pub fn view_press(self) -> Option<KeyPress> {
        let key = self.view?;
        let stroke = Stroke::new(key, Mods::NONE);
        let combo = super::combo_of(&stroke)?;
        Some(combo.press())
    }

    /// The key name for `KeyBindings` (`"tab"`, `"f5"`).
    pub fn view_name(self) -> Option<String> {
        let key = self.view?;
        let binding = Binding::Single(Stroke::new(key, Mods::NONE));
        super::name_of_binding(&binding)
    }

    /// The display label in the overlay heading (`"Tab"`, `"F5"`).
    pub fn view_label(self, tab_label: &str) -> Option<String> {
        match self.view? {
            Key::Tab => Some(tab_label.to_owned()),
            Key::F(n) => Some(format!("F{n}")),
            _ => None,
        }
    }

    /// Whether plain `Tab` is claimed by the shortcut guide or any non-queue keymap binding.
    pub fn tab_claimed_outside_queue(keymap: &Keymap) -> bool {
        let tab = Stroke::new(Key::Tab, Mods::NONE);
        Self::from_keymap(keymap).view == Some(Key::Tab)
            || KEYMAP_ROWS.iter().any(|row| {
                row.id != COMPOSER_QUEUE
                    && keymap.bindings(row.id).iter().any(|b| match b {
                        Binding::Single(s) | Binding::Chord { prefix: s, .. } => s.same_key(&tab),
                    })
            })
    }
}
