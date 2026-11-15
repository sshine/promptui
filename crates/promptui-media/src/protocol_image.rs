//! High-resolution terminal image rendering via [`ratatui_image`].

use image::{DynamicImage, RgbImage, RgbaImage};
use ratatui::{
    buffer::Buffer,
    layout::{Rect, Size},
    widgets::StatefulWidget,
};
use ratatui_image::{
    Resize, StatefulImage,
    errors::Errors as ProtocolError,
    picker::{Picker, ProtocolType},
    protocol::{StatefulProtocol, StatefulProtocolType},
};

use crate::{Frame, MediaError};

/// The terminal graphics protocol used for a [`ProtocolImage`].
///
/// This mirrors [`ProtocolType`] but keeps the widget API independent from
/// ratatui-image's internals. Half-blocks need no terminal support; the other
/// protocols must be supported by the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageProtocol {
    /// Unicode half-blocks, the universally supported fallback.
    #[default]
    Halfblocks,
    /// Sixel graphics.
    Sixel,
    /// The Kitty graphics protocol.
    Kitty,
    /// The iTerm2 inline image protocol.
    Iterm2,
}

impl ImageProtocol {
    /// Build a [`Picker`] for this protocol without probing the terminal.
    ///
    /// Half-block rendering works with any font size. For the pixel-based
    /// protocols the returned picker uses ratatui-image's fallback font size;
    /// callers on a real terminal should prefer
    /// [`Picker::from_query_stdio`] and then [`Self::select`].
    pub fn picker(self) -> Picker {
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(self.into());
        picker
    }

    /// Force this protocol on an existing picker.
    pub fn select(self, picker: &mut Picker) {
        picker.set_protocol_type(self.into());
    }
}

impl From<ImageProtocol> for ProtocolType {
    fn from(protocol: ImageProtocol) -> Self {
        match protocol {
            ImageProtocol::Halfblocks => ProtocolType::Halfblocks,
            ImageProtocol::Sixel => ProtocolType::Sixel,
            ImageProtocol::Kitty => ProtocolType::Kitty,
            ImageProtocol::Iterm2 => ProtocolType::Iterm2,
        }
    }
}

impl From<ProtocolType> for ImageProtocol {
    fn from(protocol: ProtocolType) -> Self {
        match protocol {
            ProtocolType::Halfblocks => ImageProtocol::Halfblocks,
            ProtocolType::Sixel => ImageProtocol::Sixel,
            ProtocolType::Kitty => ImageProtocol::Kitty,
            ProtocolType::Iterm2 => ImageProtocol::Iterm2,
        }
    }
}

/// A high-resolution image rendered with a terminal graphics protocol.
///
/// The widget is stateful: [`ProtocolState`] owns the resized and encoded
/// protocol image. Callers supply a [`Picker`] (and therefore the protocol and
/// font size) so this crate never queries the terminal on its own.
///
/// ```no_run
/// use promptui_media::{Frame, ImageProtocol, ProtocolImage, ProtocolState, Resize};
/// use ratatui::{buffer::Buffer, layout::Rect, widgets::StatefulWidget};
///
/// # fn main() -> Result<(), promptui_media::MediaError> {
/// let frame = Frame::filled(16, 16, [20, 40, 60, 255])?;
/// let image = ProtocolImage::from_frame(&frame)?.with_resize(Resize::Fit(None));
/// let picker = ImageProtocol::Halfblocks.picker();
/// let mut state = image.state(&picker);
/// let mut buf = Buffer::empty(Rect::new(0, 0, 4, 2));
/// StatefulWidget::render(&image, Rect::new(0, 0, 4, 2), &mut buf, &mut state);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct ProtocolImage {
    image: DynamicImage,
    resize: Resize,
}

impl ProtocolImage {
    /// Build an image from a validated [`Frame`].
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] for a zero-sized frame.
    pub fn from_frame(frame: &Frame) -> Result<Self, MediaError> {
        Self::from_dynamic_image(frame.to_rgb_image().into())
    }

    /// Build an image from an RGB image.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] when the image has a zero dimension.
    pub fn from_rgb_image(image: RgbImage) -> Result<Self, MediaError> {
        Self::from_dynamic_image(image.into())
    }

    /// Build an image from an RGBA image.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] when the image has a zero dimension.
    pub fn from_rgba_image(image: RgbaImage) -> Result<Self, MediaError> {
        Self::from_dynamic_image(image.into())
    }

    /// Build an image from an already decoded [`DynamicImage`].
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] when the image has a zero dimension.
    pub fn from_dynamic_image(image: DynamicImage) -> Result<Self, MediaError> {
        if image.width() == 0 || image.height() == 0 {
            return Err(MediaError::EmptyImage);
        }
        Ok(Self {
            image,
            resize: Resize::Fit(None),
        })
    }

    /// Set how the image is fitted into the render area.
    pub fn with_resize(mut self, resize: Resize) -> Self {
        self.resize = resize;
        self
    }

    /// The current resize strategy.
    pub fn resize(&self) -> &Resize {
        &self.resize
    }

    /// The source image.
    pub fn image(&self) -> &DynamicImage {
        &self.image
    }

    /// Create the resizing/encoding state for this image.
    ///
    /// The picker decides the protocol and font size. Use
    /// [`ImageProtocol::picker`] to choose a protocol without a terminal query.
    pub fn state(&self, picker: &Picker) -> ProtocolState {
        ProtocolState::from_image(picker, self.image.clone())
    }

    /// Render the image into `buf` using the supplied state.
    pub fn render_into(&self, area: Rect, buf: &mut Buffer, state: &mut ProtocolState) {
        StatefulImage::<StatefulProtocol>::new()
            .resize(self.resize.clone())
            .render(area, buf, &mut state.inner);
    }
}

/// Resizing and encoding state for a [`ProtocolImage`].
///
/// Keep one state per image and reuse it across renders. Resizing and encoding
/// happen during rendering and can block; move this state to a worker thread
/// or use ratatui-image's `ThreadProtocol` for a reactive UI.
pub struct ProtocolState {
    inner: StatefulProtocol,
}

impl ProtocolState {
    /// Create state for `image` using the protocol and font size from `picker`.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError::EmptyImage`] when the image has a zero dimension.
    pub fn new(picker: &Picker, image: DynamicImage) -> Result<Self, MediaError> {
        if image.width() == 0 || image.height() == 0 {
            return Err(MediaError::EmptyImage);
        }
        Ok(Self::from_image(picker, image))
    }

    fn from_image(picker: &Picker, image: DynamicImage) -> Self {
        Self {
            inner: picker.new_resize_protocol(image),
        }
    }

    /// The protocol selected for this state.
    pub fn protocol_type(&self) -> ImageProtocol {
        match self.inner.protocol_type() {
            StatefulProtocolType::Halfblocks(_) => ImageProtocol::Halfblocks,
            StatefulProtocolType::Sixel(_) => ImageProtocol::Sixel,
            StatefulProtocolType::Kitty(_) => ImageProtocol::Kitty,
            StatefulProtocolType::ITerm2(_) => ImageProtocol::Iterm2,
        }
    }

    /// The terminal cell size the image occupies for `resize` in `area`.
    pub fn size_for(&self, resize: &Resize, area: Size) -> Size {
        self.inner.size_for(resize.clone(), area)
    }

    /// The result of the most recent resize/encode operation, if any.
    pub fn last_encoding_result(&mut self) -> Option<Result<(), ProtocolError>> {
        self.inner.last_encoding_result()
    }

    /// The underlying ratatui-image state.
    pub fn inner(&self) -> &StatefulProtocol {
        &self.inner
    }

    /// The underlying ratatui-image state, mutably.
    pub fn inner_mut(&mut self) -> &mut StatefulProtocol {
        &mut self.inner
    }
}

impl StatefulWidget for ProtocolImage {
    type State = ProtocolState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        StatefulImage::<StatefulProtocol>::new()
            .resize(self.resize)
            .render(area, buf, &mut state.inner);
    }
}

impl StatefulWidget for &ProtocolImage {
    type State = ProtocolState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        self.render_into(area, buf, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        let mut rgba = Vec::new();
        for y in 0..8 {
            for _ in 0..4 {
                if y < 4 {
                    rgba.extend_from_slice(&[255, 0, 0, 255]);
                } else {
                    rgba.extend_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        match Frame::new(4, 8, rgba) {
            Ok(frame) => frame,
            Err(error) => panic!("valid frame rejected: {error}"),
        }
    }

    #[test]
    fn protocol_selection_without_terminal_query() {
        assert_eq!(
            ImageProtocol::Halfblocks.picker().protocol_type(),
            ProtocolType::Halfblocks
        );
        assert_eq!(
            ImageProtocol::Sixel.picker().protocol_type(),
            ProtocolType::Sixel
        );
        assert_eq!(
            ImageProtocol::Kitty.picker().protocol_type(),
            ProtocolType::Kitty
        );
        assert_eq!(
            ImageProtocol::Iterm2.picker().protocol_type(),
            ProtocolType::Iterm2
        );

        let mut picker = ImageProtocol::Halfblocks.picker();
        ImageProtocol::Kitty.select(&mut picker);
        assert_eq!(picker.protocol_type(), ProtocolType::Kitty);
    }

    #[test]
    fn state_uses_the_picker_protocol() {
        let picker = ImageProtocol::Halfblocks.picker();
        let image = match ProtocolImage::from_frame(&frame()) {
            Ok(image) => image,
            Err(error) => panic!("valid frame rejected: {error}"),
        };
        let state = image.state(&picker);

        assert_eq!(state.protocol_type(), ImageProtocol::Halfblocks);
    }

    #[test]
    fn fit_size_stays_within_the_area() {
        let picker = ImageProtocol::Halfblocks.picker();
        let image = match ProtocolImage::from_frame(&frame()) {
            Ok(image) => image,
            Err(error) => panic!("valid frame rejected: {error}"),
        };
        let state = image.state(&picker);
        let area = Size::new(20, 10);
        let size = state.size_for(&Resize::Fit(None), area);

        assert!(size.width > 0);
        assert!(size.height > 0);
        assert!(size.width <= area.width);
        assert!(size.height <= area.height);
    }

    #[test]
    fn renders_halfblocks_without_a_real_terminal() {
        let picker = ImageProtocol::Halfblocks.picker();
        let image = match ProtocolImage::from_frame(&frame()) {
            Ok(image) => image,
            Err(error) => panic!("valid frame rejected: {error}"),
        };
        let mut state = image.state(&picker);
        let area = Rect::new(0, 0, 1, 1);
        let mut buf = Buffer::empty(area);

        StatefulWidget::render(&image, area, &mut buf, &mut state);

        // The half-block encoder filters the resized pixels, so compare the
        // dominant channels rather than exact RGB values.
        let (fg_r, _, fg_b) = match buf[(0, 0)].fg {
            ratatui::style::Color::Rgb(r, g, b) => (r, g, b),
            other => panic!("expected an RGB foreground, got {other:?}"),
        };
        let (bg_r, _, bg_b) = match buf[(0, 0)].bg {
            ratatui::style::Color::Rgb(r, g, b) => (r, g, b),
            other => panic!("expected an RGB background, got {other:?}"),
        };

        assert_eq!(buf[(0, 0)].symbol(), "▀");
        assert!(fg_r > fg_b, "foreground should be red-dominant");
        assert!(bg_b > bg_r, "background should be blue-dominant");
    }

    #[test]
    fn empty_images_are_rejected() {
        let error = ProtocolImage::from_rgb_image(RgbImage::new(0, 3));
        assert!(matches!(error, Err(MediaError::EmptyImage)));

        let error = ProtocolImage::from_rgba_image(RgbaImage::new(3, 0));
        assert!(matches!(error, Err(MediaError::EmptyImage)));

        let picker = ImageProtocol::Halfblocks.picker();
        let error = ProtocolState::new(&picker, DynamicImage::new_rgb8(0, 0));
        assert!(matches!(error, Err(MediaError::EmptyImage)));
    }
}
