//! Cameras for the offscreen renderer.

use crate::error::Error;
use crate::math::{Mat4, Vec3};

/// How a [`Camera`] projects the scene onto the framebuffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    /// A perspective projection with a vertical field of view in degrees.
    Perspective {
        /// Vertical field of view, in degrees. Must be between 0 and 180.
        fov_y_degrees: f32,
    },
    /// An orthographic projection with a fixed vertical extent in world units.
    Orthographic {
        /// Total visible height in world units.
        vertical_size: f32,
    },
}

/// A camera looking at a scene.
///
/// The aspect ratio is not stored in the camera: [`crate::Three::render`] derives it
/// from the framebuffer size, so resizing the renderer automatically updates the
/// projection.
///
/// # Example
///
/// ```
/// use promptui_three::Camera;
///
/// # fn main() -> Result<(), promptui_three::Error> {
/// let camera = Camera::perspective([0.0, 1.5, 4.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 45.0, 0.1, 100.0)?;
/// let view_projection = camera.view_projection(16.0 / 9.0);
/// assert!(view_projection.is_finite());
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Camera position in world space.
    pub eye: [f32; 3],
    /// Point the camera looks at in world space.
    pub target: [f32; 3],
    /// Up direction used to orient the camera. Must not be parallel to the view direction.
    pub up: [f32; 3],
    /// Kind of projection.
    pub projection: Projection,
    /// Distance to the near clipping plane. Must be positive.
    pub near: f32,
    /// Distance to the far clipping plane. Must be greater than `near`.
    pub far: f32,
}

impl Camera {
    /// Creates a perspective camera.
    ///
    /// `fov_y_degrees` is the vertical field of view. The horizontal field of view
    /// follows from the framebuffer aspect ratio at render time.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidCamera`] if any parameter is non-finite or degenerate.
    pub fn perspective(
        eye: [f32; 3],
        target: [f32; 3],
        up: [f32; 3],
        fov_y_degrees: f32,
        near: f32,
        far: f32,
    ) -> Result<Self, Error> {
        let camera = Self {
            eye,
            target,
            up,
            projection: Projection::Perspective { fov_y_degrees },
            near,
            far,
        };
        camera.validate()?;
        Ok(camera)
    }

    /// Creates an orthographic camera showing `vertical_size` world units vertically.
    ///
    /// The visible width follows from the framebuffer aspect ratio at render time.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidCamera`] if any parameter is non-finite or degenerate.
    pub fn orthographic(
        eye: [f32; 3],
        target: [f32; 3],
        up: [f32; 3],
        vertical_size: f32,
        near: f32,
        far: f32,
    ) -> Result<Self, Error> {
        let camera = Self {
            eye,
            target,
            up,
            projection: Projection::Orthographic { vertical_size },
            near,
            far,
        };
        camera.validate()?;
        Ok(camera)
    }

    /// Checks that the camera can produce a usable view-projection matrix.
    ///
    /// [`crate::Three::render`] calls this before drawing, so an invalid camera
    /// returns [`Error::InvalidCamera`] rather than producing NaNs on the GPU.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidCamera`] if the eye, target and up vectors are
    /// degenerate, if clipping planes are invalid, or if a projection parameter is
    /// out of range.
    pub fn validate(&self) -> Result<(), Error> {
        let eye = Vec3::from_array(self.eye);
        let target = Vec3::from_array(self.target);
        let up = Vec3::from_array(self.up);

        if !(eye.is_finite() && target.is_finite() && up.is_finite()) {
            return Err(Error::InvalidCamera(
                "eye, target and up must be finite".to_owned(),
            ));
        }

        if !(self.near.is_finite() && self.far.is_finite()) {
            return Err(Error::InvalidCamera(
                "near and far must be finite".to_owned(),
            ));
        }

        if self.near <= 0.0 {
            return Err(Error::InvalidCamera("near must be positive".to_owned()));
        }

        if self.far <= self.near {
            return Err(Error::InvalidCamera(
                "far must be greater than near".to_owned(),
            ));
        }

        let forward = target.sub(eye);
        if forward.length_squared() <= 1.0e-12 {
            return Err(Error::InvalidCamera(
                "eye and target must be different".to_owned(),
            ));
        }

        if forward.cross(up).length_squared() <= 1.0e-12 {
            return Err(Error::InvalidCamera(
                "up must not be parallel to the view direction".to_owned(),
            ));
        }

        match self.projection {
            Projection::Perspective { fov_y_degrees } => {
                if !fov_y_degrees.is_finite() || fov_y_degrees <= 0.0 || fov_y_degrees >= 180.0 {
                    return Err(Error::InvalidCamera(
                        "perspective field of view must be between 0 and 180 degrees".to_owned(),
                    ));
                }
            }
            Projection::Orthographic { vertical_size } => {
                if !vertical_size.is_finite() || vertical_size <= 0.0 {
                    return Err(Error::InvalidCamera(
                        "orthographic vertical size must be positive".to_owned(),
                    ));
                }
            }
        }

        Ok(())
    }

    /// Returns the world-to-view matrix.
    #[must_use]
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(
            Vec3::from_array(self.eye),
            Vec3::from_array(self.target),
            Vec3::from_array(self.up),
        )
    }

    /// Returns the view-to-clip matrix for the given framebuffer aspect ratio.
    ///
    /// The projection uses the `0..1` depth range expected by WGSL and wgpu.
    #[must_use]
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };

        match self.projection {
            Projection::Perspective { fov_y_degrees } => {
                Mat4::perspective_rh(fov_y_degrees.to_radians(), aspect, self.near, self.far)
            }
            Projection::Orthographic { vertical_size } => {
                Mat4::orthographic_rh(vertical_size, aspect, self.near, self.far)
            }
        }
    }

    /// Returns the combined clip-space transform for the given aspect ratio.
    #[must_use]
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }
}

impl Default for Camera {
    /// A perspective camera at `(0, 0, 3)` looking at the origin with a 60° field of view.
    fn default() -> Self {
        Self {
            eye: [0.0, 0.0, 3.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            projection: Projection::Perspective {
                fov_y_degrees: 60.0,
            },
            near: 0.1,
            far: 100.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, Projection};

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 2.0e-4,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn default_camera_validates() {
        assert!(Camera::default().validate().is_ok());
    }

    #[test]
    fn perspective_camera_projects_origin_to_the_centre() {
        let camera = Camera::default();
        let clip = camera.view_projection(1.0) * [0.0, 0.0, 0.0, 1.0];
        assert!(clip[3] > 0.0);
        assert_close(clip[0] / clip[3], 0.0);
        assert_close(clip[1] / clip[3], 0.0);
        assert!(clip[2] / clip[3] > 0.0 && clip[2] / clip[3] < 1.0);
    }

    #[test]
    fn aspect_ratio_comes_from_the_framebuffer() {
        let camera = Camera::default();
        let square = camera.view_projection(1.0) * [1.0, 0.0, 0.0, 1.0];
        let wide = camera.view_projection(2.0) * [1.0, 0.0, 0.0, 1.0];
        assert_close(wide[0] / wide[3], square[0] / square[3] * 0.5);
    }

    #[test]
    fn near_and_far_map_to_wgsl_depth_range() {
        let camera = Camera::default();
        let view_projection = camera.view_projection(1.0);

        let near_clip = view_projection * [0.0, 0.0, 3.0 - camera.near, 1.0];
        assert_close(near_clip[2] / near_clip[3], 0.0);

        let far_clip = view_projection * [0.0, 0.0, 3.0 - camera.far, 1.0];
        assert_close(far_clip[2] / far_clip[3], 1.0);
    }

    #[test]
    fn orthographic_projection_has_no_perspective_divide() {
        let camera = Camera::orthographic(
            [0.0, 0.0, 3.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            2.0,
            0.1,
            100.0,
        );
        let camera = match camera {
            Ok(camera) => camera,
            Err(error) => panic!("expected a valid camera: {error}"),
        };
        assert_eq!(
            camera.projection,
            Projection::Orthographic { vertical_size: 2.0 }
        );

        let at_origin = camera.view_projection(1.0) * [0.0, 0.0, 0.0, 1.0];
        let at_edge = camera.view_projection(1.0) * [1.0, 1.0, 0.0, 1.0];
        assert_close(at_origin[0], 0.0);
        assert_close(at_edge[0] / at_edge[3], 1.0);
        assert_close(at_edge[1] / at_edge[3], 1.0);
        assert_close(at_edge[3], 1.0);
    }

    #[test]
    fn invalid_perspective_parameters_are_rejected() {
        assert!(
            Camera::perspective([0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], 0.0, 0.1, 10.0)
                .is_err()
        );
        assert!(
            Camera::perspective([0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], 60.0, 10.0, 1.0)
                .is_err()
        );
    }

    #[test]
    fn degenerate_camera_is_rejected() {
        assert!(Camera::perspective([0.0; 3], [0.0; 3], [0.0, 1.0, 0.0], 60.0, 0.1, 10.0).is_err());
        assert!(
            Camera::perspective([0.0, 0.0, 3.0], [0.0; 3], [0.0, 0.0, 2.0], 60.0, 0.1, 10.0)
                .is_err()
        );
    }

    #[test]
    fn public_fields_are_revalidated_before_rendering() {
        let Ok(mut camera) =
            Camera::perspective([0.0, 0.0, 3.0], [0.0; 3], [0.0, 1.0, 0.0], 60.0, 0.1, 10.0)
        else {
            panic!("expected a valid camera");
        };
        camera.far = 0.0;
        assert!(camera.validate().is_err());
    }
}
