//! Key strokes and multi-key sequences.
//!
//! A [`KeyStroke`] wraps `crokey`'s [`KeyCombination`], which is a single
//! logical key press such as `Ctrl-s`, `Shift-A`, or (on terminals supporting
//! the Kitty keyboard protocol) a chord such as `Ctrl-i-u`.
//!
//! A [`KeySequence`] is one or more strokes pressed in order, such as
//! `g g` or `<leader> s`. Sequences are parsed from whitespace-separated
//! strokes and formatted with `crokey`'s standard formatter.

use std::{fmt, ops::Deref, str::FromStr};

use crokey::{KeyCombination, KeyCombinationFormat};
use crossterm::event::{KeyCode, KeyEvent};

use crate::ShortcutError;

/// A single logical key press.
///
/// Parsing and formatting are delegated to `crokey`, including case
/// normalization for `Shift` and Kitty-protocol key combining.
///
/// ```
/// use promptui_keymap::KeyStroke;
///
/// let stroke = KeyStroke::parse("ctrl-s")?;
/// assert_eq!(stroke.to_string(), "Ctrl-s");
/// # Ok::<(), promptui_keymap::ShortcutError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyStroke(KeyCombination);

impl KeyStroke {
    /// Create a stroke from a `crokey` key combination.
    #[must_use]
    pub const fn new(combination: KeyCombination) -> Self {
        Self(combination)
    }

    /// Parse a single stroke such as `ctrl-s`, `F6`, or `shift-a`.
    ///
    /// This uses `crokey`'s parser, so hyphens denote simultaneous keys on
    /// Kitty-capable terminals. Use [`KeySequence::parse`] for multiple key
    /// presses separated by spaces.
    pub fn parse(input: &str) -> Result<Self, ShortcutError> {
        crokey::parse(input)
            .map(Self)
            .map_err(|error| ShortcutError::InvalidKeyStroke {
                input: input.to_string(),
                reason: error.to_string(),
            })
    }

    /// Convert a crossterm key event into a normalized stroke.
    #[must_use]
    pub fn from_key_event(event: &KeyEvent) -> Self {
        KeyCombination::from(*event).into()
    }

    /// Whether this stroke equals the stroke represented by `event`.
    #[must_use]
    pub fn matches(&self, event: &KeyEvent) -> bool {
        *self == Self::from_key_event(event)
    }

    /// The underlying `crokey` key combination.
    #[must_use]
    pub const fn combination(self) -> KeyCombination {
        self.0
    }
}

impl From<KeyCombination> for KeyStroke {
    fn from(combination: KeyCombination) -> Self {
        Self::new(combination)
    }
}

impl From<KeyEvent> for KeyStroke {
    fn from(event: KeyEvent) -> Self {
        Self::from(&event)
    }
}

impl From<&KeyEvent> for KeyStroke {
    fn from(event: &KeyEvent) -> Self {
        Self::from_key_event(event)
    }
}

impl From<KeyCode> for KeyStroke {
    fn from(code: KeyCode) -> Self {
        KeyCombination::from(code).into()
    }
}

impl From<char> for KeyStroke {
    fn from(character: char) -> Self {
        KeyCode::Char(character).into()
    }
}

impl From<KeyStroke> for KeyEvent {
    fn from(stroke: KeyStroke) -> Self {
        stroke.0.into()
    }
}

impl FromStr for KeyStroke {
    type Err = ShortcutError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

impl TryFrom<&str> for KeyStroke {
    type Error = ShortcutError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        Self::parse(input)
    }
}

impl fmt::Display for KeyStroke {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        KeyCombinationFormat::default()
            .format(self.0)
            .fmt(formatter)
    }
}

/// An ordered sequence of key strokes.
///
/// A sequence is what a [`Binding`](crate::Binding) listens for. Single-stroke
/// bindings are just one-element sequences; leader-style shortcuts are longer
/// sequences.
///
/// ```
/// use promptui_keymap::KeySequence;
///
/// let sequence = KeySequence::parse("g g")?;
/// assert_eq!(sequence.len(), 2);
/// assert_eq!(sequence.to_string(), "g g");
///
/// let round_trip: KeySequence = sequence.to_string().parse()?;
/// assert_eq!(round_trip, sequence);
/// # Ok::<(), promptui_keymap::ShortcutError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct KeySequence {
    strokes: Vec<KeyStroke>,
}

/// An alias emphasizing that a sequence is a user-facing shortcut.
///
/// `Shortcut` supports `FromStr` and `Display` through [`KeySequence`]:
///
/// ```
/// use promptui_keymap::Shortcut;
///
/// let shortcut: Shortcut = "ctrl-x ctrl-s".parse()?;
/// assert_eq!(shortcut.to_string(), "Ctrl-x Ctrl-s");
/// # Ok::<(), promptui_keymap::ShortcutError>(())
/// ```
pub type Shortcut = KeySequence;

impl KeySequence {
    /// Build a sequence from an iterator of strokes.
    #[must_use]
    pub fn new(strokes: impl IntoIterator<Item = KeyStroke>) -> Self {
        Self {
            strokes: strokes.into_iter().collect(),
        }
    }

    /// Build a one-stroke sequence.
    #[must_use]
    pub fn single(stroke: impl Into<KeyStroke>) -> Self {
        Self {
            strokes: vec![stroke.into()],
        }
    }

    /// Parse a whitespace-separated sequence without leader substitution.
    pub fn parse(input: &str) -> Result<Self, ShortcutError> {
        Self::parse_with_leader(input, None)
    }

    /// Parse a whitespace-separated sequence, substituting `<leader>`.
    ///
    /// The tokens `<leader>` and `leader` are replaced with `leader` when it is
    /// present. A leader placeholder without a configured leader is an error.
    ///
    /// ```
    /// use promptui_keymap::{KeySequence, KeyStroke};
    ///
    /// let leader = KeyStroke::parse("space")?;
    /// let sequence = KeySequence::parse_with_leader("<leader> s", Some(leader))?;
    /// assert_eq!(sequence.to_string(), "Space s");
    /// # Ok::<(), promptui_keymap::ShortcutError>(())
    /// ```
    pub fn parse_with_leader(
        input: &str,
        leader: Option<KeyStroke>,
    ) -> Result<Self, ShortcutError> {
        let mut strokes = Vec::new();
        for token in input.split_whitespace() {
            if token.eq_ignore_ascii_case("<leader>") || token.eq_ignore_ascii_case("leader") {
                strokes.push(leader.ok_or(ShortcutError::LeaderNotConfigured)?);
            } else {
                strokes.push(KeyStroke::parse(token)?);
            }
        }
        if strokes.is_empty() {
            return Err(ShortcutError::Empty);
        }
        Ok(Self { strokes })
    }

    /// The strokes in order.
    #[must_use]
    pub fn strokes(&self) -> &[KeyStroke] {
        &self.strokes
    }

    /// Consume the sequence and return its strokes.
    #[must_use]
    pub fn into_strokes(self) -> Vec<KeyStroke> {
        self.strokes
    }

    /// Append a stroke.
    pub fn push(&mut self, stroke: impl Into<KeyStroke>) {
        self.strokes.push(stroke.into());
    }

    /// Return a copy with `stroke` appended.
    #[must_use]
    pub fn appended(mut self, stroke: impl Into<KeyStroke>) -> Self {
        self.push(stroke);
        self
    }

    /// Number of strokes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.strokes.len()
    }

    /// Whether the sequence contains no strokes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    /// The first stroke, if any.
    #[must_use]
    pub fn first(&self) -> Option<&KeyStroke> {
        self.strokes.first()
    }

    /// The last stroke, if any.
    #[must_use]
    pub fn last(&self) -> Option<&KeyStroke> {
        self.strokes.last()
    }

    /// Whether `self` starts with all strokes in `prefix`.
    #[must_use]
    pub fn starts_with(&self, prefix: &Self) -> bool {
        self.strokes.starts_with(&prefix.strokes)
    }
}

impl Deref for KeySequence {
    type Target = [KeyStroke];

    fn deref(&self) -> &Self::Target {
        &self.strokes
    }
}

impl From<KeyStroke> for KeySequence {
    fn from(stroke: KeyStroke) -> Self {
        Self::single(stroke)
    }
}

impl From<KeyCombination> for KeySequence {
    fn from(combination: KeyCombination) -> Self {
        Self::single(combination)
    }
}

impl From<KeyEvent> for KeySequence {
    fn from(event: KeyEvent) -> Self {
        Self::single(event)
    }
}

impl FromIterator<KeyStroke> for KeySequence {
    fn from_iter<T: IntoIterator<Item = KeyStroke>>(iter: T) -> Self {
        Self::new(iter)
    }
}

impl FromStr for KeySequence {
    type Err = ShortcutError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

impl TryFrom<&str> for KeySequence {
    type Error = ShortcutError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        Self::parse(input)
    }
}

impl fmt::Display for KeySequence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, stroke) in self.strokes.iter().enumerate() {
            if index > 0 {
                formatter.write_str(" ")?;
            }
            stroke.fmt(formatter)?;
        }
        Ok(())
    }
}
