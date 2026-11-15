//! A scrollable code viewer with syntax highlighting and optional line
//! numbers.

use std::cell::RefCell;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{StatefulWidget, Widget};
use unicode_width::UnicodeWidthChar;

use crate::highlight::{HighlightSpan, Language, SyntaxHighlighter, plain_lines};
use crate::theme::SyntaxTheme;

const TAB_WIDTH: u16 = 4;

/// A position in the logical text of a [`Code`] widget.
///
/// `column` is measured in terminal display cells, from the start of the
/// logical line. Tabs count as [`TAB_WIDTH`] cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition {
    pub line: usize,
    pub column: usize,
}

impl TextPosition {
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// A selection between two [`TextPosition`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub start: TextPosition,
    pub end: TextPosition,
}

impl TextSelection {
    pub const fn new(start: TextPosition, end: TextPosition) -> Self {
        Self { start, end }
    }

    fn normalized(self) -> (TextPosition, TextPosition) {
        if self.start <= self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        }
    }
}

/// Scroll state for rendering a [`Code`] with
/// [`StatefulWidget`](ratatui::widgets::StatefulWidget).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CodeState {
    /// Number of visual rows scrolled down from the top.
    pub scroll: u16,
    /// When true the renderer clamps `scroll` to the bottom.
    pub follow_tail: bool,
}

impl CodeState {
    pub const fn new() -> Self {
        Self {
            scroll: 0,
            follow_tail: false,
        }
    }

    pub fn scroll_up(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_sub(rows);
        self.follow_tail = false;
    }

    pub fn scroll_down(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_add(rows);
        self.follow_tail = false;
    }

    pub fn scroll_to_top(&mut self) {
        self.scroll = 0;
        self.follow_tail = false;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll = u16::MAX;
        self.follow_tail = true;
    }

    pub fn set_follow_tail(&mut self, follow: bool) {
        self.follow_tail = follow;
        if follow {
            self.scroll = u16::MAX;
        }
    }
}

#[derive(Debug, Default)]
struct ParseState {
    highlighter: Option<SyntaxHighlighter>,
    cache: Option<Vec<Vec<HighlightSpan>>>,
}

#[derive(Debug, Clone)]
struct StyledSpan {
    text: String,
    style: Style,
}

#[derive(Debug, Clone)]
struct VisualLine {
    logical_line: usize,
    line_number: Option<usize>,
    /// Display-cell offset of this row within its logical line.
    column_start: u16,
    spans: Vec<StyledSpan>,
}

/// A code viewer with tree-sitter highlighting, line numbers, wrapping and
/// selection.
///
/// # Example
///
/// ```
/// use promptui_code::Code;
///
/// let code = Code::new("fn main() {}\n").with_filetype("rust");
/// assert_eq!(code.line_count(), 2);
/// ```
pub struct Code {
    source: String,
    filetype: String,
    line_numbers: bool,
    min_line_number_digits: usize,
    gutter_padding: usize,
    wrap: bool,
    scroll: u16,
    follow_tail: bool,
    finished: bool,
    theme: SyntaxTheme,
    selection: Option<TextSelection>,
    parse: RefCell<ParseState>,
}

impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Code")
            .field("filetype", &self.filetype)
            .field("line_count", &self.line_count())
            .field("line_numbers", &self.line_numbers)
            .field("wrap", &self.wrap)
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

impl Code {
    /// Create a code viewer with plain-text highlighting.
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            filetype: String::new(),
            line_numbers: true,
            min_line_number_digits: 1,
            gutter_padding: 1,
            wrap: false,
            scroll: 0,
            follow_tail: false,
            finished: false,
            theme: SyntaxTheme::default(),
            selection: None,
            parse: RefCell::new(ParseState {
                highlighter: Some(SyntaxHighlighter::new()),
                cache: None,
            }),
        }
    }

    /// Set the filetype used for language detection (for example `rust`).
    pub fn with_filetype(mut self, filetype: impl Into<String>) -> Self {
        self.set_filetype(filetype);
        self
    }

    /// Enable or disable line numbers.
    pub fn with_line_numbers(mut self, line_numbers: bool) -> Self {
        self.line_numbers = line_numbers;
        self
    }

    /// Enable or disable wrapping.
    pub fn with_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Set the syntax and chrome theme.
    pub fn with_theme(mut self, theme: SyntaxTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Set an initial selection.
    pub fn with_selection(mut self, selection: Option<TextSelection>) -> Self {
        self.selection = selection.map(|selection| TextSelection {
            start: selection.normalized().0,
            end: selection.normalized().1,
        });
        self
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn filetype(&self) -> &str {
        &self.filetype
    }

    /// The detected syntax language. Unknown filetypes map to
    /// [`Language::Plain`].
    pub fn language(&self) -> Language {
        Language::from_name(&self.filetype)
    }

    /// Number of logical lines, including a trailing empty line if the source
    /// ends in a newline.
    pub fn line_count(&self) -> usize {
        self.source.split('\n').count()
    }

    pub fn set_source(&mut self, source: impl Into<String>) {
        self.source = source.into();
        self.invalidate();
    }

    /// Append text to the source. Useful for streaming output.
    pub fn push_str(&mut self, text: &str) {
        self.source.push_str(text);
        self.invalidate();
    }

    pub fn set_filetype(&mut self, filetype: impl Into<String>) {
        self.filetype = filetype.into();
        self.invalidate();
    }

    pub fn set_line_numbers(&mut self, enabled: bool) {
        self.line_numbers = enabled;
    }

    pub const fn line_numbers(&self) -> bool {
        self.line_numbers
    }

    /// Minimum number of digit columns reserved for line numbers.
    pub fn set_min_line_number_digits(&mut self, digits: usize) {
        self.min_line_number_digits = digits.max(1);
    }

    /// Number of spaces between the line number and the gutter separator.
    pub fn set_gutter_padding(&mut self, padding: usize) {
        self.gutter_padding = padding;
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
    }

    pub fn wrap(&self) -> bool {
        self.wrap
    }

    pub fn set_theme(&mut self, theme: SyntaxTheme) {
        self.theme = theme;
    }

    pub fn theme(&self) -> &SyntaxTheme {
        &self.theme
    }

    pub fn set_selection(&mut self, selection: Option<TextSelection>) {
        self.selection = selection.map(|selection| TextSelection {
            start: selection.normalized().0,
            end: selection.normalized().1,
        });
    }

    pub fn selection(&self) -> Option<TextSelection> {
        self.selection
    }

    pub fn scroll(&self) -> u16 {
        self.scroll
    }

    pub fn set_scroll(&mut self, scroll: u16) {
        self.scroll = scroll;
        self.follow_tail = false;
    }

    pub fn scroll_up(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_sub(rows);
        self.follow_tail = false;
    }

    pub fn scroll_down(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_add(rows);
        self.follow_tail = false;
    }

    pub fn scroll_to_top(&mut self) {
        self.scroll = 0;
        self.follow_tail = false;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll = u16::MAX;
        self.follow_tail = true;
    }

    pub fn set_follow_tail(&mut self, follow: bool) {
        self.follow_tail = follow;
        if follow {
            self.scroll = u16::MAX;
        }
    }

    pub const fn follow_tail(&self) -> bool {
        self.follow_tail
    }

    /// Stop retaining the tree-sitter parser and its parse state.
    ///
    /// The currently highlighted output is kept, so rendering does not change.
    /// Subsequent source edits are rendered as plain text until a new
    /// highlighter is created (for example by building a new `Code`).
    pub fn finish(&mut self) {
        let mut state = self.parse.borrow_mut();
        if state.cache.is_none() {
            state.cache = Some(Self::compute_lines(
                &mut state.highlighter,
                &self.source,
                self.language(),
            ));
        }
        state.highlighter = None;
        drop(state);
        self.finished = true;
    }

    /// Whether [`finish`](Self::finish) has been called.
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// Whether a tree-sitter parser is still retained.
    pub fn retains_parse_state(&self) -> bool {
        self.parse.borrow().highlighter.is_some()
    }

    /// Highlighted spans, one vector per logical line.
    pub fn highlighted_lines(&self) -> Vec<Vec<HighlightSpan>> {
        let mut state = self.parse.borrow_mut();
        if state.cache.is_none() {
            state.cache = Some(Self::compute_lines(
                &mut state.highlighter,
                &self.source,
                self.language(),
            ));
        }
        state.cache.clone().unwrap_or_default()
    }

    fn compute_lines(
        highlighter: &mut Option<SyntaxHighlighter>,
        source: &str,
        language: Language,
    ) -> Vec<Vec<HighlightSpan>> {
        match highlighter {
            Some(highlighter) => highlighter.highlight_lines(language, source),
            None => plain_lines(source),
        }
    }

    fn invalidate(&mut self) {
        self.parse.borrow_mut().cache = None;
    }

    /// Total number of visual rows needed at `width`.
    pub fn content_height(&self, width: u16) -> u16 {
        let lines = self.highlighted_lines();
        let rows = self.visual_lines_from(&lines, width);
        rows.len().min(u16::MAX as usize) as u16
    }

    /// Extract the currently selected text, using display-cell columns.
    pub fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        let (start, end) = selection.normalized();
        let lines = self.logical_text_lines();
        let last_line = lines.len().saturating_sub(1);

        let mut out = String::new();
        for line_index in start.line..=end.line.min(last_line) {
            if line_index != start.line {
                out.push('\n');
            }
            let Some(line) = lines.get(line_index) else {
                continue;
            };
            let from = if line_index == start.line {
                start.column
            } else {
                0
            };
            let to = if line_index == end.line {
                end.column
            } else {
                usize::MAX
            };
            out.push_str(&slice_display_cells(line, from, to));
        }
        Some(out)
    }

    fn logical_text_lines(&self) -> Vec<String> {
        self.source
            .split('\n')
            .map(|line| {
                let mut out = String::new();
                let mut column = 0u16;
                for ch in line.chars() {
                    if ch == '\t' {
                        let spaces = TAB_WIDTH - (column % TAB_WIDTH);
                        for _ in 0..spaces {
                            out.push(' ');
                        }
                        column += spaces;
                    } else if ch != '\r' {
                        out.push(ch);
                        column = column.saturating_add(char_width(ch));
                    }
                }
                out
            })
            .collect()
    }

    fn number_digits(&self, line_count: usize) -> usize {
        let mut digits = 1;
        let mut value = line_count.max(1);
        while value >= 10 {
            value /= 10;
            digits += 1;
        }
        digits.max(self.min_line_number_digits)
    }

    fn gutter_width(&self, digits: usize) -> u16 {
        if self.line_numbers {
            (digits as u16)
                .saturating_add(self.gutter_padding as u16)
                .saturating_add(2)
        } else {
            0
        }
    }

    fn visual_lines_from(&self, lines: &[Vec<HighlightSpan>], width: u16) -> Vec<VisualLine> {
        let digits = self.number_digits(lines.len());
        let gutter = self.gutter_width(digits);
        let content_width = width.saturating_sub(gutter).max(1) as usize;
        let mut visual = Vec::new();

        for (index, line) in lines.iter().enumerate() {
            let spans = expand_spans(line, &self.theme);
            if self.wrap {
                let rows = wrap_spans(&spans, content_width);
                for (row, (column_start, row_spans)) in rows.into_iter().enumerate() {
                    visual.push(VisualLine {
                        logical_line: index,
                        line_number: if row == 0 { Some(index + 1) } else { None },
                        column_start,
                        spans: row_spans,
                    });
                }
            } else {
                visual.push(VisualLine {
                    logical_line: index,
                    line_number: Some(index + 1),
                    column_start: 0,
                    spans,
                });
            }
        }

        // `split('\n')` yields a final empty line for newline-terminated
        // sources. Hide that line for display purposes.
        if self.source.ends_with('\n')
            && visual.len() > 1
            && visual
                .last()
                .is_some_and(|line| line.spans.iter().all(|span| span.text.is_empty()))
        {
            visual.pop();
        }
        visual
    }

    fn render_with(&self, area: Rect, buf: &mut Buffer, scroll: u16, follow_tail: bool) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        let background = self.theme.background.patch(self.theme.text);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ");
                    cell.set_style(background);
                }
            }
        }

        let lines = self.highlighted_lines();
        let visual = self.visual_lines_from(&lines, area.width);
        let height = area.height as usize;
        let max_scroll = visual.len().saturating_sub(height);
        let offset = if follow_tail {
            max_scroll
        } else {
            (scroll as usize).min(max_scroll)
        };

        let digits = self.number_digits(lines.len());
        let gutter = self.gutter_width(digits);

        for (row, line) in visual.iter().enumerate().skip(offset).take(height) {
            let y = area.y + (row - offset) as u16;
            self.render_gutter(buf, area, y, line, digits);
            let mut x = area.x.saturating_add(gutter);
            let mut column = line.column_start;

            'spans: for span in &line.spans {
                let style = background.patch(span.style);
                for ch in span.text.chars() {
                    let cell_width = char_width(ch);
                    if cell_width == 0 {
                        continue;
                    }
                    if x.saturating_add(cell_width) > area.right() {
                        break 'spans;
                    }
                    let mut cell_style = style;
                    if self.is_selected(line.logical_line, column) {
                        cell_style = cell_style.patch(self.theme.selection);
                    }
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_symbol(&ch.to_string());
                        cell.set_style(cell_style);
                    }
                    x = x.saturating_add(cell_width);
                    column = column.saturating_add(cell_width);
                }
            }
        }
    }

    fn render_gutter(
        &self,
        buf: &mut Buffer,
        area: Rect,
        y: u16,
        line: &VisualLine,
        digits: usize,
    ) {
        let base = self.theme.background.patch(self.theme.text);
        let mut x = area.x;
        if self.line_numbers {
            let number = match line.line_number {
                Some(number) => format!("{number:>digits$}"),
                None => " ".repeat(digits),
            };
            set_clipped(
                buf,
                x,
                y,
                area.right(),
                &number,
                base.patch(self.theme.line_number),
            );
            x = x.saturating_add(digits as u16);
            if self.gutter_padding > 0 {
                set_clipped(
                    buf,
                    x,
                    y,
                    area.right(),
                    &" ".repeat(self.gutter_padding),
                    base,
                );
                x = x.saturating_add(self.gutter_padding as u16);
            }
            set_clipped(buf, x, y, area.right(), "│ ", base.patch(self.theme.gutter));
        }
    }

    fn is_selected(&self, line: usize, column: u16) -> bool {
        let Some(selection) = self.selection else {
            return false;
        };
        let (start, end) = selection.normalized();
        let position = (line, column as usize);
        position >= (start.line, start.column) && position < (end.line, end.column)
    }
}

impl Widget for &Code {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_with(area, buf, self.scroll, self.follow_tail);
    }
}

impl StatefulWidget for &Code {
    type State = CodeState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut CodeState) {
        self.render_with(area, buf, state.scroll, state.follow_tail);
        let lines = self.highlighted_lines();
        let visual = self.visual_lines_from(&lines, area.width);
        let max_scroll = visual.len().saturating_sub(area.height as usize);
        if state.follow_tail {
            state.scroll = max_scroll.min(u16::MAX as usize) as u16;
        } else {
            state.scroll = (state.scroll as usize).min(max_scroll) as u16;
        }
    }
}

fn set_clipped(buf: &mut Buffer, x: u16, y: u16, right: u16, text: &str, style: Style) {
    if x >= right {
        return;
    }
    let width = right.saturating_sub(x) as usize;
    buf.set_stringn(x, y, text, width, style);
}

fn char_width(ch: char) -> u16 {
    UnicodeWidthChar::width(ch).unwrap_or(0) as u16
}

fn expand_spans(spans: &[HighlightSpan], theme: &SyntaxTheme) -> Vec<StyledSpan> {
    let mut out: Vec<StyledSpan> = Vec::new();
    let mut column = 0u16;
    for span in spans {
        let style = theme.style(span.style);
        for ch in span.text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\t' {
                let spaces = TAB_WIDTH - (column % TAB_WIDTH);
                push_styled(&mut out, &" ".repeat(spaces as usize), style);
                column = column.saturating_add(spaces);
            } else {
                push_styled(&mut out, &ch.to_string(), style);
                column = column.saturating_add(char_width(ch));
            }
        }
    }
    out
}

fn push_styled(spans: &mut Vec<StyledSpan>, text: &str, style: Style) {
    if let Some(last) = spans.last_mut()
        && last.style == style
    {
        last.text.push_str(text);
        return;
    }
    spans.push(StyledSpan {
        text: text.to_string(),
        style,
    });
}

fn wrap_spans(spans: &[StyledSpan], width: usize) -> Vec<(u16, Vec<StyledSpan>)> {
    let width = width.max(1);
    let chars: Vec<(char, Style)> = spans
        .iter()
        .flat_map(|span| span.text.chars().map(|ch| (ch, span.style)))
        .collect();

    if chars.is_empty() {
        return vec![(0, Vec::new())];
    }

    let mut rows = Vec::new();
    let mut row: Vec<StyledSpan> = Vec::new();
    let mut row_width = 0usize;
    let mut row_start = 0usize;
    let mut column = 0usize;

    for (ch, style) in chars {
        let cell_width = char_width(ch) as usize;
        if row_width > 0 && row_width + cell_width > width {
            rows.push((row_start.min(u16::MAX as usize) as u16, row));
            row = Vec::new();
            row_width = 0;
            row_start = column;
        }
        push_styled(&mut row, &ch.to_string(), style);
        row_width += cell_width;
        column += cell_width;
    }
    rows.push((row_start.min(u16::MAX as usize) as u16, row));
    rows
}

fn slice_display_cells(line: &str, from: usize, to: usize) -> String {
    let mut out = String::new();
    let mut column = 0usize;
    for ch in line.chars() {
        let width = char_width(ch) as usize;
        let start = column;
        let end = column + width.max(1);
        if start >= to {
            break;
        }
        if start >= from {
            out.push(ch);
        }
        column = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;

    fn buffer_text(buffer: &Buffer) -> String {
        let area = buffer.area;
        let mut out = String::new();
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(cell) = buffer.cell((x, y)) {
                    out.push_str(cell.symbol());
                }
            }
            out.push('\n');
        }
        out
    }

    fn render(code: &Code, width: u16, height: u16) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        Widget::render(code, area, &mut buffer);
        buffer_text(&buffer)
    }

    #[test]
    fn renders_line_numbers_and_syntax_text() {
        let code = Code::new("fn main() {}\nlet x = 1;\n").with_filetype("rust");
        let text = render(&code, 30, 4);
        assert!(text.contains("1 │ fn main() {}"));
        assert!(text.contains("2 │ let x = 1;"));
        assert!(
            !text.contains("3 │"),
            "trailing empty line should be hidden"
        );
    }

    #[test]
    fn line_numbers_can_be_disabled() {
        let code = Code::new("alpha\nbeta\n").with_line_numbers(false);
        let text = render(&code, 20, 2);
        assert!(text.contains("alpha"));
        assert!(text.contains("beta"));
        assert!(!text.contains('│'));
    }

    #[test]
    fn min_line_number_digits_pads_the_gutter() {
        let mut code = Code::new("x\n").with_line_numbers(true);
        code.set_min_line_number_digits(4);
        let text = render(&code, 20, 1);
        assert!(text.starts_with("   1 │ x"), "got {text:?}");
    }

    #[test]
    fn scrolling_shows_later_lines() {
        let mut code = Code::new("one\ntwo\nthree\nfour\n");
        code.scroll_down(2);
        let text = render(&code, 20, 2);
        assert!(text.contains("three"));
        assert!(text.contains("four"));
        assert!(!text.contains("one "));
    }

    #[test]
    fn follow_tail_pins_the_bottom() {
        let mut code = Code::new("one\ntwo\nthree\nfour\n");
        code.set_follow_tail(true);
        let text = render(&code, 20, 2);
        assert!(text.contains("three"));
        assert!(text.contains("four"));
    }

    #[test]
    fn wrapping_wraps_and_keeps_gutter_only_on_first_row() {
        let mut code = Code::new("abcdefghij\n").with_line_numbers(false);
        code.set_wrap(true);
        assert_eq!(code.content_height(4), 3);
        let text = render(&code, 4, 3);
        assert_eq!(text, "abcd\nefgh\nij  \n");
    }

    #[test]
    fn selection_extracts_text_across_lines() {
        let mut code = Code::new("alpha\nbeta\ngamma\n");
        code.set_selection(Some(TextSelection::new(
            TextPosition::new(0, 2),
            TextPosition::new(2, 3),
        )));
        assert_eq!(code.selected_text().as_deref(), Some("pha\nbeta\ngam"));
    }

    #[test]
    fn selection_is_highlighted_in_the_buffer() {
        let mut code = Code::new("abc\n").with_line_numbers(false);
        code.set_selection(Some(TextSelection::new(
            TextPosition::new(0, 0),
            TextPosition::new(0, 2),
        )));
        let area = Rect::new(0, 0, 3, 1);
        let mut buffer = Buffer::empty(area);
        Widget::render(&code, area, &mut buffer);
        let cell = buffer.cell((0, 0));
        assert!(cell.is_some_and(|cell| cell.style().bg.is_some()));
    }

    #[test]
    fn finish_keeps_output_but_drops_parser() {
        let mut code = Code::new("fn main() {}\n").with_filetype("rust");
        let before = render(&code, 30, 1);
        assert!(code.retains_parse_state());
        code.finish();
        assert!(!code.retains_parse_state());
        assert!(code.is_finished());
        let after = render(&code, 30, 1);
        assert_eq!(before, after);
    }

    #[test]
    fn editing_after_finish_falls_back_to_plain_text() {
        let mut code = Code::new("let x = 1;\n").with_filetype("rust");
        code.finish();
        code.push_str("let y = 2;\n");
        let text = render(&code, 30, 2);
        assert!(text.contains("let y = 2;"));
    }

    #[test]
    fn code_state_scroll_clamps_to_content() {
        let code = Code::new("one\ntwo\nthree\n");
        let mut state = CodeState::new();
        state.scroll_down(100);
        let area = Rect::new(0, 0, 20, 2);
        let mut buffer = Buffer::empty(area);
        StatefulWidget::render(&code, area, &mut buffer, &mut state);
        assert_eq!(state.scroll, 1);
    }

    #[test]
    fn syntax_theme_is_applied_to_rendered_tokens() {
        let code = Code::new("fn main() {}\n")
            .with_filetype("rust")
            .with_line_numbers(false);
        let area = Rect::new(0, 0, 20, 1);
        let mut buffer = Buffer::empty(area);
        Widget::render(&code, area, &mut buffer);
        let keyword = buffer.cell((0, 0)).map(|cell| cell.style().fg);
        assert_eq!(keyword, Some(SyntaxTheme::default().keyword.fg));
    }

    #[test]
    fn unknown_language_renders_plain() {
        let code = Code::new("hello\n").with_filetype("brainfuck");
        assert_eq!(code.language(), Language::Plain);
        let text = render(&code, 20, 1);
        assert!(text.contains("hello"));
    }
}
