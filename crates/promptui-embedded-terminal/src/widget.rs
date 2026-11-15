//! The embedded terminal widget.
//!
//! [`EmbeddedTerminal`] owns a [`vt100::Parser`] and exposes its screen both
//! as a text snapshot and as a Ratatui widget. Rendering is delegated to
//! [`tui_term::widget::PseudoTerminal`]. Because `tui-term` 0.3 is built
//! against `vt100` 0.16 while this crate uses `vt100` 0.18, a small adapter
//! translates the newer screen into the trait interface expected by
//! `tui-term`.

use std::borrow::Cow;
use std::fmt;
use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, Cell as BufferCell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, StatefulWidget, Widget};
use tui_term::widget::{
    Cell as TermCell, Cursor as TermCursor, CursorShape, PseudoTerminal, Screen,
};
use vt100::{Color as VtColor, CursorStyle as VtCursorStyle, Parser, Screen as VtScreen};

/// Visual configuration for the terminal cursor.
#[derive(Clone, Debug)]
pub struct TerminalCursor {
    /// Symbol drawn when the cursor is over an empty cell.
    pub symbol: Cow<'static, str>,
    /// Style applied to the cursor symbol.
    pub style: Style,
    /// Style applied over existing cell contents.
    pub overlay_style: Style,
    /// Whether the cursor should be drawn by the widget at all.
    pub visible: bool,
}

impl Default for TerminalCursor {
    fn default() -> Self {
        Self {
            symbol: Cow::Borrowed("█"),
            style: Style::default().fg(Color::Gray),
            overlay_style: Style::default().add_modifier(Modifier::REVERSED),
            visible: true,
        }
    }
}

impl TerminalCursor {
    /// Creates the default cursor configuration.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the symbol used for the cursor on empty cells.
    #[must_use]
    pub fn symbol(mut self, symbol: impl Into<Cow<'static, str>>) -> Self {
        self.symbol = symbol.into();
        self
    }

    /// Sets the style used for the cursor symbol on empty cells.
    #[must_use]
    pub const fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// Sets the style applied when the cursor overlaps existing contents.
    #[must_use]
    pub const fn overlay_style(mut self, style: Style) -> Self {
        self.overlay_style = style;
        self
    }

    /// Sets whether the cursor is visible.
    #[must_use]
    pub const fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// Scroll state for [`StatefulWidget`] rendering of an [`EmbeddedTerminal`].
///
/// The offset is measured in rows above the terminal's current scroll position.
/// It is clamped to the available scrollback when the widget is rendered, so
/// it is always safe to set an arbitrarily large value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TerminalState {
    scrollback: usize,
}

impl TerminalState {
    /// Creates a state showing the live terminal view.
    #[must_use]
    pub const fn new() -> Self {
        Self { scrollback: 0 }
    }

    /// Creates a state scrolled `rows` rows above the live terminal view.
    #[must_use]
    pub const fn with_scrollback(rows: usize) -> Self {
        Self { scrollback: rows }
    }

    /// Returns the requested scrollback offset.
    #[must_use]
    pub const fn scrollback(self) -> usize {
        self.scrollback
    }

    /// Sets the scrollback offset, clamped during rendering.
    pub const fn set_scrollback(&mut self, rows: usize) {
        self.scrollback = rows;
    }

    /// Moves the viewport further into the scrollback history.
    pub const fn scroll_up(&mut self, rows: usize) {
        self.scrollback = self.scrollback.saturating_add(rows);
    }

    /// Moves the viewport towards the live terminal view.
    pub const fn scroll_down(&mut self, rows: usize) {
        self.scrollback = self.scrollback.saturating_sub(rows);
    }

    /// Returns to the live terminal view.
    pub const fn scroll_to_bottom(&mut self) {
        self.scrollback = 0;
    }
}

/// An embedded terminal widget backed by a `vt100` parser.
///
/// The widget renders the current terminal screen with
/// [`tui_term::widget::PseudoTerminal`]. Feed it output from a process with
/// [`EmbeddedTerminal::feed`], or pair it with a [`PtySession`](crate::PtySession)
/// for a fully interactive terminal.
///
/// # Example
///
/// ```
/// use promptui_embedded_terminal::EmbeddedTerminal;
///
/// let mut terminal = EmbeddedTerminal::new(24, 80);
/// terminal.feed(b"\x1b[32mhello\x1b[0m");
/// assert_eq!(terminal.text(), "hello");
/// ```
///
/// Render it with [`Widget`] or [`StatefulWidget`]:
///
/// ```
/// use promptui_embedded_terminal::EmbeddedTerminal;
/// use ratatui::buffer::Buffer;
/// use ratatui::layout::Rect;
/// use ratatui::widgets::Widget;
///
/// let terminal = EmbeddedTerminal::new(2, 10);
/// let area = Rect::new(0, 0, 10, 2);
/// let mut buffer = Buffer::empty(area);
/// (&terminal).render(area, &mut buffer);
/// ```
///
/// [`PtySession`]: crate::PtySession
pub struct EmbeddedTerminal {
    parser: Parser,
    block: Option<Block<'static>>,
    style: Option<Style>,
    cursor: TerminalCursor,
}

impl EmbeddedTerminal {
    /// Creates a terminal with the given size and no scrollback.
    ///
    /// Dimensions of zero are clamped to one so that the parser always has a
    /// valid size.
    #[must_use]
    pub fn new(rows: u16, cols: u16) -> Self {
        Self::with_scrollback(rows, cols, 0)
    }

    /// Creates a terminal with the given size and scrollback capacity.
    ///
    /// Dimensions of zero are clamped to one so that the parser always has a
    /// valid size. A scrollback capacity of zero disables scrollback.
    #[must_use]
    pub fn with_scrollback(rows: u16, cols: u16, scrollback: usize) -> Self {
        Self {
            parser: Parser::new(nonzero(rows), nonzero(cols), scrollback),
            block: None,
            style: None,
            cursor: TerminalCursor::default(),
        }
    }

    /// Wraps an existing parser.
    ///
    /// This is useful when the parser is shared with another part of the
    /// application. The widget takes ownership of the parser.
    #[must_use]
    pub fn from_parser(parser: Parser) -> Self {
        Self {
            parser,
            block: None,
            style: None,
            cursor: TerminalCursor::default(),
        }
    }

    /// Sets the block drawn around the terminal.
    #[must_use]
    pub fn with_block(mut self, block: Block<'static>) -> Self {
        self.block = Some(block);
        self
    }

    /// Sets the base style used for empty parts of the terminal area.
    ///
    /// Styles of cells that contain terminal output are not replaced.
    #[must_use]
    pub const fn with_style(mut self, style: Style) -> Self {
        self.style = Some(style);
        self
    }

    /// Sets the cursor configuration.
    #[must_use]
    pub fn with_cursor(mut self, cursor: TerminalCursor) -> Self {
        self.cursor = cursor;
        self
    }

    /// Sets whether the widget draws the terminal cursor.
    #[must_use]
    pub const fn with_cursor_visible(mut self, visible: bool) -> Self {
        self.cursor.visible = visible;
        self
    }

    /// Returns the underlying parser.
    #[must_use]
    pub const fn parser(&self) -> &Parser {
        &self.parser
    }

    /// Returns the underlying parser mutably.
    #[must_use]
    pub const fn parser_mut(&mut self) -> &mut Parser {
        &mut self.parser
    }

    /// Returns the current parser screen.
    #[must_use]
    pub fn screen(&self) -> &VtScreen {
        self.parser.screen()
    }

    /// Returns the current parser screen mutably.
    #[must_use]
    pub fn screen_mut(&mut self) -> &mut VtScreen {
        self.parser.screen_mut()
    }

    /// Feeds raw terminal output into the parser.
    ///
    /// The parser accepts arbitrary bytes, including malformed escape
    /// sequences, and never panics on invalid input.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    /// Resizes the terminal.
    ///
    /// Dimensions of zero are clamped to one. Existing contents are preserved
    /// as far as the `vt100` resize semantics allow.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.parser.set_size(nonzero(rows), nonzero(cols));
    }

    /// Returns the current terminal size as `(rows, columns)`.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.parser.screen().size();
        (rows.get(), cols.get())
    }

    /// Returns a plain-text snapshot of the visible screen.
    ///
    /// Formatting information and trailing blank cells are omitted by the
    /// underlying `vt100` implementation.
    #[must_use]
    pub fn text(&self) -> String {
        self.parser.screen().contents()
    }

    /// Returns the plain text logically between two visible cells.
    ///
    /// `end_col` is exclusive, following
    /// [`vt100::Screen::contents_between`]. Coordinates are clamped to the
    /// screen, and reversed selections return an empty string. The method is
    /// intended for clipboard-style selections.
    #[must_use]
    pub fn text_between(
        &self,
        start_row: u16,
        start_col: u16,
        end_row: u16,
        end_col: u16,
    ) -> String {
        let (rows, cols) = self.size();
        if (start_row, start_col) > (end_row, end_col) {
            return String::new();
        }
        let start_row = start_row.min(rows.saturating_sub(1));
        let end_row = end_row.min(rows.saturating_sub(1));
        let start_col = start_col.min(cols.saturating_sub(1));
        let end_col = end_col.min(cols);
        self.parser
            .screen()
            .contents_between(start_row, start_col, end_row, end_col)
    }

    /// Returns the cursor position as `(row, column)`, zero-based.
    #[must_use]
    pub fn cursor_position(&self) -> (u16, u16) {
        self.parser.screen().cursor_position()
    }

    /// Returns whether the terminal has hidden its cursor.
    #[must_use]
    pub fn cursor_hidden(&self) -> bool {
        self.parser.screen().hide_cursor()
    }

    /// Returns the terminal's requested cursor shape.
    #[must_use]
    pub fn cursor_style(&self) -> VtCursorStyle {
        self.parser.screen().cursor_style()
    }

    /// Returns whether the alternate screen is active.
    #[must_use]
    pub fn alternate_screen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    /// Returns the number of scrollback rows currently stored.
    #[must_use]
    pub fn scrollback_len(&self) -> usize {
        self.parser.screen().scrollback_len()
    }

    /// Returns the maximum number of scrollback rows this terminal can store.
    #[must_use]
    pub fn scrollback_capacity(&self) -> usize {
        self.parser.screen().scrollback_capacity()
    }

    /// Returns the current scrollback offset.
    #[must_use]
    pub fn scrollback(&self) -> usize {
        self.parser.screen().scrollback()
    }

    /// Scrolls the terminal to the given scrollback offset.
    ///
    /// The value is clamped by `vt100` to the available history.
    pub fn set_scrollback(&mut self, rows: usize) {
        self.parser.screen_mut().set_scrollback(rows);
    }

    /// Scrolls the viewport towards older output.
    pub fn scroll_back(&mut self, rows: usize) {
        let offset = self.scrollback().saturating_add(rows);
        self.set_scrollback(offset);
    }

    /// Scrolls the viewport towards the live terminal view.
    pub fn scroll_forward(&mut self, rows: usize) {
        let offset = self.scrollback().saturating_sub(rows);
        self.set_scrollback(offset);
    }

    /// Clears the scrollback history and returns to the live view.
    pub fn clear_scrollback(&mut self) {
        self.parser.screen_mut().clear_scrollback();
    }
}

impl Default for EmbeddedTerminal {
    fn default() -> Self {
        Self::new(24, 80)
    }
}

impl fmt::Debug for EmbeddedTerminal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddedTerminal")
            .field("size", &self.size())
            .field("cursor_position", &self.cursor_position())
            .field("alternate_screen", &self.alternate_screen())
            .field("scrollback_len", &self.scrollback_len())
            .finish_non_exhaustive()
    }
}

impl Widget for &EmbeddedTerminal {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut state = TerminalState::new();
        StatefulWidget::render(self, area, buf, &mut state);
    }
}

impl StatefulWidget for &EmbeddedTerminal {
    type State = TerminalState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut Self::State) {
        let area = area.intersection(buf.area);
        if area.is_empty() {
            return;
        }

        let inner = self.block.as_ref().map_or(area, |block| block.inner(area));
        let available = self
            .scrollback_len()
            .saturating_sub(self.parser.screen().scrollback());
        state.scrollback = state.scrollback.min(available);

        let snapshot = ScreenSnapshot::new(self.parser.screen(), state.scrollback, inner);
        let cursor = TermCursor::default()
            .symbol(self.cursor.symbol.clone())
            .style(self.cursor.style)
            .overlay_style(self.cursor.overlay_style)
            .visibility(self.cursor.visible);

        let pseudo = PseudoTerminal::new(&snapshot).cursor(cursor);
        let pseudo = match &self.block {
            Some(block) => pseudo.block(block.clone()),
            None => pseudo,
        };
        pseudo.render(area, buf);

        if let Some(style) = self.style {
            apply_base_style(inner, buf, style);
        }
    }
}

fn nonzero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap_or(NonZeroU16::MIN)
}

fn apply_base_style(area: Rect, buf: &mut Buffer, style: Style) {
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            let is_empty = cell.symbol() == " "
                && cell.fg == Color::Reset
                && cell.bg == Color::Reset
                && cell.modifier.is_empty();
            if is_empty {
                cell.set_style(style);
            }
        }
    }
}

/// A snapshot of the visible part of a `vt100` screen.
///
/// `tui-term` 0.3 implements its `Screen` trait only for the `vt100` version it
/// was built against (0.16). This adapter clones the screen, applies the
/// requested scrollback offset, and clones the cells that will actually be
/// rendered into the area. It then implements the same trait for `vt100` 0.18.
struct ScreenSnapshot {
    screen: VtScreen,
    rows: u16,
    cols: u16,
    cells: Vec<SnapshotCell>,
}

impl ScreenSnapshot {
    fn new(screen: &VtScreen, offset: usize, area: Rect) -> Self {
        let mut screen = screen.clone();
        let target = screen.scrollback().saturating_add(offset);
        screen.set_scrollback(target);

        let rows = area.height;
        let cols = area.width;
        let mut cells = Vec::with_capacity(usize::from(rows) * usize::from(cols));

        for row in 0..rows {
            for col in 0..cols {
                cells.push(SnapshotCell(screen.cell(row, col).cloned()));
            }
        }

        Self {
            screen,
            rows,
            cols,
            cells,
        }
    }
}

impl Screen for ScreenSnapshot {
    type C = SnapshotCell;

    fn cell(&self, row: u16, col: u16) -> Option<&Self::C> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        let index = usize::from(row) * usize::from(self.cols) + usize::from(col);
        self.cells.get(index)
    }

    fn hide_cursor(&self) -> bool {
        self.screen.hide_cursor()
    }

    fn cursor_position(&self) -> (u16, u16) {
        let (row, col) = self.screen.cursor_position();
        let scrollback = u16::try_from(self.screen.scrollback()).unwrap_or(u16::MAX);
        let row = row.saturating_add(scrollback);
        if row >= self.rows || col >= self.cols {
            return (u16::MAX, u16::MAX);
        }
        (row, col)
    }

    fn cursor_shape(&self) -> CursorShape {
        match self.screen.cursor_style() {
            VtCursorStyle::Default => CursorShape::Default,
            VtCursorStyle::BlinkBlock => CursorShape::BlinkingBlock,
            VtCursorStyle::SteadyBlock => CursorShape::SteadyBlock,
            VtCursorStyle::BlinkUnderline => CursorShape::BlinkingUnderline,
            VtCursorStyle::SteadyUnderline => CursorShape::SteadyUnderline,
            VtCursorStyle::BlinkVerticalBar => CursorShape::BlinkingBar,
            VtCursorStyle::SteadyVerticalBar => CursorShape::SteadyBar,
        }
    }
}

struct SnapshotCell(Option<vt100::Cell>);

impl TermCell for SnapshotCell {
    fn has_contents(&self) -> bool {
        self.0.as_ref().is_some_and(vt100::Cell::has_contents)
    }

    fn apply(&self, cell: &mut BufferCell) {
        let Some(source) = &self.0 else {
            return;
        };
        if source.has_contents() {
            cell.set_symbol(source.contents());
        }

        let mut modifier = Modifier::empty();
        if source.bold() {
            modifier |= Modifier::BOLD;
        }
        if source.dim() {
            modifier |= Modifier::DIM;
        }
        if source.italic() {
            modifier |= Modifier::ITALIC;
        }
        if source.underline() {
            modifier |= Modifier::UNDERLINED;
        }
        if source.inverse() {
            modifier |= Modifier::REVERSED;
        }

        cell.set_style(
            Style::default()
                .fg(map_color(source.fgcolor()))
                .bg(map_color(source.bgcolor()))
                .add_modifier(modifier),
        );
    }
}

fn map_color(color: VtColor) -> Color {
    match color {
        VtColor::Default => Color::Reset,
        VtColor::Idx(index) => Color::Indexed(index),
        VtColor::Rgb(red, green, blue) => Color::Rgb(red, green, blue),
    }
}
