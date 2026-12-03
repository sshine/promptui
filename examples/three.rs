//! Interactive viewer for `promptui-three`.
//!
//! Renders a rotating cube or triangle offscreen with wgpu and displays the RGBA
//! frame through `promptui-media`. Run with:
//!
//! ```text
//! cargo run -p promptui-examples --bin three
//! ```
//!
//! A wgpu adapter is required. Headless machines show the adapter error instead
//! of panicking.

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
use promptui_three::{Camera, Mesh, Scene, Three};

const SCENES: [&str; 2] = ["cube", "triangle"];
const PROJECTIONS: [&str; 2] = ["perspective", "orthographic"];
const PROTOCOLS: [ImageProtocol; 4] = [
    ImageProtocol::Halfblocks,
    ImageProtocol::Sixel,
    ImageProtocol::Kitty,
    ImageProtocol::Iterm2,
];

fn protocol_name(protocol: ImageProtocol) -> &'static str {
    match protocol {
        ImageProtocol::Halfblocks => "halfblocks",
        ImageProtocol::Sixel => "sixel",
        ImageProtocol::Kitty => "kitty",
        ImageProtocol::Iterm2 => "iterm2",
    }
}

fn scene_for(index: usize) -> Scene {
    if index == 1 {
        Scene::from(Mesh::triangle())
    } else {
        Scene::from(Mesh::cube())
    }
}

struct App {
    theme: Theme,
    three: Option<Three>,
    error: Option<String>,
    scene_index: usize,
    scene: Scene,
    projection: usize,
    protocol: usize,
    paused: bool,
    angle: f32,
    frame: u64,
    image: Option<ProtocolImage>,
    state: Option<ProtocolState>,
    should_quit: bool,
}

impl App {
    fn new() -> Self {
        let theme = Theme::default();
        let scene_index = 0;
        let scene = scene_for(scene_index);
        let three = Three::new(320, 200);
        let error = three.as_ref().err().map(ToString::to_string);

        let mut app = Self {
            theme,
            three: three.ok(),
            error,
            scene_index,
            scene,
            projection: 0,
            protocol: 0,
            paused: false,
            angle: 0.7,
            frame: 0,
            image: None,
            state: None,
            should_quit: false,
        };
        app.refresh_or_report();
        app
    }

    fn camera(&self) -> Result<Camera, promptui_three::Error> {
        let radius = if self.scene_index == 1 { 2.2 } else { 3.0 };
        let eye = [self.angle.cos() * radius, 1.6, self.angle.sin() * radius];
        let target = [0.0, 0.0, 0.0];
        let up = [0.0, 1.0, 0.0];

        if self.projection == 1 {
            Camera::orthographic(eye, target, up, 2.4, 0.1, 100.0)
        } else {
            Camera::perspective(eye, target, up, 48.0, 0.1, 100.0)
        }
    }

    fn refresh(&mut self) -> Result<(), Box<dyn Error>> {
        let camera = self.camera()?;
        let Some(three) = self.three.as_mut() else {
            return Ok(());
        };
        let frame = three.render(&self.scene, &camera)?;
        let image = ProtocolImage::from_frame(&frame)?.with_resize(Resize::Fit(None));
        let state = image.state(&PROTOCOLS[self.protocol].picker());
        self.image = Some(image);
        self.state = Some(state);
        self.error = None;
        Ok(())
    }

    fn refresh_or_report(&mut self) {
        if let Err(error) = self.refresh() {
            self.error = Some(error.to_string());
        }
    }

    fn tick(&mut self) {
        if self.paused || self.three.is_none() {
            return;
        }

        self.frame = self.frame.saturating_add(1);
        self.angle += 0.035;
        if self.frame.is_multiple_of(2) {
            self.refresh_or_report();
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char(' ') => self.paused = !self.paused,
            KeyCode::Char('m') => {
                self.scene_index = (self.scene_index + 1) % SCENES.len();
                self.scene = scene_for(self.scene_index);
                self.refresh_or_report();
            }
            KeyCode::Char('o') => {
                self.projection = (self.projection + 1) % PROJECTIONS.len();
                self.refresh_or_report();
            }
            KeyCode::Char('p') => {
                self.protocol = (self.protocol + 1) % PROTOCOLS.len();
                self.refresh_or_report();
            }
            KeyCode::Char(digit @ '1'..='4') => {
                self.protocol = digit as usize - '1' as usize;
                self.refresh_or_report();
            }
            KeyCode::Char('r') => {
                self.angle = 0.7;
                self.frame = 0;
                self.refresh_or_report();
            }
            _ => {}
        }
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(4),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);

        let adapter = self
            .three
            .as_ref()
            .map(|three| three.adapter_info().name.clone())
            .unwrap_or_else(|| "no adapter".to_string());
        let backend = self
            .three
            .as_ref()
            .map(|three| format!("{:?}", three.adapter_info().backend))
            .unwrap_or_else(|| "none".to_string());

        let title = Line::from(vec![
            Span::styled(
                " THREE ",
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                "offscreen wgpu renderer",
                Style::default()
                    .fg(self.theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        let details = Line::from(format!(
            "mesh {}   projection {}   protocol {}   adapter {} / {}   frame {}",
            SCENES[self.scene_index],
            PROJECTIONS[self.projection],
            protocol_name(PROTOCOLS[self.protocol]),
            adapter,
            backend,
            self.frame,
        ));
        let keys =
            Line::from("m mesh   o projection   p/1-4 protocol   space pause   r reset   q quit");

        Paragraph::new(Text::from(vec![title, details, keys]))
            .style(Style::default().fg(self.theme.text_muted))
            .render(header, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(Span::styled(
                format!(" {} ", SCENES[self.scene_index]),
                Style::default().fg(self.theme.primary),
            ));
        let inner = block.inner(body);
        block.render(body, buf);

        if let (Some(image), Some(state)) = (&self.image, &mut self.state) {
            StatefulWidget::render(image, inner, buf, state);
            let label = format!(
                " {} · {} · {:.0}° · {}",
                adapter,
                backend,
                self.angle.to_degrees(),
                if self.paused { "paused" } else { "running" },
            );
            buf.set_stringn(
                inner.x,
                inner.y,
                label,
                inner.width as usize,
                Style::default().fg(self.theme.bg).bg(self.theme.secondary),
            );
        } else {
            let message = self
                .error
                .as_deref()
                .unwrap_or("no wgpu frame is available yet");
            Paragraph::new(Text::from(vec![
                Line::from(Span::styled(
                    " THREE / WEBGPU ",
                    Style::default()
                        .fg(self.theme.bg)
                        .bg(self.theme.secondary)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    message,
                    Style::default().fg(self.theme.warning),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "This example needs a wgpu adapter. Everything else is unchanged.",
                    Style::default().fg(self.theme.text_muted),
                )),
            ]))
            .render(inner, buf);
        }

        let status = if let Some(error) = &self.error {
            Line::from(Span::styled(
                error.as_str(),
                Style::default().fg(self.theme.warning),
            ))
        } else {
            Line::from(Span::styled(
                "Each frame is read back as RGBA and shown through ProtocolImage.",
                Style::default().fg(self.theme.text_muted),
            ))
        };
        Paragraph::new(status).render(footer, buf);
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<(), Box<dyn Error>> {
        loop {
            terminal.draw(|frame| self.draw(frame.area(), frame.buffer_mut()))?;

            if event::poll(Duration::from_millis(33))?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                self.on_key(key);
            }

            self.tick();

            if self.should_quit {
                return Ok(());
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut terminal = ratatui::init();
    let result = {
        let mut app = App::new();
        app.run(&mut terminal)
    };
    ratatui::restore();
    result
}
