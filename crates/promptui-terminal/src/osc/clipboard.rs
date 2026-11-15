//! OSC 52 clipboard access.
//!
//! Clipboard support is reported as a boolean capability, but terminals also
//! enforce policy: writes may be disabled, may prompt the user, or may only
//! work for a particular selection. The helpers here encode the request; they
//! cannot confirm that the clipboard changed.

use super::{OscError, Result};
use crate::base64;

/// A clipboard selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ClipboardTarget {
    /// The system clipboard (`c`).
    #[default]
    Clipboard,
    /// The primary selection (`p`).
    Primary,
    /// The secondary selection (`s`).
    Select,
    /// The cut-buffer selection (`q`).
    Secondary,
}

impl ClipboardTarget {
    /// The OSC 52 selection character.
    pub const fn as_char(self) -> char {
        match self {
            Self::Clipboard => 'c',
            Self::Primary => 'p',
            Self::Select => 's',
            Self::Secondary => 'q',
        }
    }

    /// Parses an OSC 52 selection character.
    pub const fn from_char(character: char) -> Option<Self> {
        match character {
            'c' => Some(Self::Clipboard),
            'p' => Some(Self::Primary),
            's' => Some(Self::Select),
            'q' => Some(Self::Secondary),
            _ => None,
        }
    }
}

/// Encodes an OSC 52 copy request.
///
/// The text is base64-encoded by this function. Empty text and embedded NUL
/// bytes are rejected; use [`clipboard_clear`] to clear a selection.
///
/// ```
/// use promptui_terminal::osc::{ClipboardTarget, clipboard_copy};
///
/// assert_eq!(
///     clipboard_copy("hello", ClipboardTarget::Clipboard).as_deref(),
///     Ok("\x1b]52;c;aGVsbG8=\x1b\\")
/// );
/// ```
pub fn clipboard_copy(text: &str, target: ClipboardTarget) -> Result<String> {
    if text.is_empty() {
        return Err(OscError::Empty("clipboard text"));
    }
    if text.contains('\0') {
        return Err(OscError::Invalid("clipboard text", "must not contain NUL"));
    }
    let encoded = base64::encode(text.as_bytes());
    let mut sequence = String::with_capacity(encoded.len() + 8);
    sequence.push_str("\x1b]52;");
    sequence.push(target.as_char());
    sequence.push(';');
    sequence.push_str(&encoded);
    sequence.push_str("\x1b\\");
    Ok(sequence)
}

/// Encodes an OSC 52 clear request.
///
/// ```
/// use promptui_terminal::osc::{ClipboardTarget, clipboard_clear};
///
/// assert_eq!(
///     clipboard_clear(ClipboardTarget::Clipboard),
///     "\x1b]52;c;\x1b\\"
/// );
/// ```
pub fn clipboard_clear(target: ClipboardTarget) -> String {
    let mut sequence = String::with_capacity(8);
    sequence.push_str("\x1b]52;");
    sequence.push(target.as_char());
    sequence.push_str(";\x1b\\");
    sequence
}

/// Parses an OSC 52 payload such as `c;aGVsbG8=`.
///
/// An empty data field represents a clear request and decodes to an empty
/// byte vector. Returns `None` for an unknown selection or invalid base64.
pub fn parse_clipboard_payload(payload: &str) -> Option<(ClipboardTarget, Vec<u8>)> {
    let (target, data) = payload.split_once(';')?;
    let target = ClipboardTarget::from_char(target.chars().next()?)?;
    if data.is_empty() {
        return Some((target, Vec::new()));
    }
    Some((target, base64::decode(data)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_sequences() {
        assert_eq!(
            clipboard_copy("hello", ClipboardTarget::Clipboard).as_deref(),
            Ok("\x1b]52;c;aGVsbG8=\x1b\\")
        );
        assert_eq!(
            clipboard_copy("世界", ClipboardTarget::Primary).as_deref(),
            Ok("\x1b]52;p;5LiW55WM\x1b\\")
        );
        assert_eq!(
            clipboard_clear(ClipboardTarget::Secondary),
            "\x1b]52;q;\x1b\\"
        );
    }

    #[test]
    fn parses_round_trip() {
        let encoded = clipboard_copy("hello", ClipboardTarget::Select);
        let sequence = match encoded {
            Ok(sequence) => sequence,
            Err(error) => panic!("unexpected error: {error}"),
        };
        let payload = sequence
            .trim_start_matches("\x1b]52;")
            .trim_end_matches("\x1b\\");
        assert_eq!(
            parse_clipboard_payload(payload),
            Some((ClipboardTarget::Select, b"hello".to_vec()))
        );
        assert_eq!(
            parse_clipboard_payload("c;"),
            Some((ClipboardTarget::Clipboard, Vec::new()))
        );
        assert_eq!(parse_clipboard_payload("x;aGVsbG8="), None);
        assert_eq!(parse_clipboard_payload("c;!!!!"), None);
    }

    #[test]
    fn rejects_empty_and_nul() {
        assert!(clipboard_copy("", ClipboardTarget::Clipboard).is_err());
        assert!(clipboard_copy("a\0b", ClipboardTarget::Clipboard).is_err());
    }
}
