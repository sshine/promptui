//! Image and frame widgets for promptui.

/// A validated RGBA frame shared by the media and 3D crates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// RGBA bytes, row-major, exactly `width * height * 4` long.
    pub rgba: Vec<u8>,
}
