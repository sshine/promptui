//! OSC sequence encoders, parsers, and safe text handling.
//!
//! All encoders use `ESC \` (ST) as the string terminator. Terminals accept
//! both BEL and ST for OSC, but ST is unambiguous, works with binary payloads
//! such as base64, and is what modern terminal protocols specify.
//!
//! Text written into a terminal control sequence must never contain a control
//! character that can terminate the sequence early. Helpers in this module
//! reject control characters in link targets and identifiers, and replace
//! them with spaces in human-readable notification and status text.

use crate::capabilities::Multiplexer;

pub mod clipboard;
pub mod hyperlink;
pub mod iterm2;
pub mod notification;
pub mod pointer;
pub mod program_status;
pub mod theme;

pub use clipboard::{ClipboardTarget, clipboard_clear, clipboard_copy, parse_clipboard_payload};
pub use hyperlink::{
    HYPERLINK_CLOSE, HyperlinkParams, hyperlink, hyperlink_close, hyperlink_with_id, wrap_hyperlink,
};
pub use iterm2::{Iterm2Image, Iterm2ImageData, iterm2_image, parse_iterm2_file};
pub use notification::{
    Notification, NotificationProtocol, notify_osc9, notify_osc99, notify_osc777,
};
pub use pointer::{
    POINTER_RESET, PointerShape, pointer_style, pointer_style_custom, pointer_style_reset,
};
pub use program_status::{
    PROGRAM_STATUS_QUERY, ProgramKind, ProgramState, ProgramStatus, ProgramStatusQuery,
    encode_program_status, parse_program_status, parse_program_status_query, program_status_query,
};
pub use theme::{
    THEME_BG_QUERY, THEME_FG_QUERY, THEME_QUERY, ThemeColorSlot, parse_theme_response,
    theme_bg_query, theme_fg_query, theme_query,
};

/// An error produced while encoding an OSC sequence.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OscError {
    /// A control character appeared in a field that must be plain text.
    #[error("control character in {0}")]
    ControlCharacter(&'static str),
    /// A required field was empty.
    #[error("{0} must not be empty")]
    Empty(&'static str),
    /// A field exceeded its protocol limit.
    #[error("{0} is too long")]
    TooLong(&'static str),
    /// A field contained an invalid character or value.
    #[error("invalid {0}: {1}")]
    Invalid(&'static str, &'static str),
}

/// Convenience result alias for OSC helpers.
pub type Result<T> = std::result::Result<T, OscError>;

/// Returns `true` for C0, DEL, and C1 control characters.
///
/// Rust's [`char::is_control`] covers Unicode general category `Cc`, which is
/// exactly the set that can terminate or corrupt an OSC string (including
/// U+009B CSI and U+009C ST).
pub(crate) fn is_control(character: char) -> bool {
    character.is_control()
}

/// Fails when `text` contains a control character.
pub(crate) fn reject_controls(text: &str, field: &'static str) -> Result<()> {
    if text.chars().any(is_control) {
        Err(OscError::ControlCharacter(field))
    } else {
        Ok(())
    }
}

/// Replaces control characters (and optionally semicolons) with spaces.
pub(crate) fn sanitize_text(text: &str, replace_semicolons: bool) -> String {
    text.chars()
        .map(|character| {
            if is_control(character) || (replace_semicolons && character == ';') {
                ' '
            } else {
                character
            }
        })
        .collect()
}

/// Wraps a complete sequence for a multiplexer's device-control passthrough.
///
/// tmux requires every ESC byte to be doubled inside its passthrough envelope
/// and needs `set -g allow-passthrough on`. Zellij forwards OSC 99 directly, so
/// it receives the sequence unchanged. GNU Screen receives a plain DCS
/// envelope; it forwards only the low byte of each character, so non-ASCII
/// notification text should be avoided inside Screen.
///
/// ```
/// use promptui_terminal::{Multiplexer, osc::wrap_for_multiplexer};
///
/// assert_eq!(wrap_for_multiplexer("\x1b]9;hi\x1b\\", Multiplexer::None), "\x1b]9;hi\x1b\\");
/// assert_eq!(
///     wrap_for_multiplexer("\x1b]9;hi\x1b\\", Multiplexer::Tmux),
///     "\x1bPtmux;\x1b\x1b]9;hi\x1b\x1b\\\x1b\\"
/// );
/// ```
pub fn wrap_for_multiplexer(sequence: &str, multiplexer: Multiplexer) -> String {
    match multiplexer {
        Multiplexer::Tmux => {
            let mut wrapped = String::with_capacity(sequence.len() + 12);
            wrapped.push_str("\x1bPtmux;");
            for character in sequence.chars() {
                if character == '\x1b' {
                    wrapped.push_str("\x1b\x1b");
                } else {
                    wrapped.push(character);
                }
            }
            wrapped.push_str("\x1b\\");
            wrapped
        }
        Multiplexer::Screen => {
            let mut wrapped = String::with_capacity(sequence.len() + 4);
            wrapped.push_str("\x1bP");
            wrapped.push_str(sequence);
            wrapped.push_str("\x1b\\");
            wrapped
        }
        Multiplexer::None | Multiplexer::Zellij | Multiplexer::Unknown => sequence.to_owned(),
    }
}
