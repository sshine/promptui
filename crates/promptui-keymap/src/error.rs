//! Error types for shortcut parsing and keymap registration.

use thiserror::Error;

use crate::KeySequence;

/// An error produced while parsing a [`KeyStroke`](crate::KeyStroke) or
/// [`KeySequence`] from text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ShortcutError {
    /// The input did not contain any key strokes.
    #[error("empty key sequence")]
    Empty,
    /// A single key stroke could not be parsed by `crokey`.
    #[error("invalid key stroke {input:?}: {reason}")]
    InvalidKeyStroke {
        /// The offending key stroke text.
        input: String,
        /// The underlying parser's description of the problem.
        reason: String,
    },
    /// A sequence used the `<leader>` placeholder, but no leader is configured.
    #[error("the <leader> placeholder requires a configured leader key")]
    LeaderNotConfigured,
}

/// An error produced while adding layers or bindings to a [`Keymap`](crate::Keymap).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KeymapError {
    /// A shortcut string could not be parsed.
    #[error(transparent)]
    Shortcut(#[from] ShortcutError),
    /// The same shortcut was registered twice in one layer.
    #[error("conflicting binding for {sequence} in layer {layer:?}")]
    Conflict {
        /// The duplicated shortcut.
        sequence: KeySequence,
        /// The layer containing both bindings.
        layer: String,
    },
    /// A layer with this name has already been added.
    #[error("layer {layer:?} already exists")]
    DuplicateLayer {
        /// The duplicate layer name.
        layer: String,
    },
    /// A leader-prefixed binding was requested without a leader key.
    #[error("no leader key configured")]
    LeaderNotConfigured,
}
