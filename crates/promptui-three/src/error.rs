//! Errors returned by the offscreen renderer.

/// Something that prevented a frame from being rendered.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The crate was compiled without a wgpu backend for this platform.
    #[error("no wgpu backend is enabled for this target")]
    NoBackend,

    /// No adapter could be obtained, typically because the process is headless.
    #[error("no wgpu adapter is available: {0}")]
    NoAdapter(String),

    /// An adapter was found, but creating a device from it failed.
    #[error("failed to create a wgpu device: {0}")]
    Device(String),

    /// The requested framebuffer size is unusable.
    #[error("invalid render size {width}x{height}: {reason}")]
    InvalidSize {
        /// Requested width in pixels.
        width: u32,
        /// Requested height in pixels.
        height: u32,
        /// Why the size is unusable.
        reason: String,
    },

    /// A mesh is structurally invalid.
    #[error("invalid mesh: {0}")]
    InvalidMesh(String),

    /// A mesh texture is structurally invalid.
    #[error("invalid texture: {0}")]
    InvalidTexture(String),

    /// The camera has invalid parameters.
    #[error("invalid camera: {0}")]
    InvalidCamera(String),

    /// Waiting for the GPU to finish the frame failed.
    #[error("GPU device poll failed: {0}")]
    Poll(String),

    /// Reading pixels back from the GPU failed.
    #[error("GPU readback failed: {0}")]
    Readback(String),
}
