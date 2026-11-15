//! iTerm2's `OSC 1337` inline image protocol.
//!
//! iTerm2, WezTerm, and a few compatible terminals render
//! `OSC 1337 ; File=... : base64 ST`. This module implements the common inline
//! form. Capability detection is environment- and `XTVERSION`-based; there is
//! no reliable query that proves image support.

use super::{OscError, Result};
use crate::base64;

/// Parameters for an iTerm2 inline image.
///
/// ```
/// use promptui_terminal::osc::{Iterm2Image, iterm2_image};
///
/// let image = Iterm2Image::new("diagram.png");
/// let Ok(sequence) = iterm2_image(&image, b"png") else { return };
/// assert!(sequence.starts_with("\x1b]1337;File=name=ZGlhZ3JhbS5wbmc=;inline=1:"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Iterm2Image<'a> {
    /// Optional display file name.
    pub name: Option<&'a str>,
    /// Whether to render inline. Defaults to `true`.
    pub inline: bool,
}

impl<'a> Iterm2Image<'a> {
    /// Creates an inline image without a file name.
    pub const fn new_inline() -> Self {
        Self {
            name: None,
            inline: true,
        }
    }

    /// Creates an inline image with a file name.
    pub const fn new(name: &'a str) -> Self {
        Self {
            name: Some(name),
            inline: true,
        }
    }
}

/// A parsed iTerm2 `File` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iterm2ImageData {
    /// The raw argument string before the payload separator.
    pub arguments: String,
    /// The decoded file name, when `name` was present and valid base64.
    pub name: Option<String>,
    /// The decoded image bytes.
    pub data: Vec<u8>,
}

/// Encodes an iTerm2 inline image sequence.
///
/// The file name and image bytes are base64-encoded, so they cannot terminate
/// the OSC sequence. Control characters in the name are rejected.
///
/// ```
/// use promptui_terminal::osc::{Iterm2Image, iterm2_image};
///
/// let Ok(sequence) = iterm2_image(&Iterm2Image::new("a.png"), b"abc") else { return };
/// assert_eq!(
///     sequence,
///     "\x1b]1337;File=name=YS5wbmc=;inline=1:YWJj\x1b\\"
/// );
/// ```
pub fn iterm2_image(image: &Iterm2Image<'_>, data: &[u8]) -> Result<String> {
    if data.is_empty() {
        return Err(OscError::Empty("iterm2 image data"));
    }
    let mut sequence = String::with_capacity(data.len().div_ceil(3) * 4 + 48);
    sequence.push_str("\x1b]1337;File=");
    if let Some(name) = image.name {
        if name.chars().any(super::is_control) {
            return Err(OscError::ControlCharacter("iterm2 image name"));
        }
        sequence.push_str("name=");
        sequence.push_str(&base64::encode(name.as_bytes()));
        sequence.push(';');
    }
    sequence.push_str(if image.inline { "inline=1" } else { "inline=0" });
    sequence.push(':');
    sequence.push_str(&base64::encode(data));
    sequence.push_str("\x1b\\");
    Ok(sequence)
}

/// Parses the payload of an `OSC 1337;File=...` sequence.
///
/// `payload` must start with `File=` (the `1337;` prefix is optional).
/// Returns `None` when the arguments are malformed, the file name is invalid
/// base64, or the image data is invalid base64.
///
/// ```
/// use promptui_terminal::osc::parse_iterm2_file;
///
/// let Some(parsed) = parse_iterm2_file("File=name=YS5wbmc=;inline=1:YWJj") else { return };
/// assert_eq!(parsed.name.as_deref(), Some("a.png"));
/// assert_eq!(parsed.data, b"abc");
/// ```
pub fn parse_iterm2_file(payload: &str) -> Option<Iterm2ImageData> {
    let payload = payload.strip_prefix("1337;").unwrap_or(payload);
    let payload = payload.strip_prefix("File=")?;
    let (arguments, encoded) = payload.split_once(':')?;
    if encoded.is_empty() {
        return None;
    }
    let mut name = None;
    for argument in arguments.split(';') {
        if let Some(value) = argument.strip_prefix("name=") {
            name = Some(String::from_utf8(base64::decode(value)?).ok()?);
        }
    }
    Some(Iterm2ImageData {
        arguments: arguments.to_owned(),
        name,
        data: base64::decode(encoded)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_sequences_and_round_trip() {
        assert_eq!(
            iterm2_image(&Iterm2Image::new("a.png"), b"abc").as_deref(),
            Ok("\x1b]1337;File=name=YS5wbmc=;inline=1:YWJj\x1b\\")
        );
        assert_eq!(
            iterm2_image(&Iterm2Image::new_inline(), b"abc").as_deref(),
            Ok("\x1b]1337;File=inline=1:YWJj\x1b\\")
        );
        let parsed = parse_iterm2_file("File=name=YS5wbmc=;inline=1:YWJj");
        assert_eq!(
            parsed,
            Some(Iterm2ImageData {
                arguments: "name=YS5wbmc=;inline=1".to_owned(),
                name: Some("a.png".to_owned()),
                data: b"abc".to_vec(),
            })
        );
    }

    #[test]
    fn rejects_bad_input() {
        assert!(iterm2_image(&Iterm2Image::new("a\n.png"), b"abc").is_err());
        assert!(iterm2_image(&Iterm2Image::new_inline(), b"").is_err());
        assert_eq!(parse_iterm2_file("File=inline=1:"), None);
        assert_eq!(parse_iterm2_file("File=name=!!!;inline=1:YWJj"), None);
        assert_eq!(parse_iterm2_file("File=inline=1:!!!!"), None);
    }
}
