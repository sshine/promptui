//! Small, dependency-free vector and matrix math used by the renderer.

/// A three-component vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Vec3 {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) z: f32,
}

impl Vec3 {
    #[cfg(test)]
    const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    const X: Self = Self {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    const BACK: Self = Self {
        x: 0.0,
        y: 0.0,
        z: -1.0,
    };

    pub(crate) const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub(crate) const fn from_array(value: [f32; 3]) -> Self {
        Self::new(value[0], value[1], value[2])
    }

    pub(crate) fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub(crate) fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    pub(crate) fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub(crate) fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub(crate) fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// Normalizes the vector, returning `fallback` when it has no useful direction.
    pub(crate) fn normalize_or(self, fallback: Self) -> Self {
        let length_squared = self.length_squared();
        if length_squared > 1.0e-12 && length_squared.is_finite() {
            let inverse_length = length_squared.sqrt().recip();
            Self::new(
                self.x * inverse_length,
                self.y * inverse_length,
                self.z * inverse_length,
            )
        } else {
            fallback
        }
    }
}

/// A column-major 4x4 matrix, matching the memory layout expected by WGSL.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    /// Matrix columns in column-major order.
    pub cols: [[f32; 4]; 4],
}

impl Mat4 {
    /// The identity matrix.
    pub const IDENTITY: Self = Self {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// Builds a matrix from columns.
    #[must_use]
    pub const fn from_cols(cols: [[f32; 4]; 4]) -> Self {
        Self { cols }
    }

    /// Returns the matrix as a flat, column-major array suitable for a GPU uniform.
    #[must_use]
    pub fn to_cols_array(self) -> [f32; 16] {
        let [a, b, c, d] = self.cols;
        [
            a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ]
    }

    /// Transforms a four-component vector.
    #[must_use]
    pub fn mul_vec4(self, vector: [f32; 4]) -> [f32; 4] {
        let [x, y, z, w] = vector;
        let [c0, c1, c2, c3] = self.cols;
        [
            c0[0] * x + c1[0] * y + c2[0] * z + c3[0] * w,
            c0[1] * x + c1[1] * y + c2[1] * z + c3[1] * w,
            c0[2] * x + c1[2] * y + c2[2] * z + c3[2] * w,
            c0[3] * x + c1[3] * y + c2[3] * z + c3[3] * w,
        ]
    }

    /// Multiplies two matrices.
    #[must_use]
    pub fn mul_mat4(self, rhs: Self) -> Self {
        let [c0, c1, c2, c3] = rhs.cols;
        Self::from_cols([
            self.mul_vec4(c0),
            self.mul_vec4(c1),
            self.mul_vec4(c2),
            self.mul_vec4(c3),
        ])
    }

    /// Returns `true` when every component is finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.cols
            .iter()
            .flatten()
            .all(|component| component.is_finite())
    }

    /// Builds a right-handed look-at view matrix.
    pub(crate) fn look_at_rh(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        let forward = target.sub(eye).normalize_or(Vec3::BACK);
        let right = forward.cross(up).normalize_or(Vec3::X);
        let true_up = right.cross(forward);

        Self::from_cols([
            [right.x, true_up.x, -forward.x, 0.0],
            [right.y, true_up.y, -forward.y, 0.0],
            [right.z, true_up.z, -forward.z, 0.0],
            [-right.dot(eye), -true_up.dot(eye), forward.dot(eye), 1.0],
        ])
    }

    /// Builds a right-handed perspective projection with a `0..1` depth range (WGSL).
    pub(crate) fn perspective_rh(fov_y_radians: f32, aspect: f32, near: f32, far: f32) -> Self {
        let focal_length = (fov_y_radians * 0.5).tan().recip();
        let depth_range = near - far;

        Self::from_cols([
            [focal_length / aspect, 0.0, 0.0, 0.0],
            [0.0, focal_length, 0.0, 0.0],
            [0.0, 0.0, far / depth_range, -1.0],
            [0.0, 0.0, near * far / depth_range, 0.0],
        ])
    }

    /// Builds a right-handed orthographic projection with a `0..1` depth range (WGSL).
    pub(crate) fn orthographic_rh(vertical_size: f32, aspect: f32, near: f32, far: f32) -> Self {
        let half_height = vertical_size * 0.5;
        let half_width = half_height * aspect;
        let depth_range = near - far;

        Self::from_cols([
            [half_width.recip(), 0.0, 0.0, 0.0],
            [0.0, half_height.recip(), 0.0, 0.0],
            [0.0, 0.0, depth_range.recip(), 0.0],
            [0.0, 0.0, near / depth_range, 1.0],
        ])
    }
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl core::ops::Mul for Mat4 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        self.mul_mat4(rhs)
    }
}

impl core::ops::Mul<[f32; 4]> for Mat4 {
    type Output = [f32; 4];

    fn mul(self, rhs: [f32; 4]) -> Self::Output {
        self.mul_vec4(rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::{Mat4, Vec3};

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1.0e-4,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn identity_leaves_vectors_alone() {
        let vector = [1.0, -2.0, 3.0, 1.0];
        assert_eq!(Mat4::IDENTITY * vector, vector);
    }

    #[test]
    fn matrix_multiplication_is_associative_on_a_sample() {
        let a = Mat4::perspective_rh(1.0, 1.5, 0.1, 100.0);
        let b = Mat4::look_at_rh(
            Vec3::new(2.0, 3.0, 4.0),
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
        );
        let c = Mat4::IDENTITY;
        assert_eq!((a * b) * c, a * (b * c));
    }

    #[test]
    fn look_at_places_the_target_in_front_of_the_camera() {
        let view = Mat4::look_at_rh(
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
        );
        let target = view * [0.0, 0.0, 0.0, 1.0];
        assert_close(target[0], 0.0);
        assert_close(target[1], 0.0);
        assert_close(target[2], -3.0);
        assert_close(target[3], 1.0);
    }

    #[test]
    fn perspective_maps_near_and_far_to_zero_and_one() {
        let projection = Mat4::perspective_rh(60.0_f32.to_radians(), 1.0, 0.1, 100.0);

        let near_clip = projection * [0.0, 0.0, -0.1, 1.0];
        let near_depth = near_clip[2] / near_clip[3];
        assert_close(near_depth, 0.0);

        let far_clip = projection * [0.0, 0.0, -100.0, 1.0];
        let far_depth = far_clip[2] / far_clip[3];
        assert_close(far_depth, 1.0);
    }

    #[test]
    fn perspective_uses_aspect_ratio_for_horizontal_scale() {
        let square = Mat4::perspective_rh(60.0_f32.to_radians(), 1.0, 0.1, 100.0);
        let wide = Mat4::perspective_rh(60.0_f32.to_radians(), 2.0, 0.1, 100.0);
        assert_close(wide.cols[0][0], square.cols[0][0] * 0.5);
        assert_close(wide.cols[1][1], square.cols[1][1]);
    }

    #[test]
    fn orthographic_maps_extents_to_unit_cube() {
        let projection = Mat4::orthographic_rh(2.0, 1.0, 0.1, 100.0);
        let edge = projection * [1.0, 1.0, -0.1, 1.0];
        assert_close(edge[0] / edge[3], 1.0);
        assert_close(edge[1] / edge[3], 1.0);
        assert_close(edge[2] / edge[3], 0.0);
    }

    #[test]
    fn matrix_is_finite_for_normal_parameters() {
        let matrix = Mat4::perspective_rh(1.0, 1.5, 0.1, 100.0);
        assert!(matrix.is_finite());
        assert!(Mat4::IDENTITY.is_finite());
    }
}
