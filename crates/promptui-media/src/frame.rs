//! A validated RGBA frame shared by the media and 3D crates.

use image::{Rgb, RgbImage, Rgba, RgbaImage};
use thiserror::Error;

/// A validated RGBA frame.
///
/// The pixel buffer is row-major and holds exactly `width * height * 4` bytes,
/// four bytes per pixel in `R`, `G`, `B`, `A` order. [`Frame::new`] and the
/// image constructors enforce that invariant; the fields stay public so other
/// crates can inspect and cheaply move the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// RGBA bytes, row-major, exactly `width * height * 4` long.
    pub rgba: Vec<u8>,
}

/// Errors returned when constructing or accessing a [`Frame`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FrameError {
    /// A frame must have a non-zero width and height.
    #[error("frame dimensions must be greater than zero")]
    Empty,
    /// The dimensions cannot be represented as an RGBA buffer on this platform.
    #[error("frame dimensions {width}x{height} are too large")]
    DimensionsTooLarge {
        /// Requested width in pixels.
        width: u32,
        /// Requested height in pixels.
        height: u32,
    },
    /// The supplied buffer does not match the supplied dimensions.
    #[error("RGBA buffer has {actual} bytes, expected {expected} for a {width}x{height} frame")]
    LengthMismatch {
        /// Requested width in pixels.
        width: u32,
        /// Requested height in pixels.
        height: u32,
        /// Required number of RGBA bytes.
        expected: usize,
        /// Supplied number of RGBA bytes.
        actual: usize,
    },
}

impl Frame {
    /// Create a frame from an existing row-major RGBA buffer.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Empty`] for a zero dimension,
    /// [`FrameError::DimensionsTooLarge`] when the buffer length overflows
    /// `usize`, and [`FrameError::LengthMismatch`] when `rgba` has the wrong
    /// length.
    pub fn new(width: u32, height: u32, rgba: impl Into<Vec<u8>>) -> Result<Self, FrameError> {
        if width == 0 || height == 0 {
            return Err(FrameError::Empty);
        }

        let expected = Self::rgba_len(width, height)?;
        let rgba = rgba.into();
        if rgba.len() != expected {
            return Err(FrameError::LengthMismatch {
                width,
                height,
                expected,
                actual: rgba.len(),
            });
        }

        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Create a frame filled with one RGBA color.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Empty`] for a zero dimension and
    /// [`FrameError::DimensionsTooLarge`] when the buffer length overflows
    /// `usize`.
    pub fn filled(width: u32, height: u32, color: [u8; 4]) -> Result<Self, FrameError> {
        if width == 0 || height == 0 {
            return Err(FrameError::Empty);
        }

        let len = Self::rgba_len(width, height)?;
        let mut rgba = vec![0; len];
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&color);
        }

        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Create a frame from an RGB image, setting alpha to opaque.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Empty`] when the image has a zero dimension.
    pub fn from_rgb_image(image: &RgbImage) -> Result<Self, FrameError> {
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Err(FrameError::Empty);
        }

        let mut rgba = Vec::new();
        for pixel in image.pixels() {
            rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
        }
        Self::new(width, height, rgba)
    }

    /// Create a frame from an RGBA image.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Empty`] when the image has a zero dimension.
    pub fn from_rgba_image(image: &RgbaImage) -> Result<Self, FrameError> {
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Err(FrameError::Empty);
        }
        Self::new(width, height, image.as_raw().clone())
    }

    /// The frame's pixel dimensions.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Read one pixel.
    ///
    /// Returns `None` when the coordinate is outside the frame or when the
    /// public `rgba` buffer has been truncated below its declared size.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let index = self.index(x, y)?;
        let slice = self.rgba.get(index..index.checked_add(4)?)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }

    /// Write one pixel.
    ///
    /// Returns `false` when the coordinate is outside the frame or when the
    /// public `rgba` buffer has been truncated below its declared size.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) -> bool {
        let Some(index) = self.index(x, y) else {
            return false;
        };
        let Some(end) = index.checked_add(4) else {
            return false;
        };
        let Some(slice) = self.rgba.get_mut(index..end) else {
            return false;
        };
        slice.copy_from_slice(&rgba);
        true
    }

    /// Convert to an RGB image, discarding the alpha channel.
    ///
    /// Pixels beyond a truncated public `rgba` buffer become transparent black.
    pub fn to_rgb_image(&self) -> RgbImage {
        RgbImage::from_fn(self.width, self.height, |x, y| {
            let [r, g, b, _] = self.pixel(x, y).unwrap_or([0, 0, 0, 0]);
            Rgb([r, g, b])
        })
    }

    /// Convert to an RGBA image.
    ///
    /// Pixels beyond a truncated public `rgba` buffer become transparent black.
    pub fn to_rgba_image(&self) -> RgbaImage {
        RgbaImage::from_fn(self.width, self.height, |x, y| {
            Rgba(self.pixel(x, y).unwrap_or([0, 0, 0, 0]))
        })
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        (y as usize)
            .checked_mul(self.width as usize)?
            .checked_add(x as usize)?
            .checked_mul(4)
    }

    fn rgba_len(width: u32, height: u32) -> Result<usize, FrameError> {
        let len = u128::from(width) * u128::from(height) * 4;
        usize::try_from(len).map_err(|_| FrameError::DimensionsTooLarge { width, height })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_dimensions() {
        assert_eq!(Frame::new(0, 1, Vec::new()), Err(FrameError::Empty));
        assert_eq!(Frame::new(1, 0, Vec::new()), Err(FrameError::Empty));
        assert_eq!(Frame::filled(0, 0, [0, 0, 0, 255]), Err(FrameError::Empty));
    }

    #[test]
    fn rejects_mismatched_buffer_length() {
        let error = Frame::new(2, 2, vec![0; 15]);
        assert_eq!(
            error,
            Err(FrameError::LengthMismatch {
                width: 2,
                height: 2,
                expected: 16,
                actual: 15,
            })
        );
    }

    #[test]
    fn rejects_impossible_dimensions() {
        let error = Frame::new(u32::MAX, u32::MAX, Vec::new());
        assert!(matches!(error, Err(FrameError::DimensionsTooLarge { .. })));
    }

    #[test]
    fn stores_pixels_row_major() {
        let rgba = vec![
            1, 2, 3, 4, //
            5, 6, 7, 8, //
            9, 10, 11, 12, //
            13, 14, 15, 16,
        ];
        let mut frame = match Frame::new(2, 2, rgba) {
            Ok(frame) => frame,
            Err(error) => panic!("valid frame rejected: {error}"),
        };

        assert_eq!(frame.size(), (2, 2));
        assert_eq!(frame.pixel(0, 0), Some([1, 2, 3, 4]));
        assert_eq!(frame.pixel(1, 0), Some([5, 6, 7, 8]));
        assert_eq!(frame.pixel(0, 1), Some([9, 10, 11, 12]));
        assert_eq!(frame.pixel(1, 1), Some([13, 14, 15, 16]));
        assert_eq!(frame.pixel(2, 0), None);
        assert_eq!(frame.pixel(0, 2), None);

        assert!(frame.set_pixel(1, 0, [20, 21, 22, 23]));
        assert_eq!(frame.pixel(1, 0), Some([20, 21, 22, 23]));
        assert!(!frame.set_pixel(2, 0, [0, 0, 0, 0]));
    }

    #[test]
    fn filled_is_uniform() {
        let frame = match Frame::filled(3, 2, [7, 8, 9, 255]) {
            Ok(frame) => frame,
            Err(error) => panic!("valid frame rejected: {error}"),
        };

        assert_eq!(frame.rgba.len(), 3 * 2 * 4);
        for y in 0..2 {
            for x in 0..3 {
                assert_eq!(frame.pixel(x, y), Some([7, 8, 9, 255]));
            }
        }
    }

    #[test]
    fn converts_to_and_from_rgb() {
        let image = RgbImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgb([10, 20, 30])
            } else {
                Rgb([40, 50, 60])
            }
        });
        let frame = match Frame::from_rgb_image(&image) {
            Ok(frame) => frame,
            Err(error) => panic!("valid image rejected: {error}"),
        };
        assert_eq!(frame.pixel(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(frame.to_rgb_image(), image);
    }

    #[test]
    fn converts_to_and_from_rgba() {
        let image = RgbaImage::from_fn(1, 2, |_, y| {
            if y == 0 {
                Rgba([1, 2, 3, 4])
            } else {
                Rgba([5, 6, 7, 8])
            }
        });
        let frame = match Frame::from_rgba_image(&image) {
            Ok(frame) => frame,
            Err(error) => panic!("valid image rejected: {error}"),
        };
        assert_eq!(frame.to_rgba_image(), image);
    }

    #[test]
    fn truncated_public_buffer_does_not_panic() {
        let mut frame = match Frame::new(2, 2, vec![0; 16]) {
            Ok(frame) => frame,
            Err(error) => panic!("valid frame rejected: {error}"),
        };
        frame.rgba.truncate(4);

        assert_eq!(frame.pixel(0, 0), Some([0, 0, 0, 0]));
        assert_eq!(frame.pixel(1, 0), None);
        assert!(!frame.set_pixel(1, 0, [1, 2, 3, 4]));
        assert_eq!(frame.to_rgb_image().dimensions(), (2, 2));
    }
}
