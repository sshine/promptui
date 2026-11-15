//! A single command bound to a key sequence.

use std::fmt;

use crate::{Condition, KeySequence, ShortcutError};

/// A command bound to a [`KeySequence`] inside a [`Layer`](crate::Layer).
///
/// Bindings can have data conditions, an enabled predicate, and routing flags:
///
/// - [`Binding::fallthrough`] lets a lower-priority binding handle the key when
///   this binding's conditions or predicate fail.
/// - [`Binding::prevent_default`] reports that the application's default input
///   handling must not also process the matched key.
/// - [`Binding::intercept`] makes the binding win over non-intercept bindings,
///   regardless of layer priority.
///
/// ```
/// use promptui_keymap::{Binding, KeySequence};
///
/// let binding = Binding::new("save", KeySequence::parse("ctrl-s")?)
///     .prevent_default();
///
/// assert_eq!(binding.command, "save");
/// assert!(binding.prevents_default());
/// # Ok::<(), promptui_keymap::ShortcutError>(())
/// ```
pub struct Binding<C> {
    /// The command dispatched when this binding matches.
    pub command: C,
    /// The sequence that triggers the command.
    pub shortcut: KeySequence,
    /// Data conditions that must all hold.
    pub conditions: Vec<Condition>,
    /// Whether a failed guard falls through to lower-priority bindings.
    pub fallthrough: bool,
    /// Whether the matched key must not also reach default input handling.
    pub prevent_default: bool,
    /// Whether this binding is a key intercept.
    pub intercept: bool,
    enabled: Option<Box<dyn Fn() -> bool>>,
}

impl<C> Binding<C> {
    /// Create a binding without conditions or flags.
    #[must_use]
    pub fn new(command: C, shortcut: impl Into<KeySequence>) -> Self {
        Self {
            command,
            shortcut: shortcut.into(),
            conditions: Vec::new(),
            fallthrough: false,
            prevent_default: false,
            intercept: false,
            enabled: None,
        }
    }

    /// Parse a shortcut string and create a binding.
    pub fn parse(command: C, shortcut: &str) -> Result<Self, ShortcutError> {
        Ok(Self::new(command, KeySequence::parse(shortcut)?))
    }

    /// Require `key` to have `value` in the keymap data for this binding.
    #[must_use]
    pub fn when(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.conditions.push(Condition::new(key, value));
        self
    }

    /// Require an arbitrary predicate to be true for this binding.
    ///
    /// The predicate is evaluated when a key is matched, so it may inspect
    /// application state behind a `Rc` or `Arc`.
    #[must_use]
    pub fn enabled_when(mut self, predicate: impl Fn() -> bool + 'static) -> Self {
        self.enabled = Some(Box::new(predicate));
        self
    }

    /// Let lower-priority bindings handle the key if this binding's guards fail.
    #[must_use]
    pub fn fallthrough(mut self) -> Self {
        self.fallthrough = true;
        self
    }

    /// Prevent the application's default input handling from seeing the match.
    #[must_use]
    pub fn prevent_default(mut self) -> Self {
        self.prevent_default = true;
        self
    }

    /// Mark this binding as a key intercept.
    ///
    /// Intercepts are evaluated before ordinary bindings even if their layer
    /// has lower priority.
    #[must_use]
    pub fn intercept(mut self) -> Self {
        self.intercept = true;
        self
    }

    /// Whether the enabled predicate currently passes.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.as_ref().is_none_or(|predicate| predicate())
    }

    /// Whether this binding reports `prevent_default`.
    #[must_use]
    pub fn prevents_default(&self) -> bool {
        self.prevent_default
    }

    /// Whether this binding falls through when its guards fail.
    #[must_use]
    pub fn falls_through(&self) -> bool {
        self.fallthrough
    }

    /// Whether this binding is an intercept.
    #[must_use]
    pub fn is_intercept(&self) -> bool {
        self.intercept
    }
}

impl<C: fmt::Debug> fmt::Debug for Binding<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Binding")
            .field("command", &self.command)
            .field("shortcut", &self.shortcut)
            .field("conditions", &self.conditions)
            .field("fallthrough", &self.fallthrough)
            .field("prevent_default", &self.prevent_default)
            .field("intercept", &self.intercept)
            .field("enabled", &self.enabled.is_some())
            .finish()
    }
}
