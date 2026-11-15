//! Image and frame widgets for promptui.
//!
//! The crate exposes three layers:
//!
//! - [`Frame`]: a validated RGBA pixel buffer shared with other promptui
//!   crates, notably the 3D renderer.
//! - [`GraphixImage`]: renders an image as colored Unicode blocks with
//!   [`graphix`] and implements both [`ratatui::widgets::Widget`] and
//!   [`ratatui::widgets::StatefulWidget`].
//! - [`ProtocolImage`]: renders at full terminal resolution through a
//!   graphics protocol (Sixel, Kitty, iTerm2) or half-blocks using
//!   [`ratatui_image`]. It requires a caller-provided
//!   [`ratatui_image::picker::Picker`] and [`ProtocolState`], so it never
//!   probes the terminal itself.

pub mod frame;
pub mod graphix_image;
pub mod protocol_image;

pub use frame::{Frame, FrameError};
pub use graphix::Mode;
pub use graphix_image::{GraphixImage, GraphixState};
pub use protocol_image::{ImageProtocol, ProtocolImage, ProtocolState};
pub use ratatui_image::{
    FontSize, Resize,
    errors::Errors as ProtocolError,
    picker::{Picker, ProtocolType},
};

use thiserror::Error;

/// Errors returned by the media widgets.
#[derive(Debug, Error)]
pub enum MediaError {
    /// The frame is not internally consistent.
    #[error(transparent)]
    Frame(#[from] FrameError),
    /// The source image has a zero width or height.
    #[error("image dimensions must be greater than zero")]
    EmptyImage,
}
