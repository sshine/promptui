//! Command metadata and binding conditions.

use std::collections::BTreeMap;

/// Metadata describing a command that can be bound to shortcuts.
///
/// Metadata is optional; bindings work with bare command IDs. Registering a
/// [`Command`] makes titles, descriptions and grouping available to help
/// screens through [`Keymap::active_bindings`](crate::Keymap::active_bindings).
///
/// ```
/// use promptui_keymap::Command;
///
/// let command = Command::new("file.save", "Save file")
///     .description("Write the current buffer to disk")
///     .category("File")
///     .group("Editing");
///
/// assert_eq!(command.title, "Save file");
/// assert_eq!(command.category.as_deref(), Some("File"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Command<C> {
    /// The command identifier used by bindings.
    pub id: C,
    /// Short human-readable title, suitable for a command palette.
    pub title: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Optional category, such as `"File"` or `"Navigation"`.
    pub category: Option<String>,
    /// Optional group within a category.
    pub group: Option<String>,
    /// Whether the command should be omitted from help screens.
    pub hidden: bool,
}

impl<C> Command<C> {
    /// Create command metadata with an ID and title.
    #[must_use]
    pub fn new(id: C, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            description: None,
            category: None,
            group: None,
            hidden: false,
        }
    }

    /// Set the description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set the category.
    #[must_use]
    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Set the group.
    #[must_use]
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Hide this command from help screens.
    #[must_use]
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
}

/// A data condition that must match for a binding or layer to be active.
///
/// Conditions are compared against the keymap's data map. The conventional
/// `mode` entry makes it easy to build Vim-style modal bindings.
///
/// ```
/// use promptui_keymap::{Binding, Condition, KeySequence};
///
/// let binding = Binding::new("insert.newline", KeySequence::single('o'))
///     .when("mode", "insert");
///
/// assert_eq!(binding.conditions, [Condition::new("mode", "insert")]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Condition {
    /// Data key, for example `"mode"`.
    pub key: String,
    /// Required value, for example `"insert"`.
    pub value: String,
}

impl Condition {
    /// Create a condition requiring `key` to equal `value`.
    #[must_use]
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }

    /// Whether this condition holds for the supplied data.
    #[must_use]
    pub fn matches(&self, data: &BTreeMap<String, String>) -> bool {
        data.get(&self.key) == Some(&self.value)
    }
}

/// How a layer's focus target is matched against the focus stack.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum FocusMode {
    /// The target must be the currently focused item.
    #[default]
    Focus,
    /// The target must be anywhere on the focus path.
    ///
    /// This lets a parent layer stay active while a child has focus.
    FocusWithin,
}

/// A focus target identifier.
///
/// Applications commonly use widget names such as `"editor"`, `"prompt"` or
/// `"command-palette"`.
pub type FocusTarget = String;
