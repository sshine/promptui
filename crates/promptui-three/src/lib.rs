//! Minimal offscreen [wgpu] renderer for promptui.
//!
//! This crate renders a flat scene of indexed, vertex-colored triangle meshes to
//! a tightly packed RGBA [`promptui_media::Frame`]. The frame can be shown with
//! promptui's GraphixImage or ProtocolImage widgets.
//!
//! It is deliberately not a Three.js scene graph: there are no lights, materials,
//! transforms or animations. The supported surface is a [`Three`] renderer, a
//! [`Camera`], a [`Scene`] of [`Mesh`] values, and the two built-in mesh builders
//! [`Mesh::triangle`] and [`Mesh::cube`].
//!
//! # GPU availability
//!
//! The crate always compiles without a GPU. Creating a renderer needs a wgpu
//! adapter; in a headless CI runner or Nix sandbox [`Three::new`] returns
//! [`Error::NoAdapter`] instead of panicking. Call [`Three::is_available`] to
//! choose a fallback before trying to render.
//!
//! # Example
//!
//! ```no_run
//! use promptui_three::{Camera, Mesh, Scene, Three};
//!
//! # fn main() -> Result<(), promptui_three::Error> {
//! let mut three = Three::new(640, 480)?;
//! let scene = Scene::from(Mesh::cube());
//! let camera = Camera::default();
//! let frame = three.render(&scene, &camera)?;
//!
//! assert_eq!(frame.width, 640);
//! assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
//! # Ok(())
//! # }
//! ```
//!
//! # Limitations
//!
//! - Meshes carry positions, vertex colors, UVs, indices and an optional texture.
//! - Each render uploads mesh geometry and textures; there is no scene cache yet.
//! - There is no anti-aliasing, alpha blending or texture mipmapping.
//! - Texture coordinates are used as-is; no flipping or sampling configuration is
//!   exposed.

mod camera;
mod error;
mod math;
mod mesh;
mod renderer;

pub use camera::{Camera, Projection};
pub use error::Error;
pub use math::Mat4;
pub use mesh::{Mesh, Scene, Texture, Vertex};
pub use renderer::{COLOR_FORMAT, DEPTH_FORMAT, Renderer, Three};
