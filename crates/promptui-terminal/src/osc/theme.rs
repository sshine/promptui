//! OSC 10/11/12 theme color queries and responses.

use crate::color::Rgb;

/// Query for the default foreground color (`OSC 10`).
pub const THEME_FG_QUERY: &str = "\x1b]10;?\x1b\\";
/// Query for the default background color (`OSC 11`).
pub const THEME_BG_QUERY: &str = "\x1b]11;?\x1b\\";
/// Query both the default foreground and background colors.
pub const THEME_QUERY: &str = "\x1b]10;?\x1b\\\x1b]11;?\x1b\\";

/// Which terminal color an OSC 10/11/12 response describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeColorSlot {
    /// OSC 10: default foreground.
    Foreground,
    /// OSC 11: default background.
    Background,
    /// OSC 12: cursor color.
    Cursor,
}

impl ThemeColorSlot {
    /// The OSC number.
    pub const fn osc_code(self) -> u8 {
        match self {
            Self::Foreground => 10,
            Self::Background => 11,
            Self::Cursor => 12,
        }
    }

    /// Maps an OSC number to a slot.
    pub const fn from_osc_code(code: u16) -> Option<Self> {
        match code {
            10 => Some(Self::Foreground),
            11 => Some(Self::Background),
            12 => Some(Self::Cursor),
            _ => None,
        }
    }
}

/// Returns the OSC 11 background color query.
pub const fn theme_bg_query() -> &'static str {
    THEME_BG_QUERY
}

/// Returns the OSC 10 foreground color query.
pub const fn theme_fg_query() -> &'static str {
    THEME_FG_QUERY
}

/// Returns a query for both foreground and background colors.
pub const fn theme_query() -> &'static str {
    THEME_QUERY
}

/// Parses an OSC 10/11/12 color response payload.
///
/// The payload may include the OSC number, as in `11;rgb:0000/0000/0000`,
/// or only the color string. Both BEL and ST terminators must already have
/// been removed by the caller.
///
/// ```
/// use promptui_terminal::osc::{ThemeColorSlot, parse_theme_response};
/// use promptui_terminal::Rgb;
///
/// assert_eq!(
///     parse_theme_response("11;rgb:0000/0000/0000"),
///     Some((ThemeColorSlot::Background, Rgb::new(0, 0, 0)))
/// );
/// assert_eq!(
///     parse_theme_response("rgb:ffff/ffff/ffff"),
///     Some((ThemeColorSlot::Foreground, Rgb::new(255, 255, 255)))
/// );
/// ```
pub fn parse_theme_response(payload: &str) -> Option<(ThemeColorSlot, Rgb)> {
    if let Some((code, color)) = payload.split_once(';')
        && let Ok(code) = code.parse::<u16>()
    {
        if let Some(slot) = ThemeColorSlot::from_osc_code(code) {
            return Rgb::parse(color).map(|color| (slot, color));
        }
        return None;
    }
    Rgb::parse(payload).map(|color| (ThemeColorSlot::Foreground, color))
}
