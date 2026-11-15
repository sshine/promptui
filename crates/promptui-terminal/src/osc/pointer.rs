//! OSC 22 mouse pointer shapes.
//!
//! `OSC 22 ; shape ST` selects a pointer shape using CSS cursor names.
//! `OSC 22 ; ST` restores the terminal default. Support varies by terminal;
//! Kitty, for example, implements the interactive subset of these names and
//! ignores names it does not understand.

use super::{OscError, Result};

/// The sequence that restores the terminal's default pointer.
pub const POINTER_RESET: &str = "\x1b]22;\x1b\\";

/// A CSS cursor name understood by OSC 22-aware terminals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointerShape {
    /// Let the terminal choose.
    Auto,
    /// The platform default pointer.
    #[default]
    Default,
    /// Hide the pointer.
    None,
    /// A context-menu pointer.
    ContextMenu,
    /// A help pointer.
    Help,
    /// A link pointer.
    Pointer,
    /// A progress indicator.
    Progress,
    /// A busy indicator.
    Wait,
    /// A cell selection pointer.
    Cell,
    /// A crosshair.
    Crosshair,
    /// A text insertion pointer.
    Text,
    /// A vertical text insertion pointer.
    VerticalText,
    /// An alias or shortcut pointer.
    Alias,
    /// A copy pointer.
    Copy,
    /// A move pointer.
    Move,
    /// A drop forbidden pointer.
    NoDrop,
    /// A generic forbidden pointer.
    NotAllowed,
    /// An open-hand grab pointer.
    Grab,
    /// A closed-hand grabbing pointer.
    Grabbing,
    /// A scroll-all pointer.
    AllScroll,
    /// A column resize pointer.
    ColResize,
    /// A row resize pointer.
    RowResize,
    /// North resize.
    NResize,
    /// East resize.
    EResize,
    /// South resize.
    SResize,
    /// West resize.
    WResize,
    /// North-east resize.
    NeResize,
    /// North-west resize.
    NwResize,
    /// South-east resize.
    SeResize,
    /// South-west resize.
    SwResize,
    /// East-west resize.
    EwResize,
    /// North-south resize.
    NsResize,
    /// North-east/south-west resize.
    NeswResize,
    /// North-west/south-east resize.
    NwseResize,
    /// Zoom in.
    ZoomIn,
    /// Zoom out.
    ZoomOut,
}

impl PointerShape {
    /// The CSS cursor name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Default => "default",
            Self::None => "none",
            Self::ContextMenu => "context-menu",
            Self::Help => "help",
            Self::Pointer => "pointer",
            Self::Progress => "progress",
            Self::Wait => "wait",
            Self::Cell => "cell",
            Self::Crosshair => "crosshair",
            Self::Text => "text",
            Self::VerticalText => "vertical-text",
            Self::Alias => "alias",
            Self::Copy => "copy",
            Self::Move => "move",
            Self::NoDrop => "no-drop",
            Self::NotAllowed => "not-allowed",
            Self::Grab => "grab",
            Self::Grabbing => "grabbing",
            Self::AllScroll => "all-scroll",
            Self::ColResize => "col-resize",
            Self::RowResize => "row-resize",
            Self::NResize => "n-resize",
            Self::EResize => "e-resize",
            Self::SResize => "s-resize",
            Self::WResize => "w-resize",
            Self::NeResize => "ne-resize",
            Self::NwResize => "nw-resize",
            Self::SeResize => "se-resize",
            Self::SwResize => "sw-resize",
            Self::EwResize => "ew-resize",
            Self::NsResize => "ns-resize",
            Self::NeswResize => "nesw-resize",
            Self::NwseResize => "nwse-resize",
            Self::ZoomIn => "zoom-in",
            Self::ZoomOut => "zoom-out",
        }
    }

    /// Parses a CSS cursor name.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "auto" => Self::Auto,
            "default" => Self::Default,
            "none" => Self::None,
            "context-menu" => Self::ContextMenu,
            "help" => Self::Help,
            "pointer" => Self::Pointer,
            "progress" => Self::Progress,
            "wait" => Self::Wait,
            "cell" => Self::Cell,
            "crosshair" => Self::Crosshair,
            "text" => Self::Text,
            "vertical-text" => Self::VerticalText,
            "alias" => Self::Alias,
            "copy" => Self::Copy,
            "move" => Self::Move,
            "no-drop" => Self::NoDrop,
            "not-allowed" => Self::NotAllowed,
            "grab" => Self::Grab,
            "grabbing" => Self::Grabbing,
            "all-scroll" => Self::AllScroll,
            "col-resize" => Self::ColResize,
            "row-resize" => Self::RowResize,
            "n-resize" => Self::NResize,
            "e-resize" => Self::EResize,
            "s-resize" => Self::SResize,
            "w-resize" => Self::WResize,
            "ne-resize" => Self::NeResize,
            "nw-resize" => Self::NwResize,
            "se-resize" => Self::SeResize,
            "sw-resize" => Self::SwResize,
            "ew-resize" => Self::EwResize,
            "ns-resize" => Self::NsResize,
            "nesw-resize" => Self::NeswResize,
            "nwse-resize" => Self::NwseResize,
            "zoom-in" => Self::ZoomIn,
            "zoom-out" => Self::ZoomOut,
            _ => return None,
        })
    }
}

impl std::fmt::Display for PointerShape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Encodes `OSC 22 ; shape ST`.
///
/// ```
/// use promptui_terminal::osc::{PointerShape, pointer_style};
///
/// assert_eq!(pointer_style(PointerShape::Pointer), "\x1b]22;pointer\x1b\\");
/// ```
pub fn pointer_style(shape: PointerShape) -> String {
    let mut sequence = String::with_capacity(shape.as_str().len() + 7);
    sequence.push_str("\x1b]22;");
    sequence.push_str(shape.as_str());
    sequence.push_str("\x1b\\");
    sequence
}

/// Returns the sequence that resets the pointer.
pub const fn pointer_style_reset() -> &'static str {
    POINTER_RESET
}

/// Encodes a custom CSS cursor name after validating it.
///
/// This exists for terminals that support CSS cursor names beyond the
/// [`PointerShape`] list. Only lower-case ASCII letters and `-` are accepted.
pub fn pointer_style_custom(name: &str) -> Result<String> {
    if name.is_empty() {
        return Err(OscError::Empty("pointer shape"));
    }
    if name.len() > 64 {
        return Err(OscError::TooLong("pointer shape"));
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
    {
        return Err(OscError::Invalid(
            "pointer shape",
            "expected lower-case ASCII letters and '-'",
        ));
    }
    let mut sequence = String::with_capacity(name.len() + 7);
    sequence.push_str("\x1b]22;");
    sequence.push_str(name);
    sequence.push_str("\x1b\\");
    Ok(sequence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_all_names() {
        assert_eq!(
            pointer_style(PointerShape::Default),
            "\x1b]22;default\x1b\\"
        );
        assert_eq!(
            pointer_style(PointerShape::VerticalText),
            "\x1b]22;vertical-text\x1b\\"
        );
        assert_eq!(pointer_style_reset(), "\x1b]22;\x1b\\");
        for name in [
            "auto",
            "default",
            "none",
            "context-menu",
            "help",
            "pointer",
            "progress",
            "wait",
            "cell",
            "crosshair",
            "text",
            "vertical-text",
            "alias",
            "copy",
            "move",
            "no-drop",
            "not-allowed",
            "grab",
            "grabbing",
            "all-scroll",
            "col-resize",
            "row-resize",
            "n-resize",
            "e-resize",
            "s-resize",
            "w-resize",
            "ne-resize",
            "nw-resize",
            "se-resize",
            "sw-resize",
            "ew-resize",
            "ns-resize",
            "nesw-resize",
            "nwse-resize",
            "zoom-in",
            "zoom-out",
        ] {
            let shape = PointerShape::parse(name);
            assert!(shape.is_some(), "missing pointer name {name}");
            if let Some(shape) = shape {
                assert_eq!(shape.as_str(), name);
            }
        }
    }

    #[test]
    fn rejects_injection() {
        assert!(pointer_style_custom("pointer;evil").is_err());
        assert!(pointer_style_custom("Pointer").is_err());
        assert!(pointer_style_custom("").is_err());
        assert_eq!(
            pointer_style_custom("my-pointer").as_deref(),
            Ok("\x1b]22;my-pointer\x1b\\")
        );
    }
}
