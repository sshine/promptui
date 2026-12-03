//! Interactive gallery for `promptui-qrcode`.
//!
//! Compares the local block-octant renderer with the same QR code rendered from
//! its raster frame through `promptui-media`. Run with:
//!
//! ```text
//! cargo run -p promptui-examples --bin qrcode
//! ```

use std::error::Error;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::DefaultTerminal;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, StatefulWidget, Widget};

use promptui_core::theme::Theme;
use promptui_media::{ImageProtocol, ProtocolImage, ProtocolState, Resize};
use promptui_qrcode::{EcLevel, QrCode, QrColors, QrOptions};

const PAYLOADS: [(&str, &str); 4] = [
    ("url", "https://promptui.dev/field-lab"),
    ("repo", "https://github.com/sshine/promptui"),
    ("wifi", "WIFI:T:WPA;S:promptui;P:field-lab;;"),
    (
        "text",
        "promptui QR field test: encoding, error correction, quiet zone, module colors, and the local 2x4 octant rasterizer.",
    ),
];

const ECC_LEVELS: [EcLevel; 4] = [EcLevel::L, EcLevel::M, EcLevel::Q, EcLevel::H];

#[derive(Clone, Copy)]
struct Scheme {
    name: &'static str,
    dark: [u8; 3],
    light: [u8; 3],
}

const SCHEMES: [Scheme; 4] = [
    Scheme {
        name: "classic",
        dark: [0, 0, 0],
        light: [255, 255, 255],
    },
    Scheme {
        name: "inverted",
        dark: [245, 245, 240],
        light: [20, 20, 20],
    },
    Scheme {
        name: "blue/gold",
        dark: [24, 48, 96],
        light: [255, 216, 112],
    },
    Scheme {
        name: "terminal",
        dark: [32, 96, 56],
        light: [196, 255, 208],
    },
];

fn make(
    payload: &str,
    options: QrOptions,
) -> Result<(QrCode, ProtocolImage, ProtocolState), Box<dyn Error>> {
    let qr = QrCode::with_options(payload, options)?;
    let image = ProtocolImage::from_frame(qr.frame())?.with_resize(Resize::Fit(None));
    let state = image.state(&ImageProtocol::Halfblocks.picker());
    Ok((qr, image, state))
}

fn square_area(area: Rect) -> Rect {
    if area.is_empty() {
        return Rect::new(area.x, area.y, 0, 0);
    }

    let width = area.width.min(area.height.saturating_mul(2));
    let height = width / 2;
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

struct App {
    theme: Theme,
    payload: usize,
    ecc: usize,
    scheme: usize,
    quiet: bool,
    raster: bool,
    qr: QrCode,
    image: ProtocolImage,
    state: ProtocolState,
    should_quit: bool,
}

impl App {
    fn new() -> Result<Self, Box<dyn Error>> {
        let theme = Theme::default();
        let payload = 0;
        let ecc = 1;
        let scheme = 0;
        let quiet = true;
        let raster = false;
        let (qr, image, state) = make(PAYLOADS[payload].1, options(ecc, quiet, scheme))?;

        Ok(Self {
            theme,
            payload,
            ecc,
            scheme,
            quiet,
            raster,
            qr,
            image,
            state,
            should_quit: false,
        })
    }

    fn rebuild(&mut self) -> Result<(), Box<dyn Error>> {
        let (qr, image, state) = make(
            PAYLOADS[self.payload].1,
            options(self.ecc, self.quiet, self.scheme),
        )?;
        self.qr = qr;
        self.image = image;
        self.state = state;
        Ok(())
    }

    fn on_key(&mut self, key: KeyEvent) -> Result<(), Box<dyn Error>> {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('n') | KeyCode::Right => {
                self.payload = (self.payload + 1) % PAYLOADS.len();
                self.rebuild()?;
            }
            KeyCode::Char('b') | KeyCode::Left => {
                self.payload = (self.payload + PAYLOADS.len() - 1) % PAYLOADS.len();
                self.rebuild()?;
            }
            KeyCode::Char('e') => {
                self.ecc = (self.ecc + 1) % ECC_LEVELS.len();
                self.rebuild()?;
            }
            KeyCode::Char('c') => {
                self.scheme = (self.scheme + 1) % SCHEMES.len();
                self.rebuild()?;
            }
            KeyCode::Char('x') => {
                self.quiet = !self.quiet;
                self.rebuild()?;
            }
            KeyCode::Char('m') => self.raster = !self.raster,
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
                " QRCODE ",
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                "octants, rasters and options",
                Style::default()
                    .fg(self.theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        let details = Line::from(format!(
            "payload {}/{} {}   ecc {:?}   colors {}   quiet zone {}   mode {}",
            self.payload + 1,
            PAYLOADS.len(),
            PAYLOADS[self.payload].0,
            ECC_LEVELS[self.ecc],
            SCHEMES[self.scheme].name,
            if self.quiet { "4 modules" } else { "off" },
            if self.raster { "raster" } else { "octants" },
        ));
        let keys = Line::from(
            "n/right next payload   b/left previous   e ecc   c colors   x quiet   m mode   q quit",
        );

        Paragraph::new(Text::from(vec![title, details, keys]))
            .style(Style::default().fg(self.theme.text_muted))
            .render(header, buf);

        let (qr_area, info_area) = if body.width >= 72 {
            let [left, right] =
                Layout::horizontal([Constraint::Percentage(62), Constraint::Min(24)]).areas(body);
            (left, right)
        } else {
            let [top, bottom] =
                Layout::vertical([Constraint::Min(8), Constraint::Length(9)]).areas(body);
            (top, bottom)
        };

        let square = square_area(qr_area);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(Span::styled(
                " QR ",
                Style::default().fg(self.theme.primary),
            ));
        let inner = block.inner(square);
        block.render(square, buf);

        if !inner.is_empty() {
            if self.raster {
                StatefulWidget::render(&self.image, inner, buf, &mut self.state);
            } else {
                self.qr.render_into(inner, buf);
            }
        }

        let options = self.qr.options();
        let info = Text::from(vec![
            Line::from(Span::styled(
                " ENCODING ",
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.secondary)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(format!("payload   {}", PAYLOADS[self.payload].0)),
            Line::from(format!("version   {:?}", self.qr.version())),
            Line::from(format!(
                "modules   {}x{}",
                self.qr.module_count(),
                self.qr.module_count()
            )),
            Line::from(format!(
                "matrix    {}x{}",
                self.qr.matrix_width(),
                self.qr.matrix_width()
            )),
            Line::from(format!(
                "raster    {}x{}",
                self.qr.frame().width,
                self.qr.frame().height
            )),
            Line::from(format!(
                "ecc       {:?}   quiet {}",
                self.qr.error_correction_level(),
                self.qr.quiet_zone()
            )),
            Line::from(format!(
                "colors    dark {:?} light {:?}",
                options.colors.dark, options.colors.light
            )),
            Line::from(format!(
                "mode      {}",
                if self.raster { "raster" } else { "octants" }
            )),
            Line::from(""),
            Line::from(Span::styled(
                format!("payload: {}", PAYLOADS[self.payload].1),
                Style::default().fg(self.theme.text_muted),
            )),
        ]);
        Paragraph::new(info)
            .style(Style::default().fg(self.theme.text).bg(self.theme.panel_bg))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(self.theme.border))
                    .title(Span::styled(
                        " details ",
                        Style::default().fg(self.theme.secondary),
                    )),
            )
            .render(info_area, buf);

        let status = Line::from(Span::styled(
            "Octant mode needs Unicode 16 glyphs. Press m for the half-block raster.",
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

fn options(ecc: usize, quiet: bool, scheme: usize) -> QrOptions {
    let colors = SCHEMES[scheme];
    QrOptions {
        error_correction_level: ECC_LEVELS[ecc],
        quiet_zone: if quiet { 4 } else { 0 },
        module_size: 4,
        colors: QrColors {
            dark: colors.dark,
            light: colors.light,
        },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut terminal = ratatui::init();
    let result = App::new().and_then(|mut app| app.run(&mut terminal));
    ratatui::restore();
    result
}
