//! Triangle meshes and flat scenes.

use bytemuck::{Pod, Zeroable};

use crate::error::Error;

/// A single vertex with a position, color and texture coordinate.
///
/// This type is `repr(C)` and can be uploaded directly to a vertex buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// Position in world space.
    pub position: [f32; 3],
    /// RGBA color, used as a multiplier for the sampled texture.
    pub color: [f32; 4],
    /// Texture coordinate. Only used when the mesh has a texture.
    pub uv: [f32; 2],
}

impl Vertex {
    /// Creates a colored vertex with a zero texture coordinate.
    #[must_use]
    pub const fn new(position: [f32; 3], color: [f32; 4]) -> Self {
        Self {
            position,
            color,
            uv: [0.0, 0.0],
        }
    }

    /// Creates a colored vertex with an explicit texture coordinate.
    #[must_use]
    pub const fn with_uv(position: [f32; 3], color: [f32; 4], uv: [f32; 2]) -> Self {
        Self {
            position,
            color,
            uv,
        }
    }

    fn is_valid(&self) -> bool {
        self.position.iter().all(|value| value.is_finite())
            && self.color.iter().all(|value| value.is_finite())
            && self.uv.iter().all(|value| value.is_finite())
    }
}

/// Tightly packed 8-bit RGBA texture data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    /// Texture width in pixels.
    pub width: u32,
    /// Texture height in pixels.
    pub height: u32,
    /// Row-major RGBA bytes, exactly `width * height * 4` long.
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Creates a texture from tightly packed RGBA data.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidTexture`] if the dimensions are zero or the byte
    /// count does not match `width * height * 4`.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, Error> {
        let texture = Self {
            width,
            height,
            rgba,
        };
        texture.validate()?;
        Ok(texture)
    }

    /// Checks that the texture dimensions and byte count are consistent.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidTexture`] if the dimensions are zero or the byte
    /// count does not match `width * height * 4`.
    pub fn validate(&self) -> Result<(), Error> {
        if self.width == 0 || self.height == 0 {
            return Err(Error::InvalidTexture(
                "width and height must be non-zero".to_owned(),
            ));
        }

        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4));

        match expected {
            Some(expected) if expected == self.rgba.len() => Ok(()),
            _ => Err(Error::InvalidTexture(format!(
                "expected {} RGBA bytes for {}x{}, got {}",
                u64::from(self.width) * u64::from(self.height) * 4,
                self.width,
                self.height,
                self.rgba.len()
            ))),
        }
    }
}

/// An indexed triangle mesh.
///
/// Meshes are intentionally flat: they carry geometry, vertex colors and an
/// optional texture, but no materials, hierarchy or animation.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Vertex data.
    pub vertices: Vec<Vertex>,
    /// Triangle indices into [`Mesh::vertices`]. Must be a multiple of three.
    pub indices: Vec<u32>,
    /// Optional RGBA texture sampled by every triangle.
    pub texture: Option<Texture>,
}

impl Mesh {
    /// Creates and validates a mesh.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidMesh`] if there are no vertices, if the index count
    /// is not a multiple of three, if an index is out of range, or if any vertex
    /// component is not finite.
    pub fn new(vertices: Vec<Vertex>, indices: Vec<u32>) -> Result<Self, Error> {
        let mesh = Self {
            vertices,
            indices,
            texture: None,
        };
        mesh.validate()?;
        Ok(mesh)
    }

    /// Attaches a texture to this mesh.
    #[must_use]
    pub fn with_texture(mut self, texture: Texture) -> Self {
        self.texture = Some(texture);
        self
    }

    /// Revalidates the mesh and its optional texture.
    ///
    /// [`crate::Three::render`] calls this before uploading anything to the GPU.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidMesh`] or [`Error::InvalidTexture`] when the mesh is
    /// not renderable.
    pub fn validate(&self) -> Result<(), Error> {
        if self.vertices.is_empty() {
            return Err(Error::InvalidMesh("mesh has no vertices".to_owned()));
        }

        if self.indices.is_empty() {
            return Err(Error::InvalidMesh("mesh has no indices".to_owned()));
        }

        if !self.indices.len().is_multiple_of(3) {
            return Err(Error::InvalidMesh(format!(
                "index count {} is not a multiple of three",
                self.indices.len()
            )));
        }

        for (index, vertex) in self.vertices.iter().enumerate() {
            if !vertex.is_valid() {
                return Err(Error::InvalidMesh(format!(
                    "vertex {index} contains a non-finite component"
                )));
            }
        }

        for (triangle, indices) in self.indices.as_chunks::<3>().0.iter().enumerate() {
            for &index in indices {
                if index as usize >= self.vertices.len() {
                    return Err(Error::InvalidMesh(format!(
                        "triangle {triangle} references vertex {index}, but the mesh only has {} vertices",
                        self.vertices.len()
                    )));
                }
            }
        }

        if let Some(texture) = &self.texture {
            texture.validate()?;
        }

        Ok(())
    }

    /// A single colored triangle facing the default camera.
    #[must_use]
    pub fn triangle() -> Self {
        Self {
            vertices: vec![
                Vertex::new([-0.6, -0.5, 0.0], [1.0, 0.0, 0.0, 1.0]),
                Vertex::new([0.6, -0.5, 0.0], [0.0, 1.0, 0.0, 1.0]),
                Vertex::new([0.0, 0.6, 0.0], [0.0, 0.0, 1.0, 1.0]),
            ],
            indices: vec![0, 1, 2],
            texture: None,
        }
    }

    /// A unit cube centred on the origin with a different color on each face.
    #[must_use]
    pub fn cube() -> Self {
        let faces: [([[f32; 3]; 4], [f32; 4]); 6] = [
            // Front (+Z): red.
            (
                [
                    [-0.5, -0.5, 0.5],
                    [0.5, -0.5, 0.5],
                    [0.5, 0.5, 0.5],
                    [-0.5, 0.5, 0.5],
                ],
                [1.0, 0.0, 0.0, 1.0],
            ),
            // Back (-Z): green.
            (
                [
                    [0.5, -0.5, -0.5],
                    [-0.5, -0.5, -0.5],
                    [-0.5, 0.5, -0.5],
                    [0.5, 0.5, -0.5],
                ],
                [0.0, 1.0, 0.0, 1.0],
            ),
            // Right (+X): blue.
            (
                [
                    [0.5, -0.5, 0.5],
                    [0.5, -0.5, -0.5],
                    [0.5, 0.5, -0.5],
                    [0.5, 0.5, 0.5],
                ],
                [0.0, 0.0, 1.0, 1.0],
            ),
            // Left (-X): yellow.
            (
                [
                    [-0.5, -0.5, -0.5],
                    [-0.5, -0.5, 0.5],
                    [-0.5, 0.5, 0.5],
                    [-0.5, 0.5, -0.5],
                ],
                [1.0, 1.0, 0.0, 1.0],
            ),
            // Top (+Y): magenta.
            (
                [
                    [-0.5, 0.5, 0.5],
                    [0.5, 0.5, 0.5],
                    [0.5, 0.5, -0.5],
                    [-0.5, 0.5, -0.5],
                ],
                [1.0, 0.0, 1.0, 1.0],
            ),
            // Bottom (-Y): cyan.
            (
                [
                    [-0.5, -0.5, -0.5],
                    [0.5, -0.5, -0.5],
                    [0.5, -0.5, 0.5],
                    [-0.5, -0.5, 0.5],
                ],
                [0.0, 1.0, 1.0, 1.0],
            ),
        ];

        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);

        for (corners, color) in faces {
            let base = vertices.len() as u32;
            for (corner, uv) in
                corners
                    .into_iter()
                    .zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
            {
                vertices.push(Vertex::with_uv(corner, color, uv));
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }

        Self {
            vertices,
            indices,
            texture: None,
        }
    }
}

/// A flat collection of meshes rendered with one camera.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    /// Meshes in draw order.
    pub meshes: Vec<Mesh>,
}

impl Scene {
    /// Creates an empty scene.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a scene containing one mesh.
    #[must_use]
    pub fn from_mesh(mesh: Mesh) -> Self {
        Self { meshes: vec![mesh] }
    }

    /// Appends a mesh.
    pub fn push(&mut self, mesh: Mesh) {
        self.meshes.push(mesh);
    }

    /// Appends a mesh and returns the scene, for chaining.
    #[must_use]
    pub fn with_mesh(mut self, mesh: Mesh) -> Self {
        self.push(mesh);
        self
    }

    /// A scene containing one colored triangle.
    #[must_use]
    pub fn triangle() -> Self {
        Self::from_mesh(Mesh::triangle())
    }

    /// A scene containing one colored cube.
    #[must_use]
    pub fn cube() -> Self {
        Self::from_mesh(Mesh::cube())
    }

    /// Validates every mesh in the scene.
    ///
    /// # Errors
    ///
    /// Returns the first [`Error::InvalidMesh`] or [`Error::InvalidTexture`]
    /// encountered.
    pub fn validate(&self) -> Result<(), Error> {
        for mesh in &self.meshes {
            mesh.validate()?;
        }
        Ok(())
    }
}

impl From<Mesh> for Scene {
    fn from(mesh: Mesh) -> Self {
        Self::from_mesh(mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::{Mesh, Scene, Texture, Vertex};

    #[test]
    fn built_in_triangle_is_valid() {
        let mesh = Mesh::triangle();
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.indices.len(), 3);
        assert!(mesh.validate().is_ok());
    }

    #[test]
    fn built_in_cube_is_valid() {
        let mesh = Mesh::cube();
        assert_eq!(mesh.vertices.len(), 24);
        assert_eq!(mesh.indices.len(), 36);
        assert!(mesh.validate().is_ok());
    }

    #[test]
    fn scene_builders_are_valid() {
        let mut scene = Scene::new();
        scene.push(Mesh::triangle());
        scene.push(Mesh::cube());
        assert_eq!(scene.meshes.len(), 2);
        assert!(scene.validate().is_ok());
        assert_eq!(Scene::from(Mesh::triangle()), Scene::triangle());
    }

    #[test]
    fn out_of_range_index_is_rejected() {
        let mesh = Mesh::new(
            vec![
                Vertex::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
                Vertex::new([1.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
                Vertex::new([0.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
            ],
            vec![0, 1, 3],
        );
        assert!(mesh.is_err());
    }

    #[test]
    fn incomplete_triangle_is_rejected() {
        let mesh = Mesh::new(
            vec![
                Vertex::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
                Vertex::new([1.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
                Vertex::new([0.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
            ],
            vec![0, 1],
        );
        assert!(mesh.is_err());
    }

    #[test]
    fn empty_mesh_is_rejected() {
        assert!(Mesh::new(Vec::new(), Vec::new()).is_err());
    }

    #[test]
    fn non_finite_vertex_is_rejected() {
        let mesh = Mesh::new(
            vec![
                Vertex::new([f32::NAN, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
                Vertex::new([1.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
                Vertex::new([0.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0]),
            ],
            vec![0, 1, 2],
        );
        assert!(mesh.is_err());
    }

    #[test]
    fn invalid_texture_is_rejected() {
        assert!(Texture::new(0, 1, vec![0; 4]).is_err());
        assert!(Texture::new(2, 2, vec![0; 15]).is_err());
        assert!(Texture::new(2, 2, vec![0; 16]).is_ok());

        let texture = match Texture::new(1, 1, vec![255, 255, 255, 255]) {
            Ok(texture) => texture,
            Err(error) => panic!("expected a valid texture: {error}"),
        };
        let mesh = Mesh::triangle().with_texture(texture);
        assert!(mesh.validate().is_ok());
    }

    #[test]
    fn default_scene_is_empty_and_valid() {
        let scene = Scene::default();
        assert!(scene.meshes.is_empty());
        assert!(scene.validate().is_ok());
    }
}
