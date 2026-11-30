//! The pets' vocabulary, with no rtwk: the picker's rows and preview, the ambient pet's clips, and
//! the asks the host answers (`AssetAsk`/`AssetDone`). The state is the feature's
//! (`features/pets`); the view is `src/sheets/pets/`. A plain module: pets has no screen model of its
//! own, so it is no entry of `screen_list!`.

use std::sync::Arc;
use std::time::Duration;

/// The pet that means "no pet" (`pets::DISABLED_PET_ID`).
pub const DISABLED: &str = "disabled";
/// The pet the picker preselects when none is configured (`DEFAULT_PET_ID`).
pub const DEFAULT: &str = "codex";

/// One row of the picker (`PetPickerEntry`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Pet {
    pub selector: String,
    /// The name shown; empty for the "disable" row, which the view words.
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// The id older configs stored for a custom pet.
    #[serde(default)]
    pub legacy_selector: Option<String>,
}

/// What the preview beside the list is doing (`PetPickerPreviewStatus`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Loading,
    Image(crate::app::effects::ImagePreview),
    Disabled,
    Failed(String),
}

/// The host's terminal does not offer a usable graphics transport for pets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    Terminal,
    Tmux,
    Zellij,
    OldIterm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    Composer,
    ScreenBottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    #[default]
    Idle,
    Running,
    Waiting,
    Review,
    Failed,
}

impl Motion {
    pub const ALL: [Self; 5] = [
        Self::Idle,
        Self::Running,
        Self::Waiting,
        Self::Review,
        Self::Failed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Review => "review",
            Self::Failed => "failed",
        }
    }
}

/// One immutable PNG or APNG, produced by the host at asset-load time.
#[derive(Clone)]
pub struct Clip {
    pub data: Arc<[u8]>,
    pub after: Option<ClipTransition>,
}

/// A finite clip releases the native player to the next source after its last frame.
#[derive(Clone, Debug)]
pub struct ClipTransition {
    pub delay: Duration,
    pub next: Arc<Clip>,
}

impl std::fmt::Debug for Clip {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Clip")
            .field("encoded_bytes", &self.data.len())
            .field("after", &self.after)
            .finish()
    }
}

impl PartialEq for Clip {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            && match (&self.after, &other.after) {
                (None, None) => true,
                (Some(left), Some(right)) => {
                    left.delay == right.delay && Arc::ptr_eq(&left.next, &right.next)
                }
                _ => false,
            }
    }
}

impl Eq for Clip {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ambient {
    pub size: crate::app::effects::ImageSize,
    pub anchor: Anchor,
    pub clips: [Clip; 5],
}

impl Ambient {
    pub fn clip(&self, motion: Motion) -> &Clip {
        &self.clips[motion as usize]
    }
}

/// Local pet assets and configuration are independent of the app-server connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetAsk {
    Catalog { graphics: bool },
    Preview { selector: String },
    Save { selector: String },
    Ambient { selector: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetDone {
    Catalog(Result<Picker, Unavailable>),
    Preview(Result<crate::app::effects::ImagePreview, String>),
    Saved(Result<(), String>),
    Ambient(Option<Arc<Ambient>>),
}

/// What the `/pets` picker lists (`pets/picker.rs`: `build_pet_picker_params`): the host's
/// pets and the configured one, and the preview the model asked the host for. Where the cursor
/// is and what was searched are the sheet's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    /// Disabled row first, the rest by name.
    pub pets: Vec<Pet>,
    /// The pet in the config, if any.
    pub current: Option<String>,
    /// The pet whose preview is shown, and its state.
    pub preview: Option<(String, Preview)>,
}

impl Picker {
    /// The picker for `pets` (the built-in and custom ones, without the
    /// disable row) with `current` configured.
    pub fn build(current: Option<&str>, mut pets: Vec<Pet>) -> Self {
        pets.sort_by(|left, right| left.name.cmp(&right.name));
        pets.insert(
            0,
            Pet {
                selector: DISABLED.to_string(),
                name: String::new(),
                description: None,
                legacy_selector: None,
            },
        );
        Self {
            pets,
            current: current.map(str::to_owned),
            preview: None,
        }
    }

    /// The row the picker opens on, as an index into `pets`: the configured
    /// pet (or the default one when none is), else the first row.
    pub fn initial(&self) -> usize {
        let preferred = self.current.as_deref().unwrap_or(DEFAULT);
        self.pets
            .iter()
            .position(|pet| {
                pet.selector == preferred || pet.legacy_selector.as_deref() == Some(preferred)
            })
            .unwrap_or(0)
    }

    /// The rows shown, as indices into `pets`: those whose search value
    /// (the selector; the disable row answers to its own words) has the
    /// query in it.
    pub fn visible(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        self.pets
            .iter()
            .enumerate()
            .filter(|(_, pet)| {
                let value = if pet.selector == DISABLED {
                    "disable disabled hide hidden off none"
                } else {
                    pet.selector.as_str()
                };
                value.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// The row is the configured pet.
    pub fn is_current(&self, pet: &Pet) -> bool {
        self.current.as_deref().is_some_and(|current| {
            current == pet.selector || pet.legacy_selector.as_deref() == Some(current)
        })
    }
}
