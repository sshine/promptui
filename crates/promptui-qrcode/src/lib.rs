//! QR code widget for promptui.
//!
//! [`QrCode`] encodes a payload with the [`qrcode`] crate, rasterizes the
//! module matrix (including a configurable quiet zone) and paints the matrix
//! directly into a ratatui [`Buffer`] with a local 2x4 block-octant renderer.
//! The qrcode crate's image and SVG renderers are not used.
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

use image::{Rgb, RgbImage};
use promptui_media::Frame;
use qrcode::{Color as ModuleColor, QrCode as EncodedQr};
use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget};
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
/// `(module_count + 2 * quiet_zone) * module_size` pixels per side. Terminal
/// rendering samples that square matrix into 2x4 block-octant subcells, so
/// modules stay square: one terminal cell covers two modules horizontally and
/// four vertically. The top-left corner of the area is used; the grid is
/// shrunk to the largest square that fits.
#[derive(Clone)]
pub struct QrCode {
    payload: Vec<u8>,
    options: QrOptions,
    encoded: EncodedQr,
    matrix: Vec<bool>,
    matrix_width: usize,
    frame: Frame,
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

        Ok(Self {
            payload: payload.to_vec(),
            options,
            encoded,
            matrix,
            matrix_width: raster_width,
            frame,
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

    /// Paint the QR code into `buf`, fitted into `area`.
    ///
    /// The output is the largest square 2x4-subcell grid that fits, anchored
    /// at the top-left of `area`. Dark modules use [`QrColors::dark`] as the
    /// foreground; light modules and the quiet zone use [`QrColors::light`] as
    /// the background.
    pub fn render_into(&self, area: Rect, buf: &mut Buffer) {
        paint_matrix(
            &self.matrix,
            self.matrix_width,
            area,
            buf,
            self.options.colors,
        );
    }
}

impl Widget for QrCode {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_into(area, buf);
    }
}

impl Widget for &QrCode {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_into(area, buf);
    }
}

/// The 2x4 block-octant subcell size for a render area.
///
/// One terminal cell has two subcolumns and four subrows. A square image needs
/// twice as many columns as rows, so the returned grid always satisfies
/// `cols == 2 * rows`. Returns `(0, 0)` when no square grid fits.
fn grid_size(area: Rect) -> (u16, u16) {
    if area.is_empty() {
        return (0, 0);
    }
    let max_subcols = u32::from(area.width) * 2;
    let max_subrows = u32::from(area.height) * 4;
    let side = max_subcols.min(max_subrows) & !3;
    let cols = u16::try_from(side / 2).unwrap_or(0);
    let rows = u16::try_from(side / 4).unwrap_or(0);
    (cols, rows)
}

/// Paint a square module matrix with 2x4 octant subcells.
fn paint_matrix(
    matrix: &[bool],
    matrix_width: usize,
    area: Rect,
    buf: &mut Buffer,
    colors: QrColors,
) {
    let (cols, rows) = grid_size(area);
    if matrix_width == 0 || cols == 0 || rows == 0 {
        return;
    }

    let side = usize::from(cols) * 2;
    let fg = Color::Rgb(colors.dark[0], colors.dark[1], colors.dark[2]);
    let bg = Color::Rgb(colors.light[0], colors.light[1], colors.light[2]);

    for cy in 0..usize::from(rows) {
        for cx in 0..usize::from(cols) {
            let mut bits = 0u8;
            for sub_y in 0..4usize {
                let module_y = (cy * 4 + sub_y) * matrix_width / side;
                for sub_x in 0..2usize {
                    let module_x = (cx * 2 + sub_x) * matrix_width / side;
                    let index = module_y
                        .saturating_mul(matrix_width)
                        .saturating_add(module_x);
                    if matrix.get(index).copied().unwrap_or(false) {
                        bits |= 1 << (sub_y * 2 + sub_x);
                    }
                }
            }

            let x = area.x.saturating_add(u16::try_from(cx).unwrap_or(u16::MAX));
            let y = area.y.saturating_add(u16::try_from(cy).unwrap_or(u16::MAX));
            let Some(cell) = buf.cell_mut((x, y)) else {
                continue;
            };
            let mut encoded = [0; 4];
            cell.set_symbol(octant_char(bits).encode_utf8(&mut encoded));
            cell.set_fg(fg);
            cell.set_bg(bg);
        }
    }
}

/// The sixteen 2x2 quadrant patterns, indexed by the bits
/// `upper-left | upper-right<<1 | lower-left<<2 | lower-right<<3`.
const QUADRANTS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// If the 2x4 pattern collapses to a 2x2 quadrant, return its Block Elements
/// glyph. Octant rendering reuses these rather than encoding them twice.
fn quadrant_char(bits: u8) -> Option<char> {
    let bit = |n: u8| (bits >> n) & 1;
    let uniform = bit(0) == bit(2) && bit(1) == bit(3) && bit(4) == bit(6) && bit(5) == bit(7);
    uniform.then(|| {
        let index = bit(0) | bit(1) << 1 | bit(4) << 2 | bit(5) << 3;
        QUADRANTS[usize::from(index)]
    })
}

/// The ten non-quadrant 2x4 patterns encoded outside the octant block, as
/// `(pattern, glyph)`.
const OCTANT_EXTRAS: [(u8, char); 10] = [
    (0b0000_0001, '\u{1CEA8}'), // top-left cell
    (0b0000_0010, '\u{1CEAB}'), // top-right cell
    (0b0000_0011, '\u{1FB82}'), // top row
    (0b0001_0100, '\u{1FBE6}'), // left middle pair
    (0b0010_1000, '\u{1FBE7}'), // right middle pair
    (0b0011_1111, '\u{1FB85}'), // top three rows
    (0b0100_0000, '\u{1CEA3}'), // bottom-left cell
    (0b1000_0000, '\u{1CEA0}'), // bottom-right cell
    (0b1100_0000, '\u{2582}'),  // bottom row
    (0b1111_1100, '\u{2586}'),  // bottom three rows
];

/// If `bits` is one of the 26 patterns encoded outside the octant block,
/// return the pre-existing glyph.
fn octant_reused(bits: u8) -> Option<char> {
    quadrant_char(bits).or_else(|| {
        OCTANT_EXTRAS
            .iter()
            .find_map(|(pattern, glyph)| (*pattern == bits).then_some(*glyph))
    })
}

/// The glyph for a 2x4 octant pattern (bits 0..=7, row-major).
///
/// The 230 octant glyphs (U+1CD00..=U+1CDE5, Unicode 16.0) run in ascending
/// pattern value, skipping the 26 patterns already encoded as Block Elements
/// or other legacy block glyphs.
fn octant_char(bits: u8) -> char {
    octant_reused(bits).unwrap_or_else(|| {
        let rank = (0..bits)
            .filter(|pattern| octant_reused(*pattern).is_none())
            .count() as u32;
        char::from_u32(0x1CD00 + rank).unwrap_or('█')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn matrix_with(width: usize, dark: &[(usize, usize)]) -> Vec<bool> {
        let mut matrix = vec![false; width * width];
        for (x, y) in dark {
            if let Some(module) = matrix.get_mut(y * width + x) {
                *module = true;
            }
        }
        matrix
    }

    fn paint(matrix: &[bool], width: usize, area: Rect) -> Buffer {
        let mut buf = Buffer::empty(area);
        paint_matrix(matrix, width, area, &mut buf, QrColors::default());
        buf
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
    fn grid_size_keeps_octant_subcells_square() {
        assert_eq!(grid_size(Rect::new(0, 0, 20, 10)), (20, 10));
        assert_eq!(grid_size(Rect::new(0, 0, 10, 10)), (10, 5));
        assert_eq!(grid_size(Rect::new(0, 0, 100, 1)), (2, 1));
        assert_eq!(grid_size(Rect::new(0, 0, 1, 10)), (0, 0));
        assert_eq!(grid_size(Rect::new(0, 0, 0, 10)), (0, 0));
    }

    #[test]
    fn representative_octant_cells() {
        // A 4x4 matrix in a 2x1 area maps each module to one subcell. The
        // first cell covers the left two columns across all four rows.
        let area = Rect::new(0, 0, 2, 1);

        let all_light = paint(&[false; 16], 4, area);
        assert_eq!(all_light[(0, 0)].symbol(), " ");
        assert_eq!(all_light[(0, 0)].fg, Color::Rgb(0, 0, 0));
        assert_eq!(all_light[(0, 0)].bg, Color::Rgb(255, 255, 255));

        let all_dark = paint(&[true; 16], 4, area);
        assert_eq!(all_dark[(0, 0)].symbol(), "█");

        let top_row = paint(&matrix_with(4, &[(0, 0), (1, 0)]), 4, area);
        assert_eq!(top_row[(0, 0)].symbol(), '\u{1FB82}'.to_string()); // upper one quarter

        let left_column = paint(&matrix_with(4, &[(0, 0), (0, 1), (0, 2), (0, 3)]), 4, area);
        assert_eq!(left_column[(0, 0)].symbol(), "▌");

        let top_left = paint(&matrix_with(4, &[(0, 0)]), 4, area);
        assert_eq!(top_left[(0, 0)].symbol(), '\u{1CEA8}'.to_string());

        let bottom_right = paint(&matrix_with(4, &[(3, 3)]), 4, area);
        assert_eq!(bottom_right[(1, 0)].symbol(), '\u{1CEA0}'.to_string());
    }

    #[test]
    fn renders_qr_code_into_the_buffer() {
        let qr = qr(b"OCTANT");
        let area = Rect::new(2, 3, 20, 10);
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 20));

        Widget::render(&qr, area, &mut buf);

        // The top-left cell is inside the quiet zone.
        assert_eq!(buf[(2, 3)].symbol(), " ");
        assert_eq!(buf[(2, 3)].fg, Color::Rgb(0, 0, 0));
        assert_eq!(buf[(2, 3)].bg, Color::Rgb(255, 255, 255));

        let has_full_block = (3..13).any(|y| (2..22).any(|x| buf[(x, y)].symbol() == "█"));
        assert!(has_full_block, "the finder patterns should render dark");

        let mut second = Buffer::empty(Rect::new(0, 0, 30, 20));
        Widget::render(&qr, area, &mut second);
        assert_eq!(buf[(2, 3)].symbol(), second[(2, 3)].symbol());
        assert_eq!(buf[(10, 8)].symbol(), second[(10, 8)].symbol());
        assert_eq!(buf[(10, 8)].fg, second[(10, 8)].fg);
        assert_eq!(buf[(10, 8)].bg, second[(10, 8)].bg);
    }

    #[test]
    fn custom_colors_reach_the_buffer() {
        let colors = QrColors {
            dark: [10, 20, 30],
            light: [200, 210, 220],
        };
        let options = QrOptions {
            colors,
            ..QrOptions::default()
        };
        let qr = qr_with(b"COLOR", options);
        let area = Rect::new(0, 0, 20, 10);
        let mut buf = Buffer::empty(area);

        Widget::render(&qr, area, &mut buf);

        assert_eq!(buf[(0, 0)].fg, Color::Rgb(10, 20, 30));
        assert_eq!(buf[(0, 0)].bg, Color::Rgb(200, 210, 220));
    }
}
