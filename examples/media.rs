//! Interactive gallery for `promptui-media`.
//!
//! Cycles through generated test frames and every terminal graphics protocol the
//! crate exposes. Run with:
//!
//! ```text
//! cargo run -p promptui-examples --bin media
//! ```
//!
//! Half-blocks work everywhere. Sixel, Kitty and iTerm2 only look right in a
//! terminal that supports them.

use std::error::Error;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::DefaultTerminal;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, StatefulWidget, Widget};

use promptui_core::theme::Theme;
use promptui_media::{Frame as MediaFrame, ImageProtocol, ProtocolImage, ProtocolState, Resize};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 200;

const PATTERNS: [&str; 4] = ["gradient", "checker", "rings", "bars"];
const PROTOCOLS: [ImageProtocol; 4] = [
    ImageProtocol::Halfblocks,
    ImageProtocol::Sixel,
    ImageProtocol::Kitty,
    ImageProtocol::Iterm2,
];
const RESIZES: [&str; 3] = ["fit", "crop", "scale"];

fn protocol_name(protocol: ImageProtocol) -> &'static str {
    match protocol {
        ImageProtocol::Halfblocks => "halfblocks",
        ImageProtocol::Sixel => "sixel",
        ImageProtocol::Kitty => "kitty",
        ImageProtocol::Iterm2 => "iterm2",
    }
}

fn resize_for(index: usize) -> Resize {
    match index {
        1 => Resize::Crop(None),
        2 => Resize::Scale(None),
        _ => Resize::Fit(None),
    }
}

fn make_pattern(index: usize) -> Result<MediaFrame, Box<dyn Error>> {
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let fx = x as f32 / (WIDTH - 1) as f32;
            let fy = y as f32 / (HEIGHT - 1) as f32;

            let [r, g, b] = match index {
                0 => [
                    (fx * 255.0) as u8,
                    (fy * 255.0) as u8,
                    ((1.0 - fx) * 200.0 + 30.0) as u8,
                ],
                1 => {
                    let cell = 16;
                    if (x / cell + y / cell).is_multiple_of(2) {
                        [245, 180, 110]
                    } else {
                        [30, 38, 48]
                    }
                }
                2 => {
                    let dx = fx - 0.5;
                    let dy = fy - 0.5;
                    let radius = (dx * dx + dy * dy).sqrt();
                    if ((radius * 28.0) as u32).is_multiple_of(2) {
                        [72, 156, 245]
                    } else if radius < 0.16 {
                        [250, 178, 131]
                    } else {
                        [22, 26, 34]
                    }
                }
                _ => {
                    let bars = [
                        [192, 192, 192],
                        [192, 192, 0],
                        [0, 192, 192],
                        [0, 192, 0],
                        [192, 0, 192],
                        [192, 0, 0],
                        [0, 0, 192],
                        [16, 16, 16],
                    ];
                    if fy > 0.82 {
                        let step = (fx * 7.0) as usize;
                        let level = (step * 36) as u8;
                        [level, level, level]
                    } else {
                        bars[((fx * bars.len() as f32) as usize).min(bars.len() - 1)]
                    }
                }
            };

            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }

    Ok(MediaFrame::new(WIDTH, HEIGHT, rgba)?)
}

struct App {
    theme: Theme,
    pattern: usize,
    protocol: usize,
    resize: usize,
    image: ProtocolImage,
    state: ProtocolState,
    should_quit: bool,
}

impl App {
    fn new() -> Result<Self, Box<dyn Error>> {
        let theme = Theme::default();
        let pattern = 0;
        let protocol = 0;
        let resize = 0;
        let image =
            ProtocolImage::from_frame(&make_pattern(pattern)?)?.with_resize(resize_for(resize));
        let state = image.state(&PROTOCOLS[protocol].picker());

        Ok(Self {
            theme,
            pattern,
            protocol,
            resize,
            image,
            state,
            should_quit: false,
        })
    }

    fn rebuild(&mut self) -> Result<(), Box<dyn Error>> {
        let frame = make_pattern(self.pattern)?;
        let image = ProtocolImage::from_frame(&frame)?.with_resize(resize_for(self.resize));
        let state = image.state(&PROTOCOLS[self.protocol].picker());
        self.image = image;
        self.state = state;
        Ok(())
    }

    fn on_key(&mut self, key: KeyEvent) -> Result<(), Box<dyn Error>> {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('n') | KeyCode::Right => {
                self.pattern = (self.pattern + 1) % PATTERNS.len();
                self.rebuild()?;
            }
            KeyCode::Char('b') | KeyCode::Left => {
                self.pattern = (self.pattern + PATTERNS.len() - 1) % PATTERNS.len();
                self.rebuild()?;
            }
            KeyCode::Char('r') => {
                self.resize = (self.resize + 1) % RESIZES.len();
                self.rebuild()?;
            }
            KeyCode::Char(digit @ '1'..='4') => {
                self.protocol = digit as usize - '1' as usize;
                self.rebuild()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(4),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);

        let title = Line::from(vec![
            Span::styled(
                " MEDIA ",
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.secondary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                "ProtocolImage gallery",
                Style::default()
                    .fg(self.theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        let details = Line::from(format!(
            "pattern {}/{} {}   protocol {}/{} {}   resize {}   source {}x{}",
            self.pattern + 1,
            PATTERNS.len(),
            PATTERNS[self.pattern],
            self.protocol + 1,
            PROTOCOLS.len(),
            protocol_name(PROTOCOLS[self.protocol]),
            RESIZES[self.resize],
            self.image.image().width(),
            self.image.image().height(),
        ));
        let keys =
            Line::from("n/right next pattern   b/left previous   1-4 protocol   r resize   q quit");

        Paragraph::new(Text::from(vec![title, details, keys]))
            .style(Style::default().fg(self.theme.text_muted))
            .render(header, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(Span::styled(
                format!(" {} ", PATTERNS[self.pattern]),
                Style::default().fg(self.theme.primary),
            ));
        let inner = block.inner(body);
        block.render(body, buf);

        if !inner.is_empty() {
            let size = self
                .state
                .size_for(self.image.resize(), Size::new(inner.width, inner.height));
            let hint = format!(
                " cells {}x{} · protocol {} · {} ",
                size.width,
                size.height,
                protocol_name(self.state.protocol_type()),
                RESIZES[self.resize],
            );
            buf.set_stringn(
                inner.x,
                inner.y,
                hint,
                inner.width as usize,
                Style::default().fg(self.theme.bg).bg(self.theme.secondary),
            );

            let image_area = Rect {
                y: inner.y.saturating_add(1),
                height: inner.height.saturating_sub(1),
                ..inner
            };
            StatefulWidget::render(&self.image, image_area, buf, &mut self.state);
        }

        let status = Line::from(Span::styled(
            "Half-blocks are the universal fallback. The other protocols need terminal support.",
            Style::default().fg(self.theme.text_muted),
        ));
        Paragraph::new(status).render(footer, buf);
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<(), Box<dyn Error>> {
        loop {
            terminal.draw(|frame| self.draw(frame.area(), frame.buffer_mut()))?;

            if event::poll(Duration::from_millis(33))?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                self.on_key(key)?;
            }

            if self.should_quit {
                return Ok(());
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut terminal = ratatui::init();
    let result = App::new().and_then(|mut app| app.run(&mut terminal));
    ratatui::restore();
    result
}
