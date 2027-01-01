//! A field-lab dashboard for the 0.2.0 widgets.
//!
//! This example is intentionally not a chat client. It is a control deck that
//! cycles through the new rendering, editing, terminal and 3D surfaces:
//!
//! - Markdown streaming with tables, math, code fences and an inline hook
//! - tree-sitter highlighted Code and Diff views
//! - a QR code rendered with the local octant renderer
//! - an embedded vt100 terminal
//! - a minimal wgpu render of a cube, shown through `ProtocolImage`
//! - terminal capability detection
//! - layered keymap help, leader sequences and pending sequences
//! - shared animation clock, follow-tail ScrollBox and StreamingText
//! - TextField selection, atomic extmarks and mouse clicks

use std::error::Error;
use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, KeyboardEnhancementFlags,
    MouseButton as CrosstermMouseButton, MouseEvent as CrosstermMouseEvent, MouseEventKind,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use futures::{FutureExt, StreamExt};
use ratatui::DefaultTerminal;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, StatefulWidget, Widget};

use promptui_code::{
    Code, CodeState, Diff, DiffState, DiffTheme, DiffView, SyntaxTheme, TextPosition, TextSelection,
};
use promptui_core::animation::AnimationSystem;
use promptui_core::input::{ClickKind, Input, MouseEvent as CoreMouseEvent};
use promptui_core::scroll::{MAX_EVENTS_PER_BATCH, ScrollAccumulator, WheelDirection};
use promptui_core::selection::Position;
use promptui_core::theme::Theme;
use promptui_core::widgets::padding::Padding;
use promptui_core::widgets::scroll_box::{ScrollBox, Scrollable};
use promptui_core::widgets::spinner::{Spinner, SpinnerStyle};
use promptui_core::widgets::status_bar::StatusBar;
use promptui_core::widgets::streaming_text::StreamingText;
use promptui_core::widgets::text_field::{TextField, TextFieldAction};
use promptui_core::widgets::word_wrap::wrap_lines;
use promptui_embedded_terminal::{EmbeddedTerminal, TerminalState};
use promptui_keymap::{KeyResult, Keymap};
use promptui_markdown::{Markdown, MarkdownState};
use promptui_media::{ImageProtocol, ProtocolImage, ProtocolState};
use promptui_qrcode::QrCode;
use promptui_terminal::{Capabilities, detect_from_env, queries};
use promptui_three::{Camera, Mesh, Scene, Three};

const MARKDOWN_DOC: &str = r#"# FIELD LAB / 03

A **live** demonstration of the 0.2.0 controls. This pane streams CommonMark
and GFM, including tables, task lists, code fences and inline math.

> The only stable output is the shape of the experiment.

## Checklist

- [x] shared animation clock
- [x] follow-tail scrolling
- [x] selection and atomic extmarks
- [ ] stop pressing every key at once

## Table

| surface | backend | status |
| --- | --- | --- |
| markdown | pulldown-cmark | streaming |
| code | tree-sitter | highlighted |
| image | ratatui-image | protocol |
| qr | local octants | ready |

## Code fence

```rust
pub fn pulse(clock: &mut AnimationSystem) -> Tick {
    let tick = clock.tick();
    tracing::debug!(frame = tick.frame(), "lab pulse");
    tick
}
```

## Math

Inline math like $E = mc^2$ is parsed when math mode is enabled. Display math:

$$
\sum_{i=1}^{n} i = \frac{n(n+1)}{2}
$$

A clickable-looking token: @mission-control. The inline hook turns it into a
link target without changing the parser.

---

*Use F1 as a leader key. Try `F1 m`, `F1 c`, `F1 t`, or direct `Ctrl+1` ... `Ctrl+9`.*
"#;

const CODE_SNIPPET: &str = r#"use promptui_core::animation::{AnimationSystem, Tick};

pub struct Lab {
    clock: AnimationSystem,
    frame: u64,
}

impl Lab {
    pub fn new() -> Self {
        Self {
            clock: AnimationSystem::new(),
            frame: 0,
        }
    }

    pub fn pulse(&mut self) -> Tick {
        let tick = self.clock.tick();
        self.frame = tick.frame();
        tick
    }
}
"#;

const DIFF_OLD: &str = r#"pub struct Lab {
    clock: Instant,
    frame: u64,
}

impl Lab {
    pub fn pulse(&mut self) -> u64 {
        self.frame
    }
}
"#;

const DIFF_NEW: &str = r#"use promptui_core::animation::{AnimationSystem, Tick};

pub struct Lab {
    clock: AnimationSystem,
    frame: u64,
}

impl Lab {
    pub fn pulse(&mut self) -> Tick {
        let tick = self.clock.tick();
        self.frame = tick.frame();
        tick
    }
}
"#;

const BOOT_LINES: &[&str] = &[
    "\x1b[36mfield-lab\x1b[0m tty0: link established\r\n",
    "\x1b[32mok\x1b[0m  animation clock mounted\r\n",
    "\x1b[32mok\x1b[0m  scroll anchor armed\r\n",
    "\x1b[33mwarn\x1b[0m  three-dimension adapter probing...\r\n",
    "\x1b[32mok\x1b[0m  markdown stream committed\r\n",
    "\x1b[35mnote\x1b[0m  press F1 then k for keymap help\r\n",
];

const TICKER_LINES: &[&str] = &[
    "telemetry: frame budget is a polite suggestion",
    "telemetry: the scroll anchor remembers where you were",
    "telemetry: sixel, kitty, and iterm2 walk into a bar",
    "telemetry: the cube is doing its best",
    "telemetry: octants are just very small tiles",
    "telemetry: selection is a range with opinions",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Markdown,
    Code,
    Diff,
    Qr,
    Terminal,
    Three,
    Capabilities,
    Keymap,
    Telemetry,
}

impl Tab {
    const ALL: [Self; 9] = [
        Self::Markdown,
        Self::Code,
        Self::Diff,
        Self::Qr,
        Self::Terminal,
        Self::Three,
        Self::Capabilities,
        Self::Keymap,
        Self::Telemetry,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Code => "Code",
            Self::Diff => "Diff",
            Self::Qr => "QR",
            Self::Terminal => "Terminal",
            Self::Three => "Three",
            Self::Capabilities => "Capabilities",
            Self::Keymap => "Keymap",
            Self::Telemetry => "Telemetry",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Markdown => "F1 m · Ctrl+1 · streaming GFM",
            Self::Code => "F1 c · Ctrl+2 · tree-sitter",
            Self::Diff => "F1 d · Ctrl+3 · Ctrl+D view",
            Self::Qr => "F1 q · Ctrl+4 · local octants",
            Self::Terminal => "F1 t · Ctrl+5 · vt100",
            Self::Three => "F1 3 · Ctrl+6 · wgpu",
            Self::Capabilities => "F1 p · Ctrl+7 · OSC probe",
            Self::Keymap => "F1 k · Ctrl+8 · leader help",
            Self::Telemetry => "F1 l · Ctrl+9 · follow tail",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0)
    }

    fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    fn previous(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

struct LogContent {
    lines: Vec<String>,
    style: Style,
    blank: Style,
}

impl LogContent {
    fn new(theme: Theme) -> Self {
        Self {
            lines: Vec::new(),
            style: Style::default().fg(theme.text).bg(theme.panel_bg),
            blank: Style::default().bg(theme.panel_bg),
        }
    }

    fn push(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
        if self.lines.len() > 200 {
            self.lines.remove(0);
        }
    }

    fn rows(&self, width: u16) -> Vec<String> {
        let width = width.max(1);
        let mut rows = Vec::new();
        for line in &self.lines {
            let ranges = wrap_lines(line, width);
            if ranges.is_empty() {
                rows.push(String::new());
            } else {
                for (start, end) in ranges {
                    rows.push(line.get(start..end).unwrap_or("").to_string());
                }
            }
        }
        rows
    }
}

impl Scrollable for LogContent {
    fn content_height(&self, width: u16) -> u16 {
        self.rows(width).len().min(u16::MAX as usize) as u16
    }

    fn render_scrolled(&self, area: Rect, buf: &mut Buffer, scroll_offset: u16) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ");
                    cell.set_style(self.blank);
                }
            }
        }
        let rows = self.rows(area.width);
        let viewport = area.height as usize;
        let start = rows
            .len()
            .saturating_sub(viewport.saturating_add(scroll_offset as usize));
        for (index, row) in rows.iter().skip(start).take(viewport).enumerate() {
            let y = area.y + index as u16;
            buf.set_stringn(area.x, y, row, area.width as usize, self.style);
        }
    }
}

struct App {
    theme: Theme,
    clock: AnimationSystem,
    spinner: Spinner,
    status_bar: StatusBar,
    input: TextField,
    input_area: Rect,
    keymap: Keymap<&'static str>,
    tab: Tab,

    markdown: Markdown,
    markdown_state: MarkdownState,
    markdown_chars: Vec<char>,
    markdown_pos: usize,
    math: bool,
    conceal: bool,

    code: Code,
    code_state: CodeState,
    diff: Diff,
    diff_state: DiffState,
    diff_split: bool,

    qr: QrCode,

    terminal: EmbeddedTerminal,
    terminal_state: TerminalState,
    boot_index: usize,

    telemetry: LogContent,
    telemetry_scroll: ScrollBox,
    ticker: StreamingText,
    ticker_index: usize,

    caps: Capabilities,
    probe_len: usize,

    three: Option<Three>,
    three_error: Option<String>,
    three_scene: Scene,
    three_image: Option<ProtocolImage>,
    three_state: Option<ProtocolState>,

    tick_count: u64,
    last_click: Option<(Instant, u16, u16, u8)>,
    scroll_accumulator: ScrollAccumulator,
    last_action: String,
    should_quit: bool,
}

impl App {
    fn new() -> Result<Self, Box<dyn Error>> {
        let theme = Theme::default();
        let caps = detect_from_env();
        let probe_len = queries().len();

        let mut input = TextField::new(theme);
        input.set_padding(Padding::symmetric(1, 0));
        input.set_max_height(5);
        let seed = "inspect @mission-control --trace";
        input.insert_str(seed);
        if let Some(start) = seed.find("@mission-control") {
            let start = seed[..start].chars().count();
            let end = start + "@mission-control".chars().count();
            input.add_atomic_extmark(Position::new(0, start), Position::new(0, end));
            input.add_extmark_with_style(
                Position::new(0, 0),
                Position::new(0, "inspect".chars().count()),
                promptui_core::selection::ExtmarkKind::Span,
                Some(
                    Style::default()
                        .fg(theme.primary)
                        .add_modifier(Modifier::BOLD),
                ),
            );
        }

        let mut status_bar = StatusBar::new(theme, 128_000);
        status_bar.set_padding(Padding::symmetric(1, 0));
        if let Ok(cwd) = std::env::current_dir() {
            status_bar.set_cwd(cwd.display().to_string());
        }
        status_bar.set_latency_ms(28);

        let code = Code::new(CODE_SNIPPET)
            .with_filetype("rust")
            .with_line_numbers(true)
            .with_wrap(false)
            .with_theme(SyntaxTheme::from_theme(theme))
            .with_selection(Some(TextSelection::new(
                TextPosition::new(1, 0),
                TextPosition::new(4, 18),
            )));

        let diff = Diff::new(DIFF_OLD, DIFF_NEW)
            .with_view(DiffView::Unified)
            .with_line_numbers(true)
            .with_context(2)
            .with_theme(DiffTheme::from_theme(theme));

        let mut terminal = EmbeddedTerminal::with_scrollback(18, 80, 400);
        terminal.feed(b"\x1b[?25l\x1b[36mfield-lab\x1b[0m console ready\r\n");

        let mut telemetry = LogContent::new(theme);
        telemetry.push("telemetry channel open");
        telemetry.push("scroll wheel or F5/F6 moves the active pane");

        let mut ticker = StreamingText::new(theme);
        ticker.set_padding(Padding::uniform(0));
        ticker.push_str(TICKER_LINES[0]);
        ticker.finish();

        let (three, three_error, three_image, three_state) = Self::init_three(&theme);
        let mut last_action = String::from("F1 is the leader key · Ctrl+Q quits");
        if three.is_none() {
            last_action = format!(
                "wgpu unavailable: {}",
                three_error.as_deref().unwrap_or("unknown adapter error")
            );
        }

        Ok(Self {
            theme,
            clock: AnimationSystem::new(),
            spinner: {
                let mut spinner = Spinner::new(SpinnerStyle::MOON_PHASES);
                spinner.start();
                spinner
            },
            status_bar,
            input,
            input_area: Rect::default(),
            keymap: Self::build_keymap()?,
            tab: Tab::Markdown,
            markdown: Self::make_markdown(&theme, false, false),
            markdown_state: {
                let mut state = MarkdownState::new();
                state.scroll_to_bottom();
                state
            },
            markdown_chars: MARKDOWN_DOC.chars().collect(),
            markdown_pos: 0,
            math: false,
            conceal: false,
            code,
            code_state: CodeState::new(),
            diff,
            diff_state: DiffState::new(),
            diff_split: false,
            qr: QrCode::new("https://promptui.dev/field-lab")?,
            terminal,
            terminal_state: TerminalState::new(),
            boot_index: 0,
            telemetry,
            telemetry_scroll: ScrollBox::new(),
            ticker,
            ticker_index: 1,
            caps,
            probe_len,
            three,
            three_error,
            three_scene: Scene::from(Mesh::cube()),
            three_image,
            three_state,
            tick_count: 0,
            last_click: None,
            scroll_accumulator: ScrollAccumulator::new(),
            last_action,
            should_quit: false,
        })
    }

    fn make_markdown(theme: &Theme, math: bool, conceal: bool) -> Markdown {
        let mut style = promptui_markdown::MarkdownStyle {
            background: Style::default().bg(theme.panel_bg),
            syntax: SyntaxTheme::from_theme(*theme),
            ..Default::default()
        };
        style.link = Style::default()
            .fg(theme.secondary)
            .add_modifier(Modifier::UNDERLINED);
        style.code = Style::default().fg(theme.success).bg(theme.element_bg);

        Markdown::new()
            .with_streaming(true)
            .with_math(math)
            .with_conceal(conceal)
            .with_style(style)
            .with_inline_hook(|inline| {
                if inline.text.contains("@mission-control") {
                    inline.target = Some("https://promptui.dev/field-lab".to_string());
                    inline.style.link = true;
                    inline.style.strong = true;
                }
            })
    }

    fn init_three(
        theme: &Theme,
    ) -> (
        Option<Three>,
        Option<String>,
        Option<ProtocolImage>,
        Option<ProtocolState>,
    ) {
        let mut three = match Three::new(180, 120) {
            Ok(three) => three,
            Err(error) => return (None, Some(error.to_string()), None, None),
        };
        let scene = Scene::from(Mesh::cube());
        let camera = Camera::default();
        let frame = match three.render(&scene, &camera) {
            Ok(frame) => frame,
            Err(error) => return (Some(three), Some(error.to_string()), None, None),
        };
        let image = match ProtocolImage::from_frame(&frame) {
            Ok(mut image) => {
                image = image.with_resize(promptui_media::Resize::Fit(None));
                image
            }
            Err(error) => return (Some(three), Some(error.to_string()), None, None),
        };
        let picker = ImageProtocol::Halfblocks.picker();
        let state = image.state(&picker);
        let _ = theme;
        (Some(three), None, Some(image), Some(state))
    }

    fn build_keymap() -> Result<Keymap<&'static str>, Box<dyn Error>> {
        let mut keymap = Keymap::new();
        keymap.set_leader_str("f1")?;

        for (shortcut, command) in [
            ("ctrl-1", "tab-markdown"),
            ("ctrl-2", "tab-code"),
            ("ctrl-3", "tab-diff"),
            ("ctrl-4", "tab-qr"),
            ("ctrl-5", "tab-terminal"),
            ("ctrl-6", "tab-three"),
            ("ctrl-7", "tab-capabilities"),
            ("ctrl-8", "tab-keymap"),
            ("ctrl-9", "tab-telemetry"),
            ("tab", "tab-next"),
            ("shift-tab", "tab-previous"),
            ("ctrl-q", "quit"),
            ("ctrl-r", "restart-markdown"),
            ("ctrl-m", "toggle-math"),
            ("ctrl-k", "toggle-conceal"),
            ("ctrl-d", "toggle-diff"),
            ("ctrl-o", "cycle-mode"),
            ("ctrl-l", "clear-telemetry"),
            ("f5", "scroll-up"),
            ("f6", "scroll-down"),
            ("f7", "scroll-top"),
            ("f8", "scroll-bottom"),
        ] {
            keymap.bind(shortcut, command)?;
        }

        for (suffix, command) in [
            ("m", "tab-markdown"),
            ("c", "tab-code"),
            ("d", "tab-diff"),
            ("q", "tab-qr"),
            ("t", "tab-terminal"),
            ("3", "tab-three"),
            ("p", "tab-capabilities"),
            ("k", "tab-keymap"),
            ("l", "tab-telemetry"),
            ("r", "restart-markdown"),
            ("x", "clear-telemetry"),
        ] {
            keymap.bind_leader(suffix, command)?;
        }

        Ok(keymap)
    }

    fn on_tick(&mut self, tick: &promptui_core::animation::Tick) {
        self.tick_count = tick.frame();
        self.spinner.advance(tick);
        self.input
            .set_border_color(self.status_bar.mode().color(&self.theme));
        self.status_bar.set_activity(format!(
            "{} field-lab · {}",
            self.spinner.frame(),
            self.tab.title()
        ));

        if self.ticker.is_finished() {
            let index = self.ticker_index % TICKER_LINES.len();
            self.ticker_index = self.ticker_index.saturating_add(1);
            self.ticker = StreamingText::new(self.theme);
            self.ticker.set_padding(Padding::uniform(0));
            self.ticker.push_str(TICKER_LINES[index]);
            self.ticker.finish();
        }
        self.ticker.advance(tick);

        if self.markdown_pos < self.markdown_chars.len() && tick.frame().is_multiple_of(2) {
            let end = (self.markdown_pos + 3).min(self.markdown_chars.len());
            let chunk: String = self.markdown_chars[self.markdown_pos..end].iter().collect();
            self.markdown.append(&chunk);
            self.markdown_pos = end;
            if self.markdown_pos == self.markdown_chars.len() {
                self.markdown.set_streaming(false);
            }
            self.markdown_state.scroll_to_bottom();
        }

        if tick.frame().is_multiple_of(18) {
            let line = BOOT_LINES[self.boot_index % BOOT_LINES.len()];
            self.boot_index = self.boot_index.saturating_add(1);
            self.terminal.feed(line.as_bytes());
            self.telemetry
                .push(format!("tty: {}", line.trim_end().replace('\x1b', "^[")));
        }

        if tick.frame().is_multiple_of(40) {
            self.telemetry.push(format!(
                "frame {} · markdown {} chars · {} blocks",
                tick.frame(),
                self.markdown_pos,
                self.markdown.blocks().count()
            ));
        }

        if self.tab == Tab::Three && tick.frame().is_multiple_of(30) {
            self.update_three(tick.frame());
        }
    }

    fn update_three(&mut self, frame: u64) {
        let Some(three) = self.three.as_mut() else {
            return;
        };
        let angle = frame as f32 * 0.02;
        let camera = match Camera::perspective(
            [angle.cos() * 3.0, 1.8, angle.sin() * 3.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            48.0,
            0.1,
            100.0,
        ) {
            Ok(camera) => camera,
            Err(error) => {
                self.three_error = Some(error.to_string());
                return;
            }
        };
        let rendered = match three.render(&self.three_scene, &camera) {
            Ok(frame) => frame,
            Err(error) => {
                self.three_error = Some(error.to_string());
                return;
            }
        };
        let image = match ProtocolImage::from_frame(&rendered) {
            Ok(image) => image.with_resize(promptui_media::Resize::Fit(None)),
            Err(error) => {
                self.three_error = Some(error.to_string());
                return;
            }
        };
        let picker = ImageProtocol::Halfblocks.picker();
        let state = image.state(&picker);
        self.three_image = Some(image);
        self.three_state = Some(state);
        self.three_error = None;
    }

    fn run_command(&mut self, command: &'static str) {
        match command {
            "quit" => self.should_quit = true,
            "tab-next" => self.tab = self.tab.next(),
            "tab-previous" => self.tab = self.tab.previous(),
            "tab-markdown" => self.tab = Tab::Markdown,
            "tab-code" => self.tab = Tab::Code,
            "tab-diff" => self.tab = Tab::Diff,
            "tab-qr" => self.tab = Tab::Qr,
            "tab-terminal" => self.tab = Tab::Terminal,
            "tab-three" => self.tab = Tab::Three,
            "tab-capabilities" => self.tab = Tab::Capabilities,
            "tab-keymap" => self.tab = Tab::Keymap,
            "tab-telemetry" => self.tab = Tab::Telemetry,
            "restart-markdown" => {
                self.markdown = Self::make_markdown(&self.theme, self.math, self.conceal);
                self.markdown_pos = 0;
                self.markdown_state.scroll_to_bottom();
                self.last_action = "markdown stream restarted".to_string();
            }
            "toggle-math" => {
                self.math = !self.math;
                self.markdown = Self::make_markdown(&self.theme, self.math, self.conceal);
                self.last_action = format!("math {}", if self.math { "on" } else { "off" });
            }
            "toggle-conceal" => {
                self.conceal = !self.conceal;
                self.markdown = Self::make_markdown(&self.theme, self.math, self.conceal);
                self.last_action = format!("conceal {}", if self.conceal { "on" } else { "off" });
            }
            "toggle-diff" => {
                self.diff_split = !self.diff_split;
                self.diff.set_view(if self.diff_split {
                    DiffView::Split
                } else {
                    DiffView::Unified
                });
                self.last_action =
                    format!("diff {}", if self.diff_split { "split" } else { "unified" });
            }
            "cycle-mode" => {
                self.status_bar.cycle_mode();
                self.last_action = format!("mode {}", self.status_bar.mode().label());
            }
            "clear-telemetry" => {
                self.telemetry.lines.clear();
                self.telemetry.push("telemetry cleared");
                self.last_action = "telemetry cleared".to_string();
            }
            "scroll-up" => self.scroll_active(true, 4),
            "scroll-down" => self.scroll_active(false, 4),
            "scroll-top" => self.scroll_to_edge(true),
            "scroll-bottom" => self.scroll_to_edge(false),
            _ => {}
        }
    }

    fn scroll_active(&mut self, up: bool, amount: u16) {
        match self.tab {
            Tab::Markdown => {
                if up {
                    self.markdown_state.scroll_up(amount);
                } else {
                    self.markdown_state.scroll_down(amount);
                }
            }
            Tab::Code => {
                if up {
                    self.code_state.scroll_up(amount);
                } else {
                    self.code_state.scroll_down(amount);
                }
            }
            Tab::Diff => {
                if up {
                    self.diff_state.scroll_up(amount);
                } else {
                    self.diff_state.scroll_down(amount);
                }
            }
            Tab::Terminal => {
                if up {
                    self.terminal_state.scroll_up(amount as usize);
                } else {
                    self.terminal_state.scroll_down(amount as usize);
                }
            }
            Tab::Telemetry => {
                if up {
                    self.telemetry_scroll.scroll_up(amount);
                } else {
                    self.telemetry_scroll.scroll_down(amount);
                }
            }
            _ => {}
        }
    }

    fn scroll_to_edge(&mut self, top: bool) {
        match self.tab {
            Tab::Markdown => {
                if top {
                    self.markdown_state.scroll_to_top();
                } else {
                    self.markdown_state.scroll_to_bottom();
                }
            }
            Tab::Code => {
                if top {
                    self.code_state.scroll_to_top();
                } else {
                    self.code_state.scroll_to_bottom();
                }
            }
            Tab::Diff => {
                if top {
                    self.diff_state.scroll_to_top();
                } else {
                    self.diff_state.scroll_to_bottom();
                }
            }
            Tab::Terminal => {
                if top {
                    self.terminal_state.set_scrollback(usize::MAX);
                } else {
                    self.terminal_state.scroll_to_bottom();
                }
            }
            Tab::Telemetry => {
                if top {
                    self.telemetry_scroll.scroll_to_top();
                } else {
                    self.telemetry_scroll.scroll_to_bottom();
                }
            }
            _ => {}
        }
    }

    fn handle_mouse(&mut self, mouse: CrosstermMouseEvent) {
        match mouse.kind {
            MouseEventKind::Down(CrosstermMouseButton::Left) => {
                let now = Instant::now();
                let clicks = match self.last_click {
                    Some((last, column, row, count))
                        if now.duration_since(last) < Duration::from_millis(500)
                            && column == mouse.column
                            && row == mouse.row =>
                    {
                        (count + 1).min(3)
                    }
                    _ => 1,
                };
                self.last_click = Some((now, mouse.column, mouse.row, clicks));
                let kind = match clicks {
                    1 => ClickKind::Single,
                    2 => ClickKind::Double,
                    _ => ClickKind::Triple,
                };
                let event = CoreMouseEvent::new(mouse.column, mouse.row).with_kind(kind);
                if self.input.handle_mouse(event, self.input_area) {
                    self.last_action = format!(
                        "input: {:?} click · selection {:?}",
                        kind,
                        self.input.selected_text()
                    );
                }
            }
            MouseEventKind::ScrollUp => self.scroll_accumulator.wheel(WheelDirection::Up),
            MouseEventKind::ScrollDown => self.scroll_accumulator.wheel(WheelDirection::Down),
            _ => {}
        }
    }

    /// Apply the wheel delta gathered during one event batch.
    fn apply_pending_scroll(&mut self) {
        let rows = self.scroll_accumulator.take(u16::MAX);
        if rows == 0 {
            return;
        }
        let up = rows < 0;
        let amount = rows.unsigned_abs().min(u32::from(u16::MAX)) as u16;
        self.scroll_active(up, amount);
    }

    /// Route one terminal event, committing a pending wheel scroll before any
    /// non-scroll event so a click sees the viewport it pointed at.
    fn handle_terminal_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                self.apply_pending_scroll();
                self.handle_key(key);
            }
            Event::Mouse(mouse) => {
                if WheelDirection::from_mouse_kind(mouse.kind).is_none() {
                    self.apply_pending_scroll();
                }
                self.handle_mouse(mouse);
            }
            Event::Resize(_, _) => self.apply_pending_scroll(),
            _ => {}
        }
    }

    fn handle_key(&mut self, key: crossterm::event::KeyEvent) {
        let result = self.keymap.handle_key(&key);
        match result {
            KeyResult::Consumed { command, .. } => {
                self.run_command(command);
                return;
            }
            KeyResult::Pending(pending) => {
                self.last_action = format!("pending sequence: {}", pending.sequence);
                return;
            }
            KeyResult::Rejected { .. } | KeyResult::NotFound => {}
        }

        let input = Input::from(key);
        match input {
            Input::PageUp => {
                self.scroll_active(true, 6);
                return;
            }
            Input::PageDown => {
                self.scroll_active(false, 6);
                return;
            }
            Input::Esc => {
                if self.input.has_selection() {
                    self.input.clear_selection();
                    self.last_action = "selection cleared".to_string();
                } else {
                    self.input.clear();
                    self.last_action = "input cleared".to_string();
                }
                return;
            }
            _ => {}
        }

        if let TextFieldAction::Submit(content) = self.input.input(input)
            && !content.trim().is_empty()
        {
            self.telemetry.push(format!("> {content}"));
            self.telemetry_scroll.scroll_to_bottom();
            self.last_action = format!("submitted {} chars", content.chars().count());
        }
    }

    async fn run(&mut self, mut terminal: DefaultTerminal) -> io::Result<()> {
        let _ = execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        );
        let _ = execute!(io::stdout(), EnableMouseCapture);

        let mut events = crossterm::event::EventStream::new();
        let mut ticker = tokio::time::interval(Duration::from_millis(33));

        loop {
            let tick = self.clock.tick();
            self.on_tick(&tick);
            self.status_bar
                .set_latency_ms(18 + (tick.frame() % 40) as u32);

            terminal.draw(|frame| {
                let area = frame.area();
                Block::default()
                    .style(Style::default().bg(self.theme.bg))
                    .render(area, frame.buffer_mut());

                let input_height = self.input.required_height(area.width);
                let chunks = Layout::vertical([
                    Constraint::Length(4),
                    Constraint::Min(6),
                    Constraint::Length(1),
                    Constraint::Length(input_height),
                ])
                .split(area);

                self.render_header(chunks[0], frame.buffer_mut());
                self.render_body(chunks[1], frame.buffer_mut());
                (&self.status_bar).render(chunks[2], frame.buffer_mut());
                (&self.input).render(chunks[3], frame.buffer_mut());
                self.input_area = chunks[3];

                if let Some(cursor) = self.input.cursor_position(chunks[3]) {
                    frame.set_cursor_position(cursor);
                }
            })?;

            let event = tokio::select! {
                _ = ticker.tick() => None,
                event = events.next() => match event {
                    Some(Ok(event)) => Some(event),
                    Some(Err(_)) | None => break,
                },
            };
            if let Some(event) = event {
                self.handle_terminal_event(event);
                // Fold already-queued terminal events into one wheel scroll
                // instead of redrawing once per SGR event.
                for _ in 1..MAX_EVENTS_PER_BATCH {
                    let Some(Some(Ok(event))) = events.next().now_or_never() else {
                        break;
                    };
                    self.handle_terminal_event(event);
                }
                self.apply_pending_scroll();
            }

            if self.should_quit {
                break;
            }
        }

        let _ = execute!(io::stdout(), DisableMouseCapture);
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        Ok(())
    }

    fn render_header(&self, area: Rect, buf: &mut Buffer) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(Span::styled(
                " promptui // field lab ",
                Style::default()
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(area);
        block.render(area, buf);

        let first = Line::from(vec![
            Span::styled(
                format!(" {} ", self.tab.title()),
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(self.tab.hint(), Style::default().fg(self.theme.text_muted)),
        ]);

        let second = Line::from(vec![
            Span::styled(
                self.spinner.frame(),
                Style::default().fg(self.theme.secondary),
            ),
            Span::raw(" "),
            Span::styled(
                format!(
                    "tick {} · {} · caps tc:{} links:{} kitty:{} · {}",
                    self.tick_count,
                    self.last_action,
                    yes_no(self.caps.truecolor),
                    yes_no(self.caps.hyperlinks),
                    yes_no(self.caps.kitty_keyboard),
                    self.keymap
                        .pending()
                        .map(|pending| format!("pending {}", pending.sequence))
                        .unwrap_or_else(|| "no pending keys".to_string()),
                ),
                Style::default().fg(self.theme.text),
            ),
        ]);

        Paragraph::new(Text::from(vec![first, second])).render(inner, buf);
    }

    fn render_body(&mut self, area: Rect, buf: &mut Buffer) {
        let title = format!(" {} · {} ", self.tab.title(), self.tab.hint());
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(Span::styled(
                title,
                Style::default().fg(self.theme.secondary),
            ));
        let inner = block.inner(area);
        block.render(area, buf);

        match self.tab {
            Tab::Markdown => {
                StatefulWidget::render(&self.markdown, inner, buf, &mut self.markdown_state);
            }
            Tab::Code => {
                StatefulWidget::render(&self.code, inner, buf, &mut self.code_state);
            }
            Tab::Diff => {
                StatefulWidget::render(&self.diff, inner, buf, &mut self.diff_state);
            }
            Tab::Qr => {
                Widget::render(&self.qr, inner, buf);
            }
            Tab::Terminal => {
                let (rows, cols) = self.terminal.size();
                if rows != inner.height || cols != inner.width {
                    self.terminal.resize(inner.height, inner.width);
                }
                StatefulWidget::render(&self.terminal, inner, buf, &mut self.terminal_state);
            }
            Tab::Three => self.render_three(inner, buf),
            Tab::Capabilities => self.render_capabilities(inner, buf),
            Tab::Keymap => self.render_keymap(inner, buf),
            Tab::Telemetry => self.render_telemetry(inner, buf),
        }
    }

    fn render_three(&mut self, area: Rect, buf: &mut Buffer) {
        if let (Some(image), Some(state)) = (&self.three_image, &mut self.three_state) {
            StatefulWidget::render(image, area, buf, state);
            let label = self
                .three
                .as_ref()
                .map(|three| format!(" {} ", three.adapter_info().name))
                .unwrap_or_else(|| " wgpu ".to_string());
            buf.set_stringn(
                area.x,
                area.y,
                label,
                area.width as usize,
                Style::default().fg(self.theme.bg).bg(self.theme.secondary),
            );
        } else {
            let message = self
                .three_error
                .as_deref()
                .unwrap_or("wgpu renderer unavailable");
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
                    "The demo still works; only this pane needs a wgpu adapter.",
                    Style::default().fg(self.theme.text_muted),
                )),
            ]))
            .render(area, buf);
        }
    }

    fn render_capabilities(&self, area: Rect, buf: &mut Buffer) {
        let caps = &self.caps;
        let mut lines = vec![
            Line::from(Span::styled(
                " DETECTED TERMINAL ",
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.secondary)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(format!(
                "name      {} {}",
                if caps.terminal.name.is_empty() {
                    "unknown"
                } else {
                    caps.terminal.name.as_str()
                },
                caps.terminal.version
            )),
            Line::from(format!("theme     {}", caps.theme)),
            Line::from(format!(
                "multiplex {} · remote {} · ci {} · no_color {}",
                caps.multiplexer,
                yes_no(caps.remote),
                yes_no(caps.ci),
                yes_no(caps.no_color)
            )),
            Line::from(format!(
                "colors    truecolor {} · color {} · osc52 {}",
                yes_no(caps.truecolor),
                yes_no(caps.color),
                yes_no(caps.osc52)
            )),
            Line::from(format!(
                "graphics  kitty {} · sixel {} · iterm2 {}",
                yes_no(caps.kitty_graphics),
                yes_no(caps.sixel),
                yes_no(caps.iterm2_images)
            )),
            Line::from(format!(
                "input     kitty keyboard {} · bracketed paste {} · focus {}",
                yes_no(caps.kitty_keyboard),
                yes_no(caps.bracketed_paste),
                yes_no(caps.focus_reporting)
            )),
            Line::from(format!(
                "output    sync {} · grapheme {} · scheme updates {}",
                yes_no(caps.synchronized_output),
                yes_no(caps.grapheme_clusters),
                yes_no(caps.color_scheme_updates)
            )),
            Line::from(format!(
                "ux        hyperlinks {} · notifications {} · program status {}",
                yes_no(caps.hyperlinks),
                yes_no(caps.notifications),
                yes_no(caps.program_status)
            )),
            Line::from(format!(
                "colors    fg {} · bg {}",
                caps.foreground
                    .map(|color| color.to_string())
                    .unwrap_or_else(|| "?".to_string()),
                caps.background
                    .map(|color| color.to_string())
                    .unwrap_or_else(|| "?".to_string())
            )),
            Line::from(""),
            Line::from(Span::styled(
                format!(
                    "{} probe bytes are prepared; this demo never writes them to the terminal.",
                    self.probe_len
                ),
                Style::default().fg(self.theme.text_muted),
            )),
        ];
        if let Some(bg) = caps.background {
            lines.push(Line::from(vec![
                Span::raw("background "),
                Span::styled("      ", Style::default().bg(Color::Rgb(bg.r, bg.g, bg.b))),
                Span::raw(format!(" {bg}")),
            ]));
        }
        Paragraph::new(Text::from(lines))
            .style(Style::default().bg(self.theme.panel_bg).fg(self.theme.text))
            .render(area, buf);
    }

    fn render_keymap(&self, area: Rect, buf: &mut Buffer) {
        let mut lines = vec![
            Line::from(Span::styled(
                " LAYERED KEYMAP ",
                Style::default()
                    .fg(self.theme.bg)
                    .bg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from("F1 is the leader. Try F1 then m/c/d/q/t/3/p/k/l."),
            Line::from(format!(
                "mode: {} · focus: {} · pending: {}",
                self.keymap.mode().unwrap_or("default"),
                self.keymap.focus().unwrap_or("none"),
                self.keymap
                    .pending()
                    .map(|pending| pending.sequence.to_string())
                    .unwrap_or_else(|| "none".to_string())
            )),
            Line::from(""),
            Line::from(Span::styled(
                "ACTIVE KEYS",
                Style::default()
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            )),
        ];

        let active = self.keymap.active_keys();
        for chunk in active.chunks(4) {
            let row = chunk
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("   ");
            lines.push(Line::from(row));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "DIRECT SHORTCUTS",
            Style::default()
                .fg(self.theme.primary)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(
            "Ctrl+1..9 tabs · Tab next · Shift+Tab previous · Ctrl+Q quit",
        ));
        lines.push(Line::from(
            "Ctrl+R restart stream · Ctrl+M math · Ctrl+K conceal · Ctrl+D diff",
        ));
        lines.push(Line::from(
            "Ctrl+O mode · Ctrl+L clear log · F5/F6 scroll · F7/F8 top/bottom",
        ));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Mouse: click the input for a cursor, double/triple-click to select. Wheel scrolls the active pane.",
            Style::default().fg(self.theme.text_muted),
        )));

        Paragraph::new(Text::from(lines))
            .style(Style::default().bg(self.theme.panel_bg).fg(self.theme.text))
            .render(area, buf);
    }

    fn render_telemetry(&mut self, area: Rect, buf: &mut Buffer) {
        let chunks = Layout::vertical([Constraint::Length(3), Constraint::Min(2)]).split(area);
        (&self.ticker).render(chunks[0], buf);
        self.telemetry_scroll
            .render(chunks[1], buf, &self.telemetry);
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let terminal = ratatui::init();
    let mut app = App::new()?;
    let result = app.run(terminal).await;
    ratatui::restore();
    result.map_err(Into::into)
}
