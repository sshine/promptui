//! Screen parsing and widget rendering tests.

use promptui_embedded_terminal::vt100::Color as VtColor;
use promptui_embedded_terminal::{EmbeddedTerminal, TerminalCursor, TerminalState};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use ratatui::widgets::{Block, Borders, StatefulWidget, Widget};

fn render(terminal: &EmbeddedTerminal, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    Widget::render(terminal, area, &mut buffer);
    buffer
}

fn render_stateful(
    terminal: &EmbeddedTerminal,
    state: &mut TerminalState,
    width: u16,
    height: u16,
) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    StatefulWidget::render(terminal, area, &mut buffer, state);
    buffer
}

#[test]
fn feed_plain_text_and_snapshot() {
    let mut terminal = EmbeddedTerminal::new(4, 20);
    terminal.feed(b"hello");
    terminal.feed(b", world");

    assert_eq!(terminal.text(), "hello, world");
    assert_eq!(terminal.size(), (4, 20));
}

#[test]
fn feed_colors_and_render_styles() {
    let mut terminal = EmbeddedTerminal::new(2, 20);
    terminal
        .feed(b"\x1b[31mred\x1b[0m \x1b[1mB\x1b[0m\x1b[2mD\x1b[0m\x1b[3mI\x1b[0m\x1b[4mU\x1b[0m");

    assert_eq!(terminal.text(), "red BDIU");
    let Some(red) = terminal.screen().cell(0, 0) else {
        panic!("expected a cell at (0, 0)");
    };
    assert_eq!(red.fgcolor(), VtColor::Idx(1));

    let buffer = render(&terminal, 20, 2);
    assert_eq!(buffer[(0, 0)].fg, Color::Indexed(1));

    assert!(buffer[(4, 0)].modifier.contains(Modifier::BOLD));
    assert!(buffer[(5, 0)].modifier.contains(Modifier::DIM));
    assert!(buffer[(6, 0)].modifier.contains(Modifier::ITALIC));
    assert!(buffer[(7, 0)].modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn feed_cursor_movement() {
    let mut terminal = EmbeddedTerminal::new(5, 10);
    terminal.feed(b"abc");
    assert_eq!(terminal.cursor_position(), (0, 3));

    terminal.feed(b"\x1b[2;3H");
    assert_eq!(terminal.cursor_position(), (1, 2));

    terminal.feed(b"\x1b[3A");
    assert_eq!(terminal.cursor_position(), (0, 2));

    terminal.feed(b"\x1b[2B\x1b[4D");
    assert_eq!(terminal.cursor_position(), (2, 0));

    terminal.feed(b"\x1b[10;10H");
    assert_eq!(terminal.cursor_position(), (4, 9));
}

#[test]
fn erase_display_and_line() {
    let mut terminal = EmbeddedTerminal::new(4, 20);
    terminal.feed(b"hello\r\nworld");
    terminal.feed(b"\x1b[2J");
    assert_eq!(terminal.text(), "");

    terminal.feed(b"abc\r\x1b[K");
    assert_eq!(terminal.text(), "");

    terminal.feed(b"one\r\ntwo");
    terminal.feed(b"\x1b[1;1H\x1b[J");
    assert_eq!(terminal.text(), "");
}

#[test]
fn scrollback_can_be_inspected_and_scrolled() {
    let mut terminal = EmbeddedTerminal::with_scrollback(3, 10, 10);
    for line in ["alpha", "bravo", "charlie", "delta", "echo"] {
        terminal.feed(format!("{line}\r\n").as_bytes());
    }

    assert_eq!(
        terminal.scrollback_capacity(),
        10,
        "scrollback should be enabled"
    );
    assert!(terminal.scrollback_len() >= 1);
    assert!(terminal.text().contains("echo"));

    terminal.scroll_back(1);
    assert_eq!(terminal.scrollback(), 1);
    let scrolled = terminal.text();
    assert!(scrolled.contains("charlie"));
    assert!(scrolled.contains("delta"));
    assert!(!scrolled.contains("alpha"));

    terminal.scroll_forward(1);
    assert_eq!(terminal.scrollback(), 0);
    assert!(terminal.text().contains("echo"));

    terminal.scroll_back(3);
    terminal.clear_scrollback();
    assert_eq!(terminal.scrollback(), 0);
    assert_eq!(terminal.scrollback_len(), 0);
}

#[test]
fn resize_clamps_zero_and_preserves_content() {
    let mut terminal = EmbeddedTerminal::new(2, 5);
    terminal.feed(b"abcdef");
    assert!(terminal.text().contains("abcdef"));

    terminal.resize(3, 10);
    assert_eq!(terminal.size(), (3, 10));
    assert!(terminal.text().contains("abcde"));

    terminal.resize(0, 0);
    assert_eq!(terminal.size(), (1, 1));

    terminal.feed(b"x");
    assert_eq!(terminal.size(), (1, 1));
}

#[test]
fn wide_characters_are_marked_and_rendered() {
    let mut terminal = EmbeddedTerminal::new(2, 6);
    terminal.feed("字a".as_bytes());

    assert_eq!(
        terminal.screen().cell(0, 0).map(|cell| cell.is_wide()),
        Some(true)
    );
    assert_eq!(
        terminal
            .screen()
            .cell(0, 1)
            .map(|cell| cell.is_wide_continuation()),
        Some(true)
    );
    assert_eq!(
        terminal.screen().cell(0, 2).map(|cell| cell.contents()),
        Some("a")
    );

    let buffer = render(&terminal, 6, 2);
    assert_eq!(buffer[(0, 0)].symbol(), "字");
    assert_eq!(buffer[(2, 0)].symbol(), "a");
}

#[test]
fn alternate_screen_is_reported_and_restored() {
    let mut terminal = EmbeddedTerminal::new(3, 10);
    terminal.feed(b"main");
    assert!(!terminal.alternate_screen());

    terminal.feed(b"\x1b[?1049h");
    assert!(terminal.alternate_screen());
    assert_eq!(terminal.text(), "");

    terminal.feed(b"alt");
    assert_eq!(terminal.text(), "alt");

    terminal.feed(b"\x1b[?1049l");
    assert!(!terminal.alternate_screen());
    assert_eq!(terminal.text(), "main");
}

#[test]
fn malformed_and_truncated_input_does_not_panic() {
    let mut terminal = EmbeddedTerminal::new(4, 10);
    terminal.feed(b"\x1b[");
    terminal.feed(b"999;999H");
    terminal.feed(&[0xff, 0xfe, 0x00, 0x1b]);
    terminal.feed(b"\x1b[38;5;");
    terminal.feed(b"\x1b]0;unterminated");
    terminal.feed(b"\x1b[?99999l");
    terminal.feed(b"");
    terminal.feed(&[]);

    assert_eq!(terminal.size(), (4, 10));
    let _ = terminal.text();
    let _ = terminal.cursor_position();
    let _ = render(&terminal, 10, 4);
}

#[test]
fn text_between_clamps_coordinates() {
    let mut terminal = EmbeddedTerminal::new(3, 10);
    terminal.feed(b"hello\r\nworld");

    assert_eq!(terminal.text_between(0, 0, 0, 5), "hello");
    assert_eq!(terminal.text_between(0, 0, 1, 5), "hello\nworld");
    assert_eq!(terminal.text_between(1, 0, 0, 5), "");
    assert_eq!(terminal.text_between(100, 100, 200, 200), "");
    assert!(terminal.text_between(0, 0, 100, 100).contains("world"));
}

#[test]
fn cursor_is_rendered_as_block_and_overlay() {
    let mut terminal = EmbeddedTerminal::new(2, 5);
    terminal.feed(b"x");

    let buffer = render(&terminal, 5, 2);
    assert_eq!(buffer[(1, 0)].symbol(), "█");

    terminal.feed(b"\x1b[H");
    let buffer = render(&terminal, 5, 2);
    assert!(buffer[(0, 0)].modifier.contains(Modifier::REVERSED));
}

#[test]
fn cursor_can_be_customized_or_hidden() {
    let terminal = EmbeddedTerminal::new(1, 4)
        .with_cursor(TerminalCursor::default().symbol("|").visible(true));
    let buffer = render(&terminal, 4, 1);
    assert_eq!(buffer[(0, 0)].symbol(), "|");

    let terminal = EmbeddedTerminal::new(1, 4).with_cursor_visible(false);
    let buffer = render(&terminal, 4, 1);
    assert_eq!(buffer[(0, 0)].symbol(), " ");
}

#[test]
fn terminal_hidden_cursor_is_not_rendered() {
    let mut terminal = EmbeddedTerminal::new(1, 4);
    terminal.feed(b"\x1b[?25l");
    assert!(terminal.cursor_hidden());

    let buffer = render(&terminal, 4, 1);
    assert_eq!(buffer[(0, 0)].symbol(), " ");
}

#[test]
fn block_surrounds_the_terminal() {
    let terminal = EmbeddedTerminal::new(2, 5)
        .with_block(Block::default().borders(Borders::ALL).title("term"));
    let buffer = render(&terminal, 9, 4);

    assert_eq!(buffer[(0, 0)].symbol(), "┌");
    assert_eq!(buffer[(8, 0)].symbol(), "┐");
    assert_eq!(buffer[(0, 3)].symbol(), "└");
    assert_eq!(buffer[(8, 3)].symbol(), "┘");
}

#[test]
fn base_style_applies_only_to_empty_cells() {
    let mut terminal = EmbeddedTerminal::new(1, 6)
        .with_style(ratatui::style::Style::default().bg(Color::Blue))
        .with_cursor_visible(false);
    terminal.feed(b"x");

    let buffer = render(&terminal, 6, 1);
    assert_eq!(buffer[(0, 0)].fg, Color::Reset);
    assert_eq!(buffer[(1, 0)].bg, Color::Blue);
}

#[test]
fn stateful_rendering_scrolls_the_viewport() {
    let mut terminal = EmbeddedTerminal::with_scrollback(3, 10, 10);
    for line in ["alpha", "bravo", "charlie", "delta", "echo"] {
        terminal.feed(format!("{line}\r\n").as_bytes());
    }

    let live = render(&terminal, 10, 3);
    let mut state = TerminalState::with_scrollback(1);
    let scrolled = render_stateful(&terminal, &mut state, 10, 3);

    assert_eq!(state.scrollback(), 1);
    assert_eq!(live[(0, 0)].symbol(), "d");
    assert_eq!(scrolled[(0, 0)].symbol(), "c");

    let mut clamped = TerminalState::with_scrollback(usize::MAX);
    let _ = render_stateful(&terminal, &mut clamped, 10, 3);
    assert_eq!(clamped.scrollback(), terminal.scrollback_len());
}

#[test]
fn terminal_state_scroll_helpers() {
    let mut state = TerminalState::new();
    assert_eq!(state.scrollback(), 0);

    state.scroll_up(5);
    assert_eq!(state.scrollback(), 5);
    state.scroll_up(usize::MAX);
    assert_eq!(state.scrollback(), usize::MAX);
    state.scroll_down(2);
    assert_eq!(state.scrollback(), usize::MAX - 2);
    state.scroll_to_bottom();
    assert_eq!(state.scrollback(), 0);

    state.set_scrollback(7);
    assert_eq!(state.scrollback(), 7);
}

#[test]
fn zero_and_out_of_bounds_areas_do_not_panic() {
    let terminal = EmbeddedTerminal::new(2, 4);
    let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 2));

    Widget::render(&terminal, Rect::new(0, 0, 0, 0), &mut buffer);
    Widget::render(&terminal, Rect::new(10, 10, 5, 5), &mut buffer);
    Widget::render(&terminal, Rect::new(0, 0, 1, 1), &mut buffer);
}

#[test]
fn default_terminal_is_24_by_80() {
    let terminal = EmbeddedTerminal::default();
    assert_eq!(terminal.size(), (24, 80));
}
