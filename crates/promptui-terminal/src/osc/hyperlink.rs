//! OSC 8 hyperlinks.
//!
//! The format is `OSC 8 ; params ; URI ST`, where `params` is a
//! colon-separated list such as `id=abc`. An empty URI closes the link.
//! See <https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda>.

use super::{OscError, Result, reject_controls};
use crate::capabilities::Multiplexer;

/// The sequence that closes an OSC 8 hyperlink.
pub const HYPERLINK_CLOSE: &str = "\x1b]8;;\x1b\\";

/// Optional OSC 8 hyperlink parameters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct HyperlinkParams<'a> {
    /// A link identifier shared by cells that belong to one visual link.
    ///
    /// Only ASCII letters, digits, `.`, `_`, `~`, and `-` are accepted.
    pub id: Option<&'a str>,
}

impl<'a> HyperlinkParams<'a> {
    /// Creates an empty parameter set.
    pub const fn new() -> Self {
        Self { id: None }
    }

    /// Sets the link identifier.
    pub const fn with_id(mut self, id: &'a str) -> Self {
        self.id = Some(id);
        self
    }
}

/// Encodes an OSC 8 hyperlink opening sequence.
///
/// An empty `url` produces [`HYPERLINK_CLOSE`], which makes it easy to write
/// a balanced pair from one helper. Control characters in the URL are
/// rejected, so user-controlled text cannot inject another escape sequence.
///
/// ```
/// use promptui_terminal::hyperlink;
///
/// assert_eq!(
///     hyperlink("https://example.com").as_deref(),
///     Ok("\x1b]8;;https://example.com\x1b\\")
/// );
/// assert_eq!(hyperlink(""), Ok("\x1b]8;;\x1b\\".to_owned()));
/// assert!(hyperlink("https://example.com/\x07evil").is_err());
/// ```
pub fn hyperlink(url: &str) -> Result<String> {
    hyperlink_with_params(url, HyperlinkParams::default())
}

/// Encodes an OSC 8 hyperlink with an identifier.
///
/// ```
/// use promptui_terminal::hyperlink_with_id;
///
/// assert_eq!(
///     hyperlink_with_id("row-7", "https://example.com").as_deref(),
///     Ok("\x1b]8;id=row-7;https://example.com\x1b\\")
/// );
/// ```
pub fn hyperlink_with_id(id: &str, url: &str) -> Result<String> {
    hyperlink_with_params(url, HyperlinkParams::new().with_id(id))
}

/// Encodes an OSC 8 hyperlink with arbitrary (validated) parameters.
pub fn hyperlink_with_params(url: &str, params: HyperlinkParams<'_>) -> Result<String> {
    if url.is_empty() {
        return Ok(HYPERLINK_CLOSE.to_owned());
    }
    reject_controls(url, "hyperlink URL")?;
    let mut encoded_params = String::new();
    if let Some(id) = params.id {
        validate_id(id)?;
        encoded_params.push_str("id=");
        encoded_params.push_str(id);
    }
    let mut sequence = String::with_capacity(url.len() + encoded_params.len() + 8);
    sequence.push_str("\x1b]8;");
    sequence.push_str(&encoded_params);
    sequence.push(';');
    sequence.push_str(url);
    sequence.push_str("\x1b\\");
    Ok(sequence)
}

/// Returns the OSC 8 close sequence.
pub const fn hyperlink_close() -> &'static str {
    HYPERLINK_CLOSE
}

/// Wraps `text` in an OSC 8 hyperlink.
///
/// ```
/// use promptui_terminal::wrap_hyperlink;
///
/// assert_eq!(
///     wrap_hyperlink("https://example.com", "example").as_deref(),
///     Ok("\x1b]8;;https://example.com\x1b\\example\x1b]8;;\x1b\\")
/// );
/// ```
pub fn wrap_hyperlink(url: &str, text: &str) -> Result<String> {
    let open = hyperlink(url)?;
    let mut wrapped = String::with_capacity(open.len() + text.len() + HYPERLINK_CLOSE.len());
    wrapped.push_str(&open);
    wrapped.push_str(text);
    wrapped.push_str(HYPERLINK_CLOSE);
    Ok(wrapped)
}

/// Wraps an already-complete hyperlink sequence for a multiplexer.
///
/// This is a convenience re-export of
/// [`wrap_for_multiplexer`](super::wrap_for_multiplexer) with the common case
/// documented in one place.
pub fn wrap_for_multiplexer(sequence: &str, multiplexer: Multiplexer) -> String {
    super::wrap_for_multiplexer(sequence, multiplexer)
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(OscError::Empty("hyperlink id"));
    }
    if id.len() > 128 {
        return Err(OscError::TooLong("hyperlink id"));
    }
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
    {
        return Err(OscError::Invalid(
            "hyperlink id",
            "expected ASCII letters, digits, '.', '_', '~', or '-'",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_sequences() {
        assert_eq!(
            hyperlink("https://example.com").as_deref(),
            Ok("\x1b]8;;https://example.com\x1b\\")
        );
        assert_eq!(
            hyperlink_with_id("abc", "https://example.com").as_deref(),
            Ok("\x1b]8;id=abc;https://example.com\x1b\\")
        );
        assert_eq!(hyperlink(""), Ok(HYPERLINK_CLOSE.to_owned()));
    }

    #[test]
    fn rejects_unsafe_targets_and_ids() {
        assert_eq!(
            hyperlink("https://example.com/\x1b]8;;evil"),
            Err(OscError::ControlCharacter("hyperlink URL"))
        );
        assert_eq!(
            hyperlink("https://example.com/\u{9c}"),
            Err(OscError::ControlCharacter("hyperlink URL"))
        );
        assert!(hyperlink_with_id("bad id", "https://example.com").is_err());
        assert!(hyperlink_with_id("", "https://example.com").is_err());
        assert!(hyperlink_with_id("a;b", "https://example.com").is_err());
        assert!(hyperlink_with_id(&"a".repeat(129), "https://example.com").is_err());
    }
}
