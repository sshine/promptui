//! RGB colors, X11 color parsing, and light/dark theme inference.

use std::fmt;

/// An 8-bit-per-channel sRGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Creates a color from its channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Creates a color from a packed `0xRRGGBB` value.
    pub const fn from_u32(rgb: u32) -> Self {
        Self {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: rgb as u8,
        }
    }

    /// Parses the color strings terminals return for `OSC 10`/`OSC 11`/`OSC 12`.
    ///
    /// Accepted forms are the X11 forms emitted by terminals:
    ///
    /// * `#rgb`, `#rrggbb`, `#rrrgggbbb`, and `#rrrrggggbbbb`
    /// * `rgb:h/h/h` with one to four hexadecimal digits per channel
    /// * `rgba:h/h/h/a` (rxvt-unicode extension); alpha is ignored
    ///
    /// Values are scaled to 8 bits, matching the terminal's intended color.
    ///
    /// ```
    /// use promptui_terminal::Rgb;
    ///
    /// assert_eq!(Rgb::parse("rgb:ffff/0000/8000"), Some(Rgb::new(255, 0, 128)));
    /// assert_eq!(Rgb::parse("#1af"), Some(Rgb::new(0x10, 0xa0, 0xf0)));
    /// assert_eq!(Rgb::parse("not-a-color"), None);
    /// ```
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if let Some(hex) = value.strip_prefix('#') {
            parse_hash(hex)
        } else if let Some(rest) = value.strip_prefix("rgba:") {
            parse_slashed(rest, 4)
        } else if let Some(rest) = value.strip_prefix("rgb:") {
            parse_slashed(rest, 3)
        } else {
            None
        }
    }

    /// Returns the perceptual lightness (CIE L\*) in `0.0..=1.0`.
    ///
    /// `0.5` is perceptual middle gray. The calculation follows the same
    /// sRGB-to-L\* conversion used by `terminal-colorsaurus`, so it is a good
    /// fit for deciding whether a terminal background is light or dark.
    pub fn perceived_lightness(self) -> f32 {
        fn linearize(value: u8) -> f32 {
            let value = f32::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }

        let luminance =
            0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b);
        let lightness = if luminance <= 216.0 / 24389.0 {
            luminance * (24389.0 / 27.0)
        } else {
            luminance.cbrt() * 116.0 - 16.0
        };
        (lightness / 100.0).clamp(0.0, 1.0)
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

impl From<Rgb> for crossterm::style::Color {
    fn from(value: Rgb) -> Self {
        Self::Rgb {
            r: value.r,
            g: value.g,
            b: value.b,
        }
    }
}

/// Whether a terminal uses a light or dark theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeMode {
    /// The theme has not been detected.
    #[default]
    Unknown,
    /// A dark background with light text.
    Dark,
    /// A light background with dark text.
    Light,
}

impl ThemeMode {
    /// Returns `true` when the mode is known.
    pub const fn is_known(self) -> bool {
        !matches!(self, Self::Unknown)
    }

    /// Infers the theme from any known foreground and background colors.
    ///
    /// When both colors are known this compares their perceived lightness,
    /// which handles terminals that use, for example, a dark gray background
    /// and an only slightly lighter gray foreground. A background alone is
    /// classified by whether it is lighter or darker than middle gray. A
    /// foreground alone is not enough to classify a theme and yields
    /// [`ThemeMode::Unknown`].
    pub fn infer(foreground: Option<Rgb>, background: Option<Rgb>) -> Self {
        let Some(background) = background else {
            return Self::Unknown;
        };
        let background_lightness = background.perceived_lightness();
        let Some(foreground) = foreground else {
            return if background_lightness > 0.5 {
                Self::Light
            } else {
                Self::Dark
            };
        };
        let foreground_lightness = foreground.perceived_lightness();
        if background_lightness < foreground_lightness {
            Self::Dark
        } else if background_lightness > foreground_lightness || background_lightness > 0.5 {
            Self::Light
        } else {
            Self::Dark
        }
    }
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown",
            Self::Dark => "dark",
            Self::Light => "light",
        })
    }
}

fn parse_hash(input: &str) -> Option<Rgb> {
    let len = input.len();
    if len == 0 || !len.is_multiple_of(3) || len > 12 || !input.is_ascii() {
        return None;
    }
    let width = len / 3;
    let red = parse_component(&input[0..width], true)?;
    let green = parse_component(&input[width..width * 2], true)?;
    let blue = parse_component(&input[width * 2..], true)?;
    Some(Rgb::new(red, green, blue))
}

fn parse_slashed(input: &str, expected: usize) -> Option<Rgb> {
    let mut components = input.split('/');
    let red = parse_component(components.next()?, false)?;
    let green = parse_component(components.next()?, false)?;
    let blue = parse_component(components.next()?, false)?;
    if expected == 4 {
        parse_component(components.next()?, false)?;
    }
    if components.next().is_some() {
        return None;
    }
    Some(Rgb::new(red, green, blue))
}

fn parse_component(input: &str, shift_hash: bool) -> Option<u8> {
    if input.is_empty() || input.len() > 4 || !input.is_ascii() {
        return None;
    }
    let value = u32::from_str_radix(input, 16).ok()?;
    if shift_hash {
        // X11's `#rgb` syntax treats short components as the most significant
        // bits, unlike `rgb:` which scales them. Taking the high byte matches
        // the usual 8-bit rendering of that 16-bit value.
        let shifted = value << ((4 - input.len() as u32) * 4);
        return Some((shifted >> 8) as u8);
    }
    let max = 16u32.checked_pow(input.len() as u32)?.saturating_sub(1);
    Some(scale_to_u8(value, max))
}

fn scale_to_u8(value: u32, max: u32) -> u8 {
    if max == 0 {
        return 0;
    }
    let scaled = (value.saturating_mul(255) + max / 2) / max;
    scaled.min(255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_x11_forms() {
        assert_eq!(Rgb::parse("rgb:11/aa/ff"), Some(Rgb::new(0x11, 0xaa, 0xff)));
        assert_eq!(
            Rgb::parse("rgb:f/ed1/cb23"),
            Some(Rgb::new(0xff, 0xec, 0xca))
        );
        assert_eq!(
            Rgb::parse("rgba:0000/0000/4444/cccc"),
            Some(Rgb::new(0, 0, 0x44))
        );
        assert_eq!(Rgb::parse("#3a7"), Some(Rgb::new(0x30, 0xa0, 0x70)));
        assert_eq!(Rgb::parse("#112233"), Some(Rgb::new(0x11, 0x22, 0x33)));
        assert_eq!(
            Rgb::parse("#123456789abc"),
            Some(Rgb::new(0x12, 0x56, 0x9a))
        );
    }

    #[test]
    fn rejects_malformed_colors() {
        assert_eq!(Rgb::parse(""), None);
        assert_eq!(Rgb::parse("#"), None);
        assert_eq!(Rgb::parse("#12"), None);
        assert_eq!(Rgb::parse("rgb:f/f"), None);
        assert_eq!(Rgb::parse("rgb:f/f/f/f"), None);
        assert_eq!(Rgb::parse("rgb:f//f"), None);
        assert_eq!(Rgb::parse("rgb:fffff/0/0"), None);
        assert_eq!(Rgb::parse("hsl:0/0/0"), None);
    }

    #[test]
    fn infers_theme_from_lightness() {
        let black = Rgb::new(0, 0, 0);
        let white = Rgb::new(255, 255, 255);
        assert_eq!(ThemeMode::infer(Some(white), Some(black)), ThemeMode::Dark);
        assert_eq!(ThemeMode::infer(Some(black), Some(white)), ThemeMode::Light);
        assert_eq!(ThemeMode::infer(None, Some(black)), ThemeMode::Dark);
        assert_eq!(ThemeMode::infer(None, Some(white)), ThemeMode::Light);
        assert_eq!(ThemeMode::infer(Some(white), None), ThemeMode::Unknown);
        assert_eq!(ThemeMode::infer(None, None), ThemeMode::Unknown);
    }
}
