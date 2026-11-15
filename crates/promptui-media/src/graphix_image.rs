//! Render an image with [`graphix`] into a ratatui buffer.

use graphix::{Cell, Mode};
use image::{Rgb, RgbImage, RgbaImage};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Color,
    widgets::{StatefulWidget, Widget},
};

use crate::{Frame, MediaError};

/// A graphix-rendered image widget.
///
/// The source image is converted to graphix's 24-bit cell grid at render time
/// with [`graphix::fit_grid`], preserving the image aspect ratio and never
/// exceeding the area passed to [`Widget::render`]. The image can be rebuilt
/// from a [`Frame`] or an [`image::RgbImage`].
#[derive(Debug, Clone)]
pub struct GraphixImage {
    image: RgbImage,
    mode: Mode,
}

impl GraphixImage {
    /// Build a widget from a validated [`Frame`].
    pub fn from_frame(frame: &Frame, mode: Mode) -> Self {
        Self {
            image: frame.to_rgb_image(),
            mode,
        }
    }

    /// Build a widget from an RGB image.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] when the image has a zero dimension.
    pub fn from_rgb_image(image: RgbImage, mode: Mode) -> Result<Self, MediaError> {
        if image.width() == 0 || image.height() == 0 {
            return Err(MediaError::EmptyImage);
        }
        Ok(Self { image, mode })
    }

    /// Build a widget from an RGBA image, discarding the alpha channel.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] when the image has a zero dimension.
    pub fn from_rgba_image(image: &RgbaImage, mode: Mode) -> Result<Self, MediaError> {
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Err(MediaError::EmptyImage);
        }
        let rgb = RgbImage::from_fn(width, height, |x, y| {
            let pixel = image.get_pixel(x, y);
            Rgb([pixel[0], pixel[1], pixel[2]])
        });
        Ok(Self { image: rgb, mode })
    }

    /// The source image.
    pub fn image(&self) -> &RgbImage {
        &self.image
    }

    /// The graphix rendering mode.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Change the graphix rendering mode.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    /// Render the source to a graphix cell grid fitted into `area`.
    ///
    /// Returns an empty grid for an empty area. The grid is at most
    /// `area.width` columns by `area.height` rows.
    pub fn render_cells(&self, area: Rect) -> Vec<Vec<Cell>> {
        if area.is_empty() {
            return Vec::new();
        }
        let (cols, rows) = graphix::fit_grid(
            self.image.width(),
            self.image.height(),
            u32::from(area.width),
            u32::from(area.height),
        );
        graphix::render_cells(&self.image, cols, rows, self.mode)
    }

    /// Render the source and paint it into `buf`.
    pub fn render_into(&self, area: Rect, buf: &mut Buffer) {
        let grid = self.render_cells(area);
        paint_grid(area, buf, &grid);
    }

    fn render_with_state(&self, area: Rect, buf: &mut Buffer, state: &mut GraphixState) {
        if state.area != Some(area) || state.grid.is_empty() {
            state.grid = self.render_cells(area);
            state.area = Some(area);
        }
        paint_grid(area, buf, &state.grid);
    }
}

/// Cache for [`GraphixImage`]'s [`StatefulWidget`] implementation.
///
/// The state remembers the last area and its cell grid, so repeated renders
/// into the same area reuse the graphix conversion. Call [`Self::invalidate`]
/// after changing the image or mode.
#[derive(Debug, Clone, Default)]
pub struct GraphixState {
    area: Option<Rect>,
    grid: Vec<Vec<Cell>>,
}

impl GraphixState {
    /// Create an empty state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop the cached grid.
    pub fn invalidate(&mut self) {
        self.area = None;
        self.grid.clear();
    }

    /// The area the cached grid was rendered for, if any.
    pub fn area(&self) -> Option<Rect> {
        self.area
    }
}

fn paint_grid(area: Rect, buf: &mut Buffer, grid: &[Vec<Cell>]) {
    for (dy, row) in grid.iter().enumerate() {
        for (dx, cell) in row.iter().enumerate() {
            let x = area.x.saturating_add(dx as u16);
            let y = area.y.saturating_add(dy as u16);
            if x >= area.x.saturating_add(area.width) || y >= area.y.saturating_add(area.height) {
                continue;
            }
            let Some(out) = buf.cell_mut((x, y)) else {
                continue;
            };
            let mut encoded = [0; 4];
            out.set_symbol(cell.ch.encode_utf8(&mut encoded));
            out.set_fg(Color::Rgb(cell.fg.r, cell.fg.g, cell.fg.b));
            out.set_bg(Color::Rgb(cell.bg.r, cell.bg.g, cell.bg.b));
        }
    }
}

impl Widget for GraphixImage {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_into(area, buf);
    }
}

impl Widget for &GraphixImage {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_into(area, buf);
    }
}

impl StatefulWidget for GraphixImage {
    type State = GraphixState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        self.render_with_state(area, buf, state);
    }
}

impl StatefulWidget for &GraphixImage {
    type State = GraphixState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        self.render_with_state(area, buf, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_from_fn(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Frame {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&pixel(x, y));
            }
        }
        match Frame::new(width, height, rgba) {
            Ok(frame) => frame,
            Err(error) => panic!("valid frame rejected: {error}"),
        }
    }

    fn rgb(r: u8, g: u8, b: u8) -> graphix::Rgb {
        graphix::Rgb { r, g, b }
    }

    fn render_one_cell(image: &GraphixImage) -> (String, Color, Color) {
        let area = Rect::new(0, 0, 1, 1);
        let mut buf = Buffer::empty(area);
        Widget::render(image, area, &mut buf);
        let cell = &buf[(0, 0)];
        (cell.symbol().to_string(), cell.fg, cell.bg)
    }

    #[test]
    fn shade_cell_matches_graphix() {
        // Left half black, right half white in one cell.
        let frame = frame_from_fn(8, 4, |x, _| {
            if x < 4 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        let image = GraphixImage::from_frame(&frame, Mode::Shade);

        assert_eq!(image.mode(), Mode::Shade);
        assert_eq!(image.render_cells(Rect::new(0, 0, 1, 1))[0][0].ch, '▒');
        assert_eq!(
            render_one_cell(&image),
            (
                "▒".to_string(),
                Color::Rgb(255, 255, 255),
                Color::Rgb(0, 0, 0)
            )
        );
    }

    #[test]
    fn half_block_cell_matches_graphix() {
        // Top half red, bottom half blue in one cell.
        let frame = frame_from_fn(2, 4, |_, y| {
            if y < 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let image = GraphixImage::from_frame(&frame, Mode::HalfBlock);

        let cells = image.render_cells(Rect::new(0, 0, 1, 1));
        assert_eq!(cells[0][0].ch, '▀');
        assert_eq!(cells[0][0].fg, rgb(255, 0, 0));
        assert_eq!(cells[0][0].bg, rgb(0, 0, 255));
        assert_eq!(
            render_one_cell(&image),
            (
                "▀".to_string(),
                Color::Rgb(255, 0, 0),
                Color::Rgb(0, 0, 255)
            )
        );
    }

    #[test]
    fn sextant_cell_matches_graphix() {
        // Left column white, right column black: the left-half block.
        let frame = frame_from_fn(2, 3, |x, _| {
            if x == 0 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        });
        let image = GraphixImage::from_frame(&frame, Mode::Sextant);

        let cells = image.render_cells(Rect::new(0, 0, 1, 1));
        assert_eq!(cells[0][0].ch, '▌');
        assert_eq!(cells[0][0].fg, rgb(255, 255, 255));
        assert_eq!(cells[0][0].bg, rgb(0, 0, 0));
        assert_eq!(
            render_one_cell(&image),
            (
                "▌".to_string(),
                Color::Rgb(255, 255, 255),
                Color::Rgb(0, 0, 0)
            )
        );
    }

    #[test]
    fn braille_cell_matches_graphix() {
        // Left half white, right half black: dots 1, 2, 3 and 7.
        let frame = frame_from_fn(4, 8, |x, _| {
            if x < 2 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        });
        let image = GraphixImage::from_frame(&frame, Mode::Braille);

        let cells = image.render_cells(Rect::new(0, 0, 1, 1));
        assert_eq!(cells[0][0].ch, '⡇');
        assert_eq!(cells[0][0].fg, rgb(255, 255, 255));
        assert_eq!(cells[0][0].bg, rgb(0, 0, 0));
        assert_eq!(
            render_one_cell(&image),
            (
                "⡇".to_string(),
                Color::Rgb(255, 255, 255),
                Color::Rgb(0, 0, 0)
            )
        );
    }

    #[test]
    fn octant_cell_matches_graphix() {
        // Only the second-row left subcell is light: the first octant glyph.
        let frame = frame_from_fn(2, 4, |x, y| {
            if x == 0 && y == 1 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        });
        let image = GraphixImage::from_frame(&frame, Mode::Octant);

        let cells = image.render_cells(Rect::new(0, 0, 1, 1));
        assert_eq!(cells[0][0].ch, '\u{1CD00}');
        assert_eq!(cells[0][0].fg, rgb(255, 255, 255));
        assert_eq!(cells[0][0].bg, rgb(0, 0, 0));
        assert_eq!(
            render_one_cell(&image),
            (
                "\u{1CD00}".to_string(),
                Color::Rgb(255, 255, 255),
                Color::Rgb(0, 0, 0)
            )
        );
    }

    #[test]
    fn fits_wide_image_by_columns() {
        let frame = frame_from_fn(800, 100, |_, _| [9, 9, 9, 255]);
        let image = GraphixImage::from_frame(&frame, Mode::Shade);
        let cells = image.render_cells(Rect::new(0, 0, 80, 24));

        assert_eq!(cells.len(), 5);
        assert!(cells.iter().all(|row| row.len() == 80));
    }

    #[test]
    fn fits_tall_image_by_rows() {
        let frame = frame_from_fn(100, 960, |_, _| [9, 9, 9, 255]);
        let image = GraphixImage::from_frame(&frame, Mode::Shade);
        let cells = image.render_cells(Rect::new(0, 0, 80, 24));

        assert_eq!(cells.len(), 24);
        assert!(cells.iter().all(|row| row.len() == 5));
    }

    #[test]
    fn empty_area_renders_nothing() {
        let frame = frame_from_fn(2, 2, |_, _| [9, 9, 9, 255]);
        let image = GraphixImage::from_frame(&frame, Mode::Shade);

        assert!(image.render_cells(Rect::new(0, 0, 0, 4)).is_empty());
        assert!(image.render_cells(Rect::new(0, 0, 4, 0)).is_empty());
    }

    #[test]
    fn invalid_images_are_rejected() {
        let error = GraphixImage::from_rgb_image(RgbImage::new(0, 0), Mode::Shade);
        assert!(matches!(error, Err(MediaError::EmptyImage)));

        let error = GraphixImage::from_rgba_image(&RgbaImage::new(0, 1), Mode::Shade);
        assert!(matches!(error, Err(MediaError::EmptyImage)));
    }

    #[test]
    fn stateful_render_caches_and_invalidates() {
        let frame = frame_from_fn(8, 4, |x, _| {
            if x < 4 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        let image = GraphixImage::from_frame(&frame, Mode::Shade);
        let area = Rect::new(0, 0, 1, 1);
        let mut state = GraphixState::new();
        let mut buf = Buffer::empty(area);

        StatefulWidget::render(&image, area, &mut buf, &mut state);
        assert_eq!(state.area(), Some(area));
        assert_eq!(buf[(0, 0)].symbol(), "▒");

        let mut second = Buffer::empty(area);
        StatefulWidget::render(&image, area, &mut second, &mut state);
        assert_eq!(second[(0, 0)].symbol(), "▒");

        state.invalidate();
        assert_eq!(state.area(), None);
    }

    #[test]
    fn renders_only_inside_the_area() {
        let frame = frame_from_fn(8, 4, |_, _| [10, 20, 30, 255]);
        let image = GraphixImage::from_frame(&frame, Mode::Shade);
        let area = Rect::new(1, 1, 1, 1);
        let mut buf = Buffer::empty(Rect::new(0, 0, 3, 3));

        Widget::render(&image, area, &mut buf);
        assert_eq!(buf[(0, 0)].symbol(), " ");
        assert_eq!(buf[(1, 1)].symbol(), "█");
        assert_eq!(buf[(2, 2)].symbol(), " ");
    }
}
