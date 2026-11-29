//! Native dialog results for queue holds. The app issues a token whose type fixes the
//! result a particular dialog can return.

use super::QueueOperation;
use crate::app::effects::CopyFormat;
use crate::ids::ThreadId;
use crate::screens::select::{ModelResult, permissions, quick_dials};

/// A picker can choose a clipboard value. The thread and destination belong to its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyChoice {
    pub(crate) text: String,
    pub(crate) label: String,
    pub(crate) format: CopyFormat,
}

impl CopyChoice {
    pub fn plain_text(text: String, label: String) -> Self {
        Self {
            text,
            label,
            format: CopyFormat::PlainText,
        }
    }

    pub fn markdown(text: String, label: String) -> Self {
        Self {
            text,
            label,
            format: CopyFormat::Markdown,
        }
    }
}

/// Which effect the core owner authorized when it registered the hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalKind {
    Copy,
    Permissions,
    Preset,
    Model,
}

/// An operation issued by the queue owner. `C` fixes the result type of the native dialog, which
/// answers with the same token carrying its choice (`answered`); the queue reads the choice no
/// more than the token's thread, seq and kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModalToken<C> {
    operation: QueueOperation,
    choice: Option<C>,
}

impl<C> ModalToken<C> {
    pub fn thread(&self) -> &ThreadId {
        self.operation.thread()
    }

    fn new(operation: QueueOperation) -> Self {
        Self {
            operation,
            choice: None,
        }
    }

    /// The dialog's answer: its choice, or none when it was dismissed.
    #[must_use]
    pub fn answered(self, choice: Option<C>) -> Self {
        Self { choice, ..self }
    }

    /// The token as it was issued, and the choice it carried.
    pub(crate) fn into_choice(self) -> (Self, Option<C>) {
        let choice = self.choice;
        (Self::new(self.operation), choice)
    }
}

/// The operation registered by the queue owner: handed to a presenter, and back when its dialog
/// is finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModalOperation {
    Copy(ModalToken<CopyChoice>),
    Permissions(ModalToken<permissions::Selection>),
    Preset(ModalToken<quick_dials::Write>),
    Model(ModalToken<ModelResult>),
}

impl ModalOperation {
    pub(crate) fn new(kind: ModalKind, operation: QueueOperation) -> Self {
        match kind {
            ModalKind::Copy => Self::Copy(ModalToken::new(operation)),
            ModalKind::Permissions => Self::Permissions(ModalToken::new(operation)),
            ModalKind::Preset => Self::Preset(ModalToken::new(operation)),
            ModalKind::Model => Self::Model(ModalToken::new(operation)),
        }
    }

    pub fn thread(&self) -> &ThreadId {
        self.operation().thread()
    }

    pub(super) fn operation(&self) -> &QueueOperation {
        match self {
            Self::Copy(token) => &token.operation,
            Self::Permissions(token) => &token.operation,
            Self::Preset(token) => &token.operation,
            Self::Model(token) => &token.operation,
        }
    }

    pub(super) fn kind(&self) -> ModalKind {
        match self {
            Self::Copy(_) => ModalKind::Copy,
            Self::Permissions(_) => ModalKind::Permissions,
            Self::Preset(_) => ModalKind::Preset,
            Self::Model(_) => ModalKind::Model,
        }
    }
}
