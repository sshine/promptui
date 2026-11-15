//! Layers group bindings and decide when they are active.

use std::{collections::HashSet, fmt};

use crate::{Binding, Condition, FocusMode, FocusTarget, KeySequence, KeymapError};

/// A group of bindings with a priority, optional focus scope and guards.
///
/// Higher-priority layers are consulted first. When two layers share a
/// priority, the layer added most recently wins. Bindings within a layer are
/// also consulted newest-first.
///
/// A layer can be scoped to a focus target and limited to `Focus` (the target
/// is focused) or `FocusWithin` (the target is anywhere on the focus path). It
/// can also be enabled or disabled dynamically and constrained by data
/// conditions such as `mode = "insert"`.
///
/// ```
/// use promptui_keymap::Layer;
///
/// let layer = Layer::new("insert")
///     .priority(10)
///     .focus("editor")
///     .when("mode", "insert")
///     .bind("ctrl-s", "save")?;
///
/// assert_eq!(layer.name, "insert");
/// assert_eq!(layer.bindings().len(), 1);
/// # Ok::<(), promptui_keymap::KeymapError>(())
/// ```
pub struct Layer<C> {
    /// Layer name used in diagnostics and help screens.
    pub name: String,
    /// Higher priority layers are consulted first.
    pub priority: i32,
    /// Optional focus target this layer is scoped to.
    pub focus: Option<FocusTarget>,
    /// Whether `focus` must be exact or merely on the focus path.
    pub focus_mode: FocusMode,
    /// Data conditions that must all hold for the layer to be active.
    pub conditions: Vec<Condition>,
    /// Whether failed guards allow lower-priority layers to handle a key.
    pub fallthrough: bool,
    /// Whether matched keys in this layer are hidden from default handling.
    pub prevent_default: bool,
    bindings: Vec<Binding<C>>,
    enabled: Option<Box<dyn Fn() -> bool>>,
    pub(crate) order: u64,
}

impl<C> Layer<C> {
    /// Create an empty layer with priority `0` and no focus scope.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            priority: 0,
            focus: None,
            focus_mode: FocusMode::Focus,
            conditions: Vec::new(),
            fallthrough: false,
            prevent_default: false,
            bindings: Vec::new(),
            enabled: None,
            order: 0,
        }
    }

    /// Set the layer priority. Higher values are consulted first.
    #[must_use]
    pub fn priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Scope the layer to an exactly focused target.
    #[must_use]
    pub fn focus(mut self, target: impl Into<FocusTarget>) -> Self {
        self.focus = Some(target.into());
        self.focus_mode = FocusMode::Focus;
        self
    }

    /// Scope the layer to a target anywhere on the focus path.
    #[must_use]
    pub fn focus_within(mut self, target: impl Into<FocusTarget>) -> Self {
        self.focus = Some(target.into());
        self.focus_mode = FocusMode::FocusWithin;
        self
    }

    /// Require `key` to have `value` for this layer to be active.
    #[must_use]
    pub fn when(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.conditions.push(Condition::new(key, value));
        self
    }

    /// Enable or disable the layer dynamically.
    #[must_use]
    pub fn enabled_when(mut self, predicate: impl Fn() -> bool + 'static) -> Self {
        self.enabled = Some(Box::new(predicate));
        self
    }

    /// Let lower-priority layers handle keys when this layer's guards fail.
    #[must_use]
    pub fn fallthrough(mut self) -> Self {
        self.fallthrough = true;
        self
    }

    /// Hide matched keys in this layer from default handling.
    #[must_use]
    pub fn prevent_default(mut self) -> Self {
        self.prevent_default = true;
        self
    }

    /// Parse a shortcut and add a binding.
    pub fn bind(mut self, shortcut: &str, command: C) -> Result<Self, KeymapError> {
        let shortcut = KeySequence::parse(shortcut)?;
        self.add_sequence(shortcut, command)?;
        Ok(self)
    }

    /// Add a binding from an already parsed sequence.
    pub fn bind_sequence(mut self, shortcut: KeySequence, command: C) -> Result<Self, KeymapError> {
        self.add_sequence(shortcut, command)?;
        Ok(self)
    }

    /// Add an existing binding, rejecting duplicate shortcuts in this layer.
    pub fn add(&mut self, binding: Binding<C>) -> Result<&mut Self, KeymapError> {
        if self.contains_sequence(&binding.shortcut) {
            return Err(KeymapError::Conflict {
                sequence: binding.shortcut,
                layer: self.name.clone(),
            });
        }
        self.bindings.push(binding);
        Ok(self)
    }

    /// Parse a shortcut and add a binding through a mutable layer.
    pub fn add_shortcut(&mut self, shortcut: &str, command: C) -> Result<&mut Self, KeymapError> {
        let shortcut = KeySequence::parse(shortcut)?;
        self.add_sequence(shortcut, command)
    }

    /// Add a binding from an already parsed sequence through a mutable layer.
    pub fn add_sequence(
        &mut self,
        shortcut: KeySequence,
        command: C,
    ) -> Result<&mut Self, KeymapError> {
        self.add(Binding::new(command, shortcut))
    }

    /// The bindings in registration order.
    #[must_use]
    pub fn bindings(&self) -> &[Binding<C>] {
        &self.bindings
    }

    /// Whether the layer's enabled predicate currently passes.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.as_ref().is_none_or(|predicate| predicate())
    }

    /// Whether this layer contains a binding for `shortcut`.
    #[must_use]
    pub fn contains_sequence(&self, shortcut: &KeySequence) -> bool {
        self.bindings
            .iter()
            .any(|binding| binding.shortcut == *shortcut)
    }

    /// Whether a failed guard should fall through to lower layers.
    #[must_use]
    pub fn falls_through(&self) -> bool {
        self.fallthrough
    }

    /// Whether matched keys in this layer prevent default handling.
    #[must_use]
    pub fn prevents_default(&self) -> bool {
        self.prevent_default
    }

    pub(crate) fn duplicate_sequence(&self) -> Option<&KeySequence> {
        let mut seen = HashSet::new();
        self.bindings
            .iter()
            .find(|binding| !seen.insert(&binding.shortcut))
            .map(|binding| &binding.shortcut)
    }
}

impl<C: fmt::Debug> fmt::Debug for Layer<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Layer")
            .field("name", &self.name)
            .field("priority", &self.priority)
            .field("focus", &self.focus)
            .field("focus_mode", &self.focus_mode)
            .field("conditions", &self.conditions)
            .field("fallthrough", &self.fallthrough)
            .field("prevent_default", &self.prevent_default)
            .field("bindings", &self.bindings)
            .finish_non_exhaustive()
    }
}
