//! Interactive undo playground for the composer.
//!
//! The text input sits in the middle of the screen with its own status and a
//! short scenario list. Type, delete, move the cursor, paste and yank, then use
//! Ctrl+Z and Ctrl+Shift+Z to inspect how edits group into chunks.
//!
//! Alt+Z is a demo-only redo fallback for terminals that cannot distinguish
//! Ctrl+Shift+Z from Ctrl+Z. The library mapping is Ctrl+Shift+Z (and its Super
//! equivalent); the fallback is only here so the playground stays usable over
//! a plain terminal or tmux.

use std::io;

use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use ratatui::DefaultTerminal;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Widget, Wrap};

use promptui_core::input::Input;
use promptui_core::text_input::{InputOutcome, TextInputState};
use promptui_core::theme::Theme;
use promptui_core::widgets::padding::Padding;
use promptui_core::widgets::text_field::TextField;

struct App {
    theme: Theme,
    field: TextField,
    state: TextInputState,
    input_area: Rect,
    last_action: String,
    should_quit: bool,
}

impl App {
    fn new() -> Self {
        let theme = Theme::default();
        let mut field = TextField::new(theme);
        field.set_padding(Padding::symmetric(1, 0));
        field.set_min_height(3);
        field.set_max_height(10);
        field.set_border_color(theme.primary);

        Self {
            theme,
            field,
            state: TextInputState::new(),
            input_area: Rect::default(),
            last_action: "ready".to_string(),
            should_quit: false,
        }
    }

    fn draw(&mut self, frame: &mut ratatui::Frame) {
        let area = frame.area();
        Block::default()
            .style(Style::default().bg(self.theme.bg))
            .render(area, frame.buffer_mut());

        // The playground takes the middle of the screen rather than the whole
        // terminal, so the composer is the only thing asking for attention.
        let width = area.width.saturating_sub(8).clamp(40, 88).min(area.width);
        let height = area.height.saturating_sub(6).clamp(14, 22).min(area.height);
        let panel = centered(area, width, height);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border))
            .title(" promptui · undo playground ")
            .title_style(
                Style::default()
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            )
            .style(Style::default().bg(self.theme.panel_bg));
        let inner = block.inner(panel);
        block.render(panel, frame.buffer_mut());

        let input_height = self.field.required_height(inner.width);
        let chunks = Layout::vertical([
            Constraint::Length(input_height),
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Min(0),
        ])
        .split(inner);

        self.input_area = chunks[0];
        (&self.field).render(chunks[0], frame.buffer_mut());
        if let Some(position) = self.field.cursor_position(chunks[0]) {
            frame.set_cursor_position(position);
        }

        let cursor = self.field.cursor();
        let status = format!(
            "undo {} · redo {} · cursor {},{} · {}",
            self.state.undo_depth(),
            self.state.redo_depth(),
            cursor.row,
            cursor.col,
            self.last_action,
        );
        Paragraph::new(status)
            .style(Style::default().fg(self.theme.text_muted))
            .render(chunks[1], frame.buffer_mut());

        Paragraph::new(Line::from(vec![
            Span::styled("Ctrl+Z", Style::default().fg(self.theme.secondary)),
            Span::styled(" undo   ", Style::default().fg(self.theme.text_muted)),
            Span::styled("Ctrl+Shift+Z", Style::default().fg(self.theme.secondary)),
            Span::styled(" redo   ", Style::default().fg(self.theme.text_muted)),
            Span::styled("Ctrl+Y", Style::default().fg(self.theme.secondary)),
            Span::styled(" yank   ", Style::default().fg(self.theme.text_muted)),
            Span::styled("Ctrl+Q", Style::default().fg(self.theme.secondary)),
            Span::styled(" quit", Style::default().fg(self.theme.text_muted)),
        ]))
        .wrap(Wrap { trim: true })
        .render(chunks[2], frame.buffer_mut());

        let scenarios = Paragraph::new(vec![
            Line::from(Span::styled(
                "Scenarios",
                Style::default()
                    .fg(self.theme.info)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "1 type, ^Z removes it   2 backspace/^W run, ^Z restores it",
                Style::default().fg(self.theme.text_muted),
            )),
            Line::from(Span::styled(
                "3 move then delete, two chunks   4 paste/yank/^U, one chunk",
                Style::default().fg(self.theme.text_muted),
            )),
            Line::from(Span::styled(
                "Alt+Z: demo redo fallback",
                Style::default().fg(self.theme.text_muted),
            )),
        ])
        .wrap(Wrap { trim: true });
        scenarios.render(chunks[3], frame.buffer_mut());
    }

    fn handle_key(&mut self, key: crossterm::event::KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            self.should_quit = true;
            return;
        }

        // Demo-only fallback: many terminals collapse Ctrl+Shift+Z into Ctrl+Z,
        // which would make redo impossible to evaluate by hand.
        let input = if key.modifiers.contains(KeyModifiers::ALT) && key.code == KeyCode::Char('z') {
            Input::Redo
        } else {
            Input::from(key)
        };

        let outcome =
            self.state
                .handle_with_clipboard(&mut self.field, input, self.input_area.width, None);
        self.last_action = describe(outcome);
    }

    fn handle_paste(&mut self, text: &str) {
        if self
            .state
            .insert_str(&mut self.field, &text.replace('\r', "\n"))
        {
            self.last_action = "pasted one chunk".to_string();
        }
    }
}

fn describe(outcome: InputOutcome) -> String {
    match outcome {
        InputOutcome::Edited => "edited".to_string(),
        InputOutcome::Submit(_) => "submitted".to_string(),
        InputOutcome::Ignored => "nothing to do".to_string(),
        InputOutcome::HistoryBrowsing(_) => "history".to_string(),
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn main() -> io::Result<()> {
    let mut terminal = ratatui::init();
    let _ = execute!(
        io::stdout(),
        EnableBracketedPaste,
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
        )
    );

    let result = run(&mut terminal);

    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste
    );
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal) -> io::Result<()> {
    let mut app = App::new();
    loop {
        terminal.draw(|frame| app.draw(frame))?;

        match event::read()? {
            Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                app.handle_key(key);
            }
            Event::Paste(text) => app.handle_paste(&text),
            Event::Resize(_, _) => {}
            _ => {}
        }

        if app.should_quit {
            break;
        }
    }
    Ok(())
}
