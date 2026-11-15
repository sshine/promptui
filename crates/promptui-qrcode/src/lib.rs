//! QR code widget for promptui.
//!
//! [`QrCode`] encodes a payload with the [`qrcode`] crate, rasterizes the
//! module matrix (including a configurable quiet zone) and renders it through
//! [`promptui_media::GraphixImage`] using graphix's finest [`Mode::Octant`]
//! cell matrix. The qrcode crate's image and SVG renderers are not used.
//!
//! ```no_run
//! use promptui_qrcode::QrCode;
//! use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
//!
//! # fn main() -> Result<(), promptui_qrcode::Error> {
//! let qr = QrCode::new("https://example.com")?;
//! let mut buf = Buffer::empty(Rect::new(0, 0, 20, 10));
//! Widget::render(&qr, Rect::new(0, 0, 20, 10), &mut buf);
//! # Ok(())
//! # }
//! ```

use std::fmt;

use graphix::Mode;
use image::{Rgb, RgbImage};
use promptui_media::{Frame, GraphixImage};
use qrcode::{Color as ModuleColor, QrCode as EncodedQr};
use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
use thiserror::Error;

pub use qrcode::{EcLevel, Version, types::QrError};

/// Dark and light module colors as opaque RGB triplets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrColors {
    /// Color of a dark module.
    pub dark: [u8; 3],
    /// Color of a light module and the quiet zone.
    pub light: [u8; 3],
}

impl Default for QrColors {
    fn default() -> Self {
        Self {
            dark: [0, 0, 0],
            light: [255, 255, 255],
        }
    }
}

/// Layout and encoding options for [`QrCode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrOptions {
    /// Error correction level passed to the encoder.
    pub error_correction_level: EcLevel,
    /// Quiet zone in modules on every side. The QR standard requires 4.
    pub quiet_zone: u16,
    /// Number of raster pixels per module. Must be at least 1.
    pub module_size: u16,
    /// Module colors.
    pub colors: QrColors,
}

impl Default for QrOptions {
    fn default() -> Self {
        Self {
            error_correction_level: EcLevel::M,
            quiet_zone: 4,
            module_size: 4,
            colors: QrColors::default(),
        }
    }
}

/// Errors returned when building a [`QrCode`].
#[derive(Debug, Error)]
pub enum Error {
    /// An empty payload is rejected instead of encoding an empty symbol.
    #[error("QR payload must not be empty")]
    EmptyPayload,
    /// A rasterized module needs at least one pixel.
    #[error("QR module size must be at least 1")]
    ZeroModuleSize,
    /// The matrix or raster dimensions overflow the platform limits.
    #[error("QR code dimensions are too large")]
    DimensionsTooLarge,
    /// The payload cannot be encoded at the requested error correction level.
    #[error(transparent)]
    Encode(#[from] QrError),
    /// The rasterized image could not be turned into a validated frame.
    #[error(transparent)]
    Frame(#[from] promptui_media::FrameError),
}

/// A rendered QR code widget.
///
/// The module matrix includes the quiet zone. The raster frame is square:
/// `(module_count + 2 * quiet_zone) * module_size` pixels per side. Rendering
/// goes through [`GraphixImage`] in [`Mode::Octant`], so each terminal cell
/// carries a 2x4 subcell matrix and the quiet zone is preserved by the image's
/// aspect-ratio fit.
#[derive(Clone)]
pub struct QrCode {
    payload: Vec<u8>,
    options: QrOptions,
    encoded: EncodedQr,
    matrix: Vec<bool>,
    matrix_width: usize,
    frame: Frame,
    image: GraphixImage,
}

impl fmt::Debug for QrCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrCode")
            .field("payload_len", &self.payload.len())
            .field("options", &self.options)
            .field("version", &self.version())
            .field("module_count", &self.module_count())
            .field("matrix_width", &self.matrix_width)
            .finish()
    }
}

impl QrCode {
    /// Encode a payload with [`QrOptions::default`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::EmptyPayload`] for empty input and
    /// [`Error::Encode`] when the payload is too long.
    pub fn new(payload: impl AsRef<[u8]>) -> Result<Self, Error> {
        Self::with_options(payload, QrOptions::default())
    }

    /// Encode a payload at a specific error correction level.
    ///
    /// # Errors
    ///
    /// Returns [`Error::EmptyPayload`] for empty input and
    /// [`Error::Encode`] when the payload is too long for the level.
    pub fn with_error_correction_level(
        payload: impl AsRef<[u8]>,
        error_correction_level: EcLevel,
    ) -> Result<Self, Error> {
        let options = QrOptions {
            error_correction_level,
            ..QrOptions::default()
        };
        Self::with_options(payload, options)
    }

    /// Encode a payload with explicit options.
    ///
    /// # Errors
    ///
    /// Returns [`Error::EmptyPayload`] for empty input,
    /// [`Error::ZeroModuleSize`] when `module_size` is zero,
    /// [`Error::DimensionsTooLarge`] on arithmetic overflow, and
    /// [`Error::Encode`] when the payload cannot be encoded.
    pub fn with_options(payload: impl AsRef<[u8]>, options: QrOptions) -> Result<Self, Error> {
        let payload = payload.as_ref();
        if payload.is_empty() {
            return Err(Error::EmptyPayload);
        }
        if options.module_size == 0 {
            return Err(Error::ZeroModuleSize);
        }

        let encoded =
            EncodedQr::with_error_correction_level(payload, options.error_correction_level)?;
        let module_count = encoded.width();
        let quiet_zone = usize::from(options.quiet_zone);
        let matrix_width = module_count
            .checked_add(quiet_zone.checked_mul(2).ok_or(Error::DimensionsTooLarge)?)
            .ok_or(Error::DimensionsTooLarge)?;
        let matrix_len = matrix_width
            .checked_mul(matrix_width)
            .ok_or(Error::DimensionsTooLarge)?;

        let modules = encoded.to_colors();
        let mut matrix = vec![false; matrix_len];
        for y in 0..module_count {
            for x in 0..module_count {
                let dark = modules
                    .get(y * module_count + x)
                    .is_some_and(|color| *color == ModuleColor::Dark);
                if dark {
                    let index = (y + quiet_zone) * matrix_width + (x + quiet_zone);
                    if let Some(module) = matrix.get_mut(index) {
                        *module = true;
                    }
                }
            }
        }

        let matrix_width = u32::try_from(matrix_width).map_err(|_| Error::DimensionsTooLarge)?;
        let pixels = matrix_width
            .checked_mul(u32::from(options.module_size))
            .ok_or(Error::DimensionsTooLarge)?;
        let module_size = usize::from(options.module_size);
        let dark = Rgb(options.colors.dark);
        let light = Rgb(options.colors.light);
        let raster_width = usize::try_from(matrix_width).map_err(|_| Error::DimensionsTooLarge)?;
        let rgb = RgbImage::from_fn(pixels, pixels, |x, y| {
            let module_x = x as usize / module_size;
            let module_y = y as usize / module_size;
            let index = module_y
                .saturating_mul(raster_width)
                .saturating_add(module_x);
            let is_dark = matrix.get(index).copied().unwrap_or(false);
            if is_dark { dark } else { light }
        });
        let frame = Frame::from_rgb_image(&rgb)?;
        let image = GraphixImage::from_frame(&frame, Mode::Octant);

        Ok(Self {
            payload: payload.to_vec(),
            options,
            encoded,
            matrix,
            matrix_width: raster_width,
            frame,
            image,
        })
    }

    /// The encoded payload.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// The options used to build this code.
    pub fn options(&self) -> QrOptions {
        self.options
    }

    /// The error correction level of the encoded symbol.
    pub fn error_correction_level(&self) -> EcLevel {
        self.encoded.error_correction_level()
    }

    /// The QR version chosen by the encoder.
    pub fn version(&self) -> Version {
        self.encoded.version()
    }

    /// The quiet zone in modules.
    pub fn quiet_zone(&self) -> u16 {
        self.options.quiet_zone
    }

    /// The number of raster pixels per module.
    pub fn module_size(&self) -> u16 {
        self.options.module_size
    }

    /// The module colors.
    pub fn colors(&self) -> QrColors {
        self.options.colors
    }

    /// The number of modules per side, excluding the quiet zone.
    pub fn module_count(&self) -> usize {
        self.encoded.width()
    }

    /// The number of modules per side, including the quiet zone.
    pub fn matrix_width(&self) -> usize {
        self.matrix_width
    }

    /// The row-major matrix including the quiet zone, `true` for dark modules.
    pub fn matrix(&self) -> &[bool] {
        &self.matrix
    }

    /// Read one matrix module, including the quiet zone.
    pub fn module(&self, x: usize, y: usize) -> Option<bool> {
        if x >= self.matrix_width || y >= self.matrix_width {
            return None;
        }
        self.matrix.get(y * self.matrix_width + x).copied()
    }

    /// The rasterized RGBA frame.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// The graphix image used for rendering, always [`Mode::Octant`].
    pub fn graphix_image(&self) -> &GraphixImage {
        &self.image
    }

    /// Render the QR code to a graphix cell grid fitted into `area`.
    pub fn render_cells(&self, area: Rect) -> Vec<Vec<graphix::Cell>> {
        self.image.render_cells(area)
    }
}

impl Widget for QrCode {
    fn render(self, area: Rect, buf: &mut Buffer) {
        Widget::render(&self.image, area, buf);
    }
}

impl Widget for &QrCode {
    fn render(self, area: Rect, buf: &mut Buffer) {
        Widget::render(&self.image, area, buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphix::Rgb as GraphixRgb;

    fn qr(payload: &[u8]) -> QrCode {
        match QrCode::new(payload) {
            Ok(qr) => qr,
            Err(error) => panic!("valid payload rejected: {error}"),
        }
    }

    fn qr_with(payload: &[u8], options: QrOptions) -> QrCode {
        match QrCode::with_options(payload, options) {
            Ok(qr) => qr,
            Err(error) => panic!("valid payload rejected: {error}"),
        }
    }

    #[test]
    fn known_payload_has_expected_module_count() {
        let qr = qr(b"HELLO WORLD");

        assert_eq!(qr.module_count(), 21);
        assert_eq!(qr.version(), Version::Normal(1));
        assert_eq!(qr.error_correction_level(), EcLevel::M);
        assert_eq!(qr.payload(), b"HELLO WORLD");
    }

    #[test]
    fn quiet_zone_surrounds_the_matrix() {
        let qr = qr(b"QUIET");
        let width = qr.matrix_width();
        let quiet = usize::from(qr.quiet_zone());

        assert_eq!(width, qr.module_count() + 2 * quiet);
        for i in 0..width {
            assert_eq!(qr.module(i, 0), Some(false));
            assert_eq!(qr.module(i, width - 1), Some(false));
            assert_eq!(qr.module(0, i), Some(false));
            assert_eq!(qr.module(width - 1, i), Some(false));
        }
    }

    #[test]
    fn quiet_zone_can_be_disabled() {
        let options = QrOptions {
            quiet_zone: 0,
            ..QrOptions::default()
        };
        let qr = qr_with(b"NO PADDING", options);

        assert_eq!(qr.matrix_width(), qr.module_count());
        assert_eq!(qr.frame().width, qr.module_count() as u32 * 4);
    }

    #[test]
    fn output_is_non_empty_and_deterministic() {
        let first = qr(b"deterministic payload");
        let second = qr(b"deterministic payload");

        assert!(!first.frame().rgba.is_empty());
        assert!(!first.matrix().is_empty());
        assert_eq!(first.matrix(), second.matrix());
        assert_eq!(first.frame(), second.frame());
    }

    #[test]
    fn longer_payloads_need_a_larger_symbol() {
        let short = qr(b"hi");
        let long = qr(&[b'x'; 200]);

        assert!(long.module_count() > short.module_count());
        assert!(long.module_count() > 21);
    }

    #[test]
    fn higher_error_correction_needs_at_least_as_many_modules() {
        let payload = vec![b'x'; 200];
        let low = match QrCode::with_error_correction_level(&payload, EcLevel::L) {
            Ok(qr) => qr,
            Err(error) => panic!("valid L payload rejected: {error}"),
        };
        let high = match QrCode::with_error_correction_level(&payload, EcLevel::H) {
            Ok(qr) => qr,
            Err(error) => panic!("valid H payload rejected: {error}"),
        };

        assert_eq!(low.error_correction_level(), EcLevel::L);
        assert_eq!(high.error_correction_level(), EcLevel::H);
        assert!(high.module_count() >= low.module_count());
    }

    #[test]
    fn oversized_payload_is_rejected() {
        let error = QrCode::with_error_correction_level(vec![b'x'; 3000], EcLevel::L);
        assert!(matches!(error, Err(Error::Encode(QrError::DataTooLong))));
    }

    #[test]
    fn empty_input_is_rejected() {
        assert!(matches!(QrCode::new(b""), Err(Error::EmptyPayload)));
    }

    #[test]
    fn zero_module_size_is_rejected() {
        let options = QrOptions {
            module_size: 0,
            ..QrOptions::default()
        };
        assert!(matches!(
            QrCode::with_options(b"x", options),
            Err(Error::ZeroModuleSize)
        ));
    }

    #[test]
    fn module_size_scales_the_frame() {
        let options = QrOptions {
            quiet_zone: 2,
            module_size: 3,
            ..QrOptions::default()
        };
        let qr = qr_with(b"SCALE", options);
        let width = u32::try_from(qr.matrix_width()).unwrap_or(0);

        assert_eq!(qr.frame().width, width * 3);
        assert_eq!(qr.frame().height, width * 3);
        assert_eq!(qr.frame().pixel(0, 0), Some([255, 255, 255, 255]));
    }

    #[test]
    fn custom_colors_reach_the_frame() {
        let colors = QrColors {
            dark: [10, 20, 30],
            light: [200, 210, 220],
        };
        let options = QrOptions {
            colors,
            ..QrOptions::default()
        };
        let qr = qr_with(b"COLOR", options);

        let first_dark = match qr.matrix().iter().position(|dark| *dark) {
            Some(index) => index,
            None => panic!("a QR code must contain dark modules"),
        };
        let x = first_dark % qr.matrix_width();
        let y = first_dark / qr.matrix_width();
        let module_size = usize::from(qr.module_size());
        let pixel_x = u32::try_from(x * module_size + module_size / 2).unwrap_or(0);
        let pixel_y = u32::try_from(y * module_size + module_size / 2).unwrap_or(0);

        assert_eq!(qr.frame().pixel(pixel_x, pixel_y), Some([10, 20, 30, 255]));
        assert_eq!(qr.frame().pixel(0, 0), Some([200, 210, 220, 255]));
    }

    #[test]
    fn renders_through_octant_cells() {
        let qr = qr(b"OCTANT");
        let area = Rect::new(0, 0, 20, 10);

        assert_eq!(qr.graphix_image().mode(), Mode::Octant);

        let cells = qr.render_cells(area);
        assert!(!cells.is_empty());
        assert!(cells.iter().all(|row| !row.is_empty()));

        let mut buf = Buffer::empty(area);
        Widget::render(&qr, area, &mut buf);
        assert_eq!(buf[(0, 0)].symbol(), cells[0][0].ch.to_string());

        let light = GraphixRgb {
            r: 255,
            g: 255,
            b: 255,
        };
        let dark = GraphixRgb { r: 0, g: 0, b: 0 };
        let has_light = cells
            .iter()
            .flatten()
            .any(|cell| cell.fg == light || cell.bg == light);
        let has_dark = cells
            .iter()
            .flatten()
            .any(|cell| cell.fg == dark || cell.bg == dark);
        assert!(has_light, "octant cells should contain light modules");
        assert!(has_dark, "octant cells should contain dark modules");
    }
}
