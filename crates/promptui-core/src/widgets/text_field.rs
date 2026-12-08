use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Widget;
use unicode_width::UnicodeWidthChar;

use crate::input::{ClickKind, Input, MouseButton, MouseEvent};
use crate::selection::{self, Extmark, ExtmarkId, ExtmarkKind, ExtmarkSet, Position, Selection};
use crate::theme::Theme;
use crate::widgets::scrollbar::Scrollbar;

// Re-export for backwards compatibility.
pub use crate::widgets::padding::Padding;

/// Left border character matching OpenCode's style.
const LEFT_BORDER: &str = "\u{2503}"; // ┃

/// Border occupies 1 column.
const BORDER_WIDTH: u16 = 1;

/// Scrollbar occupies 1 column on the right when visible.
const SCROLLBAR_WIDTH: u16 = 1;

/// Reserve 1 column for the cursor so wrapping treats the cursor like a character.
const CURSOR_RESERVE: u16 = 1;

/// Default number of columns between tab stops.
const DEFAULT_TAB_WIDTH: u16 = 4;

/// Result of processing an input event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextFieldAction {
    /// The input was consumed but no special action occurred.
    Edited,
    /// The user pressed Enter; contains the submitted text.
    Submit(String),
    /// The input was not recognized or not consumed.
    Ignored,
}

/// Callback for per-character style overrides during rendering.
///
/// Called with `(logical_line, char_offset, char)` for each character.
/// Return `Some(style)` to override the default text style for that character,
/// or `None` to use the default. The returned style is patched onto the base
/// text style, so you only need to set the attributes you want to change
/// (e.g. just foreground color). Extmark styles are patched after this callback
/// and selection/cursor modifiers after that.
pub type StyleFn = Box<dyn Fn(usize, usize, char) -> Option<Style>>;

/// A restorable snapshot of a [`TextField`].
///
/// Restoring a snapshot replaces the buffer, cursor, selection and scroll
/// offset in one step, without replaying characters. Extmarks are not part of
/// the snapshot and are cleared by [`TextField::set_state`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFieldState {
    /// The full text, with logical lines joined by newlines.
    pub content: String,
    /// The cursor position, unless a non-empty selection overrides it.
    pub cursor: Position,
    /// The active selection, if any.
    pub selection: Option<Selection>,
    /// The visual line scrolled out of view at the top.
    pub scroll_offset: u16,
}

/// A complete restorable edit state, including extmarks.
///
/// This is crate-private because [`crate::text_input::TextInputState`] owns the
/// undo policy. The public [`TextFieldState`] snapshot intentionally omits
/// extmarks; an undo restores them so an edit that moved or removed a mark is
/// fully reversed.
#[derive(Clone, Debug)]
pub(crate) struct UndoSnapshot {
    pub(crate) state: TextFieldState,
    pub(crate) extmarks: ExtmarkSet,
}

/// A word-wrapping text input widget with dynamic height.
///
/// Owns its state (text content, cursor position, selection, extmarks) and
/// renders by reference. Inspired by ratatui-textarea but with built-in word
/// wrapping, theme support, and Enter/Shift+Enter distinction.
pub struct TextField {
    lines: Vec<String>,
    cursor: (usize, usize), // (logical_row, char_offset)
    /// Fixed end of the current selection, if any.
    selection_anchor: Option<(usize, usize)>,
    theme: Theme,
    padding: Padding,
    border_color: Color,
    min_height: u16,
    max_height: u16,
    focused: bool,
    scroll_offset: u16, // visual lines scrolled from top
    last_content_width: u16,
    style_fn: Option<StyleFn>,
    /// When true, collapses to min_height regardless of content.
    summary_mode: bool,
    /// Maximum number of characters in the buffer, including newlines.
    max_length: Option<usize>,
    /// Number of columns between tab stops.
    tab_width: u16,
    /// Ranges that move with edits.
    extmarks: ExtmarkSet,
}

impl TextField {
    pub fn new(theme: Theme) -> Self {
        Self {
            lines: vec![String::new()],
            cursor: (0, 0),
            selection_anchor: None,
            border_color: theme.primary,
            theme,
            padding: Padding::default(),
            min_height: 3,
            max_height: 8,
            focused: true,
            scroll_offset: 0,
            last_content_width: 0,
            style_fn: None,
            summary_mode: false,
            max_length: None,
            tab_width: DEFAULT_TAB_WIDTH,
            extmarks: ExtmarkSet::new(),
        }
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn set_padding(&mut self, padding: Padding) {
        self.padding = padding;
    }

    pub fn set_border_color(&mut self, color: Color) {
        self.border_color = color;
    }

    pub fn set_min_height(&mut self, min: u16) {
        self.min_height = min;
    }

    pub fn set_max_height(&mut self, max: u16) {
        self.max_height = max;
    }

    /// When true, `required_height` returns `min_height + padding` regardless of content.
    pub fn set_summary_mode(&mut self, summary: bool) {
        self.summary_mode = summary;
    }

    /// Set a callback for per-character style overrides.
    ///
    /// See [`StyleFn`] for details.
    pub fn set_style_fn(&mut self, f: impl Fn(usize, usize, char) -> Option<Style> + 'static) {
        self.style_fn = Some(Box::new(f));
    }

    /// Limits the buffer to `max` characters, including newlines.
    ///
    /// Inserting text replaces the current selection first and is then truncated
    /// when it would exceed the limit.
    pub fn set_max_length(&mut self, max: usize) {
        self.max_length = Some(max);
    }

    /// Removes the maximum length limit.
    pub fn clear_max_length(&mut self) {
        self.max_length = None;
    }

    /// The current maximum length, if any.
    pub fn max_length(&self) -> Option<usize> {
        self.max_length
    }

    /// Sets the number of columns between tab stops (minimum 1).
    pub fn set_tab_width(&mut self, width: u16) {
        self.tab_width = width.max(1);
    }

    /// The number of columns between tab stops.
    pub fn tab_width(&self) -> u16 {
        self.tab_width
    }

    /// Returns the text content, joining logical lines with newlines.
    pub fn content(&self) -> String {
        self.lines.join("\n")
    }

    /// Clears the text field, selection, and extmarks, and resets the cursor.
    pub fn clear(&mut self) {
        self.lines = vec![String::new()];
        self.cursor = (0, 0);
        self.selection_anchor = None;
        self.scroll_offset = 0;
        self.extmarks.clear();
    }

    // --- Snapshot API ---

    /// Returns a restorable snapshot of the content, cursor, selection and
    /// scroll offset.
    pub fn state(&self) -> TextFieldState {
        TextFieldState {
            content: self.content(),
            cursor: self.cursor(),
            selection: self.selection(),
            scroll_offset: self.scroll_offset,
        }
    }

    /// Restores a snapshot.
    ///
    /// Content is split into logical lines without replaying input events.
    /// Positions are clamped to the restored text. A non-empty selection's
    /// active end becomes the cursor; otherwise `state.cursor` is used. Extmarks
    /// are cleared because they refer to the previous buffer.
    pub fn set_state(&mut self, state: TextFieldState) {
        self.lines = state.content.split('\n').map(str::to_string).collect();
        self.cursor = self.clamp_position(state.cursor).into();
        self.selection_anchor = None;
        if let Some(selection) = state.selection {
            let anchor = self.clamp_position(selection.anchor());
            let cursor = self.clamp_position(selection.cursor());
            self.cursor = cursor.into();
            if anchor != cursor {
                self.selection_anchor = Some(anchor.into());
            }
        }
        self.scroll_offset = state.scroll_offset;
        self.extmarks.clear();
    }

    /// Replaces the buffer and moves the cursor, clearing the selection and
    /// extmarks and resetting the scroll offset.
    pub fn set_content(&mut self, content: &str, cursor: Position) {
        self.set_state(TextFieldState {
            content: content.to_string(),
            cursor,
            selection: None,
            scroll_offset: 0,
        });
    }

    /// Captures the complete editable state for the composer's undo buffer.
    pub(crate) fn undo_snapshot(&self) -> UndoSnapshot {
        UndoSnapshot {
            state: self.state(),
            extmarks: self.extmarks.clone(),
        }
    }

    /// Restores a snapshot captured by [`Self::undo_snapshot`].
    ///
    /// Unlike [`Self::set_state`], this keeps the extmarks that belonged to the
    /// restored buffer.
    pub(crate) fn restore_undo_snapshot(&mut self, snapshot: UndoSnapshot) {
        let extmarks = snapshot.extmarks;
        self.set_state(snapshot.state);
        self.extmarks = extmarks;
    }

    /// Whether the content wraps to more than one visual line at `width`
    /// (the total widget width, including border and scrollbar).
    pub fn is_multiline(&self, width: u16) -> bool {
        self.lines.len() > 1 || self.visual_line_count(width) > 1
    }

    // --- Selection API ---

    /// The cursor position.
    pub fn cursor(&self) -> Position {
        self.cursor.into()
    }

    /// Moves the cursor and clears any selection.
    pub fn set_cursor(&mut self, pos: Position) {
        let pos = self.clamp_position(pos);
        self.cursor = pos.into();
        self.selection_anchor = None;
    }

    /// The active selection, or `None` when the selection is collapsed.
    pub fn selection(&self) -> Option<Selection> {
        self.selection_anchor
            .map(|anchor| Selection::new(anchor.into(), self.cursor.into()))
            .filter(|selection| !selection.is_empty())
    }

    /// Whether a non-empty selection is active.
    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    /// Sets the selection and moves the cursor to its active end.
    ///
    /// A collapsed selection clears the selection.
    pub fn set_selection(&mut self, selection: Selection) {
        let anchor = self.clamp_position(selection.anchor());
        let cursor = self.clamp_position(selection.cursor());
        self.cursor = cursor.into();
        if anchor == cursor {
            self.selection_anchor = None;
        } else {
            self.selection_anchor = Some(anchor.into());
        }
    }

    /// Clears the selection without moving the cursor.
    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
    }

    /// Collapses the selection to its start (in buffer order) or to its end.
    ///
    /// Does nothing when there is no selection, leaving the cursor unchanged.
    pub fn collapse_selection(&mut self, to_end: bool) {
        if let Some(selection) = self.selection() {
            let (start, end) = selection.normalized();
            self.cursor = if to_end { end } else { start }.into();
        }
        self.selection_anchor = None;
    }

    /// Selects the entire buffer.
    pub fn select_all(&mut self) {
        let end = self.end_position();
        self.set_selection(Selection::new(Position::new(0, 0), end));
    }

    /// The currently selected text, or `None` when nothing is selected.
    pub fn selected_text(&self) -> Option<String> {
        self.selection()
            .map(|selection| selection.text(&self.lines))
    }

    /// Deletes the current selection. Returns whether anything was deleted.
    pub fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some(selection) => {
                let (start, end) = selection.normalized();
                self.replace_range(start, end, "")
            }
            None => false,
        }
    }

    // --- Extmark API ---

    /// Adds an extmark spanning `start..end`.
    pub fn add_extmark(&mut self, start: Position, end: Position, kind: ExtmarkKind) -> ExtmarkId {
        let start = self.clamp_position(start);
        let end = self.clamp_position(end);
        self.extmarks.add(start, end, kind)
    }

    /// Adds an extmark with an optional style patched over the text style.
    pub fn add_extmark_with_style(
        &mut self,
        start: Position,
        end: Position,
        kind: ExtmarkKind,
        style: Option<Style>,
    ) -> ExtmarkId {
        let start = self.clamp_position(start);
        let end = self.clamp_position(end);
        self.extmarks.add_with_style(start, end, kind, style)
    }

    /// Adds an atomic extmark spanning `start..end`.
    pub fn add_atomic_extmark(&mut self, start: Position, end: Position) -> ExtmarkId {
        self.add_extmark(start, end, ExtmarkKind::Atomic)
    }

    /// Removes an extmark by ID.
    pub fn remove_extmark(&mut self, id: ExtmarkId) -> bool {
        self.extmarks.remove(id)
    }

    /// Removes all extmarks.
    pub fn clear_extmarks(&mut self) {
        self.extmarks.clear();
    }

    /// Looks up an extmark by ID.
    pub fn extmark(&self, id: ExtmarkId) -> Option<&Extmark> {
        self.extmarks.get(id)
    }

    /// The full extmark set, for advanced queries.
    pub fn extmarks(&self) -> &ExtmarkSet {
        &self.extmarks
    }

    // --- Display-cell conversion ---

    /// The caret notation for a control character, e.g. `^L` for form feed.
    ///
    /// Returns `None` for non-ASCII control characters. Tabs use tab stops
    /// during rendering rather than caret notation, but are still representable
    /// by this function as `^I`.
    pub fn control_notation(ch: char) -> Option<String> {
        if ch.is_ascii_control() {
            let code = ch as u8;
            if code == 0x7f {
                Some("^?".to_string())
            } else {
                Some(format!("^{}", char::from(code + 0x40)))
            }
        } else {
            None
        }
    }

    /// The display width of `ch` when it starts at `cell_column`.
    ///
    /// Tabs advance to the next tab stop. ASCII control characters are shown
    /// using two-cell caret notation. Other characters use their Unicode width.
    pub fn char_display_width(&self, ch: char, cell_column: usize) -> usize {
        if ch == '\t' {
            let tab = usize::from(self.tab_width.max(1));
            tab - (cell_column % tab)
        } else if let Some(notation) = Self::control_notation(ch) {
            notation.chars().map(|c| c.width().unwrap_or(0)).sum()
        } else {
            ch.width().unwrap_or(0)
        }
    }

    /// Converts a character index within `text` to a display-cell offset.
    pub fn char_to_cell(&self, text: &str, char_index: usize) -> usize {
        let mut cell = 0;
        for ch in text.chars().take(char_index) {
            cell += self.char_display_width(ch, cell);
        }
        cell
    }

    /// Converts a display-cell offset within `text` to a character index.
    ///
    /// A cell inside a wide character or tab maps to the character's index
    /// (that is, the cursor is placed before the character).
    pub fn cell_to_char(&self, text: &str, cell_offset: usize) -> usize {
        let mut cell = 0;
        for (index, ch) in text.chars().enumerate() {
            if cell >= cell_offset {
                return index;
            }
            let width = self.char_display_width(ch, cell);
            if cell.saturating_add(width) > cell_offset {
                return index;
            }
            cell += width;
        }
        text.chars().count()
    }

    /// Converts a character index on logical line `row` to a display-cell offset.
    pub fn line_char_to_cell(&self, row: usize, char_index: usize) -> usize {
        self.lines
            .get(row)
            .map_or(0, |line| self.char_to_cell(line, char_index))
    }

    /// Converts a display-cell offset on logical line `row` to a character index.
    pub fn line_cell_to_char(&self, row: usize, cell_offset: usize) -> usize {
        self.lines
            .get(row)
            .map_or(0, |line| self.cell_to_char(line, cell_offset))
    }

    // --- Geometry ---

    /// Total horizontal overhead: border + padding left + padding right + scrollbar.
    fn h_overhead(&self) -> u16 {
        BORDER_WIDTH + self.padding.horizontal() + SCROLLBAR_WIDTH
    }

    /// Computes the required visual height for the current content at the given width.
    ///
    /// The width should be the total available width for the widget.
    /// Returns the outer height including padding.
    pub fn required_height(&mut self, width: u16) -> u16 {
        let content_width = width.saturating_sub(self.h_overhead());
        self.last_content_width = content_width;

        if self.summary_mode {
            return self.min_height + self.padding.vertical();
        }

        let wrap_width = content_width.saturating_sub(CURSOR_RESERVE);
        if wrap_width == 0 {
            return self.min_height;
        }

        let total_visual = self.total_visual_lines(wrap_width);

        let content_height = total_visual.clamp(self.min_height, self.max_height);

        // Ensure scroll keeps cursor visible
        self.ensure_cursor_visible(wrap_width, content_height);

        content_height + self.padding.vertical()
    }

    /// The effective width used for word wrapping (content width minus cursor
    /// reserve).
    ///
    /// This reflects the most recently measured widget width. Call
    /// [`TextField::required_height`] or [`TextField::cursor_line_bounds`] with
    /// the widget width first when computing geometry outside a render pass.
    pub fn wrap_width(&self) -> u16 {
        self.last_content_width.saturating_sub(CURSOR_RESERVE)
    }

    /// Total number of visual (wrapped) lines at a total widget `width`.
    ///
    /// The width includes the border and scrollbar. Returns 0 when the content
    /// area is too narrow to wrap anything.
    pub fn visual_line_count(&self, width: u16) -> u16 {
        let content_width = width.saturating_sub(self.h_overhead());
        let wrap_width = content_width.saturating_sub(CURSOR_RESERVE);
        if wrap_width == 0 {
            return 0;
        }
        self.total_visual_lines(wrap_width)
    }

    /// Start and end cursor positions of the visual line containing the cursor.
    ///
    /// `width` is the total widget width, as for [`TextField::required_height`].
    /// The returned positions are `(start, end)` in cursor coordinates: `start`
    /// is the first character of the visual line and `end` is one past its last
    /// character. Both lie on the same logical row. At a wrap boundary the
    /// cursor belongs to the next visual line, matching Up/Down behaviour.
    ///
    /// This is the helper for "move to the start/end of the visual line when
    /// Up/Down reaches the top/bottom edge" without changing the widget's
    /// cursor. It also updates the remembered wrap width so a following
    /// Up/Down uses the same geometry. Returns `None` when the width is too
    /// narrow or the cursor cannot be mapped.
    pub fn cursor_line_bounds(&mut self, width: u16) -> Option<(Position, Position)> {
        let content_width = width.saturating_sub(self.h_overhead());
        self.last_content_width = content_width;
        let wrap_width = content_width.saturating_sub(CURSOR_RESERVE);
        if wrap_width == 0 {
            return None;
        }

        let target = self.cursor_visual_position(wrap_width).0;
        let mut visual_line: u16 = 0;
        for (row, line) in self.lines.iter().enumerate() {
            for (start, end) in self.wrap_line_ranges(line, wrap_width) {
                if visual_line == target {
                    let start_char = line[..start].chars().count();
                    let end_char = start_char + line[start..end].chars().count();
                    return Some((Position::new(row, start_char), Position::new(row, end_char)));
                }
                visual_line += 1;
            }
        }
        None
    }

    /// Total number of visual (wrapped) lines across all logical lines.
    fn total_visual_lines(&self, wrap_width: u16) -> u16 {
        let mut total: u16 = 0;
        for line in &self.lines {
            total = total.saturating_add(self.count_line_visual_lines(line, wrap_width));
        }
        total
    }

    /// Whether the cursor is at the absolute start of the buffer: the first
    /// visual line, before its first character.
    ///
    /// `width` is the total widget width, as for
    /// [`TextField::cursor_line_bounds`]. This is the boundary where a
    /// composer may fall back from cursor motion to input-history recall.
    pub fn is_at_visual_start(&mut self, width: u16) -> bool {
        self.is_on_first_visual_line(width) && self.cursor.1 == 0
    }

    /// Whether the cursor is at the absolute end of the buffer: the last
    /// visual line, after its last character.
    ///
    /// `width` is the total widget width, as for
    /// [`TextField::cursor_line_bounds`]. This is the boundary where a
    /// composer may fall back from cursor motion to input-history recall.
    pub fn is_at_visual_end(&mut self, width: u16) -> bool {
        self.is_on_last_visual_line(width) && self.cursor == self.end_position().into()
    }

    /// Whether the cursor is on the first visual (wrapped) line.
    ///
    /// The field's remembered wrap width is updated from `width`.
    pub fn is_on_first_visual_line(&mut self, width: u16) -> bool {
        self.prepare_visual_width(width)
            .is_some_and(|wrap_width| self.cursor_visual_line(wrap_width) == 0)
    }

    /// Whether the cursor is on the last visual (wrapped) line.
    ///
    /// The field's remembered wrap width is updated from `width`.
    pub fn is_on_last_visual_line(&mut self, width: u16) -> bool {
        self.prepare_visual_width(width).is_some_and(|wrap_width| {
            self.cursor_visual_line(wrap_width) + 1 == self.total_visual_lines(wrap_width)
        })
    }

    /// Remembers the wrap width for `width` and returns it, or `None` when the
    /// content area is too narrow to wrap anything.
    fn prepare_visual_width(&mut self, width: u16) -> Option<u16> {
        let content_width = width.saturating_sub(self.h_overhead());
        self.last_content_width = content_width;
        let wrap_width = content_width.saturating_sub(CURSOR_RESERVE);
        (wrap_width > 0).then_some(wrap_width)
    }

    fn count_line_visual_lines(&self, text: &str, width: u16) -> u16 {
        self.wrap_line_ranges(text, width).len() as u16
    }

    /// Word-wraps `text`, accounting for tabs and control-character notation.
    ///
    /// Mirrors `count_wrapped_lines`/`wrap_lines`, but uses display widths
    /// instead of raw character widths. Returns byte-offset ranges.
    fn wrap_line_ranges(&self, text: &str, width: u16) -> Vec<(usize, usize)> {
        if width == 0 || text.is_empty() {
            return vec![(0, text.len())];
        }
        let width = usize::from(width);
        let mut result = Vec::new();
        let mut line_start: usize = 0;
        let mut col: usize = 0;
        let mut last_break_byte: Option<usize> = None;
        let mut last_break_col: Option<usize> = None;

        for (byte_idx, ch) in text.char_indices() {
            let ch_width = self.char_display_width(ch, col);

            if col + ch_width > width && col > 0 {
                if let Some(brk_byte) = last_break_byte {
                    let brk_col = last_break_col.unwrap_or(0);
                    result.push((line_start, brk_byte));
                    line_start = brk_byte;
                    col -= brk_col;
                    last_break_byte = None;
                    last_break_col = None;
                } else {
                    result.push((line_start, byte_idx));
                    line_start = byte_idx;
                    col = 0;
                }
            }

            col += self.char_display_width(ch, col);

            if ch.is_whitespace() {
                last_break_byte = Some(byte_idx + ch.len_utf8());
                last_break_col = Some(col);
            }
        }

        result.push((line_start, text.len()));
        result
    }

    /// Returns (visual_line_index, display_column) for the current cursor.
    ///
    /// At a wrap boundary the cursor belongs to the start of the next visual line.
    /// At the end of a logical line the cursor belongs to the last visual line.
    fn cursor_visual_position(&self, wrap_width: u16) -> (u16, u16) {
        let mut visual_row: u16 = 0;
        for (i, line) in self.lines.iter().enumerate() {
            if i == self.cursor.0 {
                let ranges = self.wrap_line_ranges(line, wrap_width);
                let mut chars_counted: usize = 0;
                for (range_idx, &(start, end)) in ranges.iter().enumerate() {
                    let seg_chars = line[start..end].chars().count();
                    let is_last = range_idx == ranges.len() - 1;
                    if self.cursor.1 < chars_counted + seg_chars || is_last {
                        let col_in_seg = self.cursor.1.saturating_sub(chars_counted);
                        let display_col = self.char_to_cell(&line[start..end], col_in_seg) as u16;
                        return (visual_row + range_idx as u16, display_col);
                    }
                    chars_counted += seg_chars;
                }
                return (visual_row, 0);
            }
            visual_row += self.count_line_visual_lines(line, wrap_width);
        }
        (visual_row, 0)
    }

    /// Visual line index where the cursor sits.
    fn cursor_visual_line(&self, wrap_width: u16) -> u16 {
        self.cursor_visual_position(wrap_width).0
    }

    /// Map a target visual line and display column to a logical cursor (row, char_offset).
    fn visual_to_cursor(
        &self,
        target_visual: u16,
        target_display_col: u16,
        wrap_width: u16,
    ) -> (usize, usize) {
        let mut visual_line: u16 = 0;
        for (line_idx, line) in self.lines.iter().enumerate() {
            let ranges = self.wrap_line_ranges(line, wrap_width);
            for &(start, end) in &ranges {
                if visual_line == target_visual {
                    let segment = &line[start..end];
                    let chars_before_segment = line[..start].chars().count();
                    let mut col: usize = 0;
                    let mut char_count: usize = 0;
                    for ch in segment.chars() {
                        let width = self.char_display_width(ch, col);
                        if col + width > usize::from(target_display_col) {
                            break;
                        }
                        col += width;
                        char_count += 1;
                    }
                    return (line_idx, chars_before_segment + char_count);
                }
                visual_line += 1;
            }
        }
        let last_row = self.lines.len().saturating_sub(1);
        let last_col = self.lines.last().map_or(0, |l| l.chars().count());
        (last_row, last_col)
    }

    /// Adjust scroll_offset so the cursor is visible within the given height.
    fn ensure_cursor_visible(&mut self, wrap_width: u16, visible_height: u16) {
        if visible_height == 0 {
            return;
        }
        let cursor_line = self.cursor_visual_line(wrap_width);

        // Scroll up if cursor is above viewport
        if cursor_line < self.scroll_offset {
            self.scroll_offset = cursor_line;
        }
        // Scroll down if cursor is below viewport
        if cursor_line >= self.scroll_offset + visible_height {
            self.scroll_offset = cursor_line + 1 - visible_height;
        }
    }

    /// Returns the absolute cursor position within the given render area,
    /// suitable for `frame.set_cursor_position()`.
    pub fn cursor_position(&self, area: Rect) -> Option<(u16, u16)> {
        if !self.focused {
            return None;
        }

        let wrap_w = self.wrap_width();
        if wrap_w == 0 {
            return None;
        }

        let cursor_visual = self.cursor_visual_line(wrap_w);
        let visual_in_viewport = cursor_visual.saturating_sub(self.scroll_offset);

        // Find the display column
        let current_line = self.lines.get(self.cursor.0).map_or("", |s| s.as_str());
        let ranges = self.wrap_line_ranges(current_line, wrap_w);

        let mut chars_counted: usize = 0;
        for (range_idx, &(start, end)) in ranges.iter().enumerate() {
            let segment = &current_line[start..end];
            let segment_chars = segment.chars().count();

            if self.cursor.1 < chars_counted + segment_chars || range_idx == ranges.len() - 1 {
                let col_in_segment = self.cursor.1.saturating_sub(chars_counted);
                let display_col = self.char_to_cell(segment, col_in_segment) as u16;

                let x = area.x + BORDER_WIDTH + self.padding.left + display_col;
                let y = area.y + self.padding.top + visual_in_viewport;

                if y < area.y + area.height && x < area.x + area.width {
                    return Some((x, y));
                }
                return None;
            }

            chars_counted += segment_chars;
        }

        let x = area.x + BORDER_WIDTH + self.padding.left;
        let y = area.y + self.padding.top + visual_in_viewport;
        Some((x, y))
    }

    /// Maps terminal coordinates to a buffer position.
    ///
    /// Returns `None` when the event is outside the text area.
    pub fn position_from_screen(&self, area: Rect, column: u16, row: u16) -> Option<Position> {
        let text_x = area.x + BORDER_WIDTH + self.padding.left;
        let text_y = area.y + self.padding.top;
        let visible_rows = area.height.saturating_sub(self.padding.vertical());
        if visible_rows == 0 || row < text_y || row >= text_y + visible_rows || column < text_x {
            return None;
        }

        let content_width = area.width.saturating_sub(self.h_overhead());
        let wrap_w = content_width.saturating_sub(CURSOR_RESERVE);
        if wrap_w == 0 {
            return None;
        }

        let target_visual = self
            .scroll_offset
            .saturating_add(row.saturating_sub(text_y));
        let target_cell = usize::from(column.saturating_sub(text_x));

        let mut visual_line: u16 = 0;
        for (line_idx, line) in self.lines.iter().enumerate() {
            let ranges = self.wrap_line_ranges(line, wrap_w);
            for &(start, end) in &ranges {
                if visual_line == target_visual {
                    let chars_before_segment = line[..start].chars().count();
                    let char_in_segment = self.cell_to_char(&line[start..end], target_cell);
                    return Some(Position::new(
                        line_idx,
                        chars_before_segment + char_in_segment,
                    ));
                }
                visual_line += 1;
            }
        }
        None
    }

    /// Handles a mouse event within `area`.
    ///
    /// A single click moves the cursor and clears the selection. A double click
    /// selects the word (or run of same-class characters) under the pointer. A
    /// triple click selects the logical line. Returns whether the event was
    /// handled.
    pub fn handle_mouse(&mut self, event: MouseEvent, area: Rect) -> bool {
        if event.button != MouseButton::Left {
            return false;
        }
        let Some(pos) = self.position_from_screen(area, event.column, event.row) else {
            return false;
        };
        let pos = self.clamp_position(pos);

        match event.kind {
            ClickKind::Single => {
                self.set_cursor(self.snap_out_of_atomic(pos));
            }
            ClickKind::Double => {
                let (start, end) = self.word_range_at(pos);
                self.set_selection(Selection::new(start, end));
            }
            ClickKind::Triple => {
                let line_len = self.line_char_len(pos.row);
                self.set_selection(Selection::new(
                    Position::new(pos.row, 0),
                    Position::new(pos.row, line_len),
                ));
            }
        }
        true
    }

    /// Process an input event. Returns what action resulted.
    pub fn input(&mut self, input: Input) -> TextFieldAction {
        match input {
            Input::Char(c) => {
                if self.insert_char(c) {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::Enter => {
                let content = self.content();
                if content.trim().is_empty() {
                    return TextFieldAction::Ignored;
                }
                self.clear();
                TextFieldAction::Submit(content)
            }
            Input::Newline => {
                if self.insert_newline() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }

            Input::Backspace => {
                if self.delete_backward() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::Delete => {
                if self.delete_forward() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::DeleteWordBackward => {
                if self.delete_word_backward() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::DeleteToLineStart => {
                if self.delete_to_line_start() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::KillToLineStart => {
                if self.delete_to_line_start() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::KillToLineEnd => {
                if self.delete_to_line_end() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::DeleteToLineEnd => {
                if self.delete_to_line_end() {
                    TextFieldAction::Edited
                } else {
                    TextFieldAction::Ignored
                }
            }
            Input::ClearAll => {
                if self.lines.len() == 1 && self.lines[0].is_empty() {
                    return TextFieldAction::Ignored;
                }
                self.clear();
                TextFieldAction::Edited
            }

            Input::Left => {
                self.move_horizontal(false, false);
                TextFieldAction::Edited
            }
            Input::Right => {
                self.move_horizontal(true, false);
                TextFieldAction::Edited
            }
            Input::Up => {
                self.move_vertical(true, false);
                TextFieldAction::Edited
            }
            Input::Down => {
                self.move_vertical(false, false);
                TextFieldAction::Edited
            }
            Input::SelectLeft => {
                self.move_horizontal(false, true);
                TextFieldAction::Edited
            }
            Input::SelectRight => {
                self.move_horizontal(true, true);
                TextFieldAction::Edited
            }
            Input::SelectUp => {
                self.move_vertical(true, true);
                TextFieldAction::Edited
            }
            Input::SelectDown => {
                self.move_vertical(false, true);
                TextFieldAction::Edited
            }
            Input::Home | Input::LineStart => {
                self.move_home(false);
                TextFieldAction::Edited
            }
            Input::End | Input::LineEnd => {
                self.move_end(false);
                TextFieldAction::Edited
            }
            Input::SelectHome => {
                self.move_home(true);
                TextFieldAction::Edited
            }
            Input::SelectEnd => {
                self.move_end(true);
                TextFieldAction::Edited
            }
            Input::SelectAll => {
                self.select_all();
                TextFieldAction::Edited
            }
            Input::WordForward => {
                self.move_word_forward();
                TextFieldAction::Edited
            }
            Input::WordBackward => {
                self.move_word_backward();
                TextFieldAction::Edited
            }

            _ => TextFieldAction::Ignored,
        }
    }

    // --- Text insertion ---

    /// Inserts text at the cursor, replacing any active selection.
    ///
    /// This is the paste entry point. The inserted text is truncated when it
    /// would exceed the configured maximum length.
    pub fn insert_str(&mut self, text: &str) -> bool {
        self.insert_text(text)
    }

    fn insert_text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }

        let selection = self.selection();
        let (start, end) = selection.map_or_else(
            || {
                let cursor = self.snap_out_of_atomic(self.cursor());
                (cursor, cursor)
            },
            |selection| selection.normalized(),
        );

        let mut text = text.to_string();
        if let Some(max) = self.max_length {
            let selected = selection::char_count(&self.lines, start, end);
            let total = self.content().chars().count();
            let remaining = max.saturating_sub(total.saturating_sub(selected));
            if text.chars().count() > remaining {
                text = text.chars().take(remaining).collect();
            }
        }

        if text.is_empty() && start == end {
            return false;
        }
        self.replace_range(start, end, &text)
    }

    fn insert_char(&mut self, c: char) -> bool {
        self.insert_text(&c.to_string())
    }

    fn insert_newline(&mut self) -> bool {
        self.insert_text("\n")
    }

    /// Replaces `start..end` with `text`, updating extmarks and the cursor.
    fn replace_range(&mut self, start: Position, end: Position, text: &str) -> bool {
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let (start, end) = if start == end {
            (start, end)
        } else {
            self.extmarks.expand_to_atomics(start, end)
        };
        let start = self.clamp_position(start);
        let end = self.clamp_position(end);
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };

        if start == end && text.is_empty() {
            return false;
        }

        self.extmarks.apply_delete(start, end);
        let cursor = selection::replace_range(&mut self.lines, start, end, text);
        self.extmarks.apply_insert(start, cursor);
        self.cursor = cursor.into();
        self.selection_anchor = None;
        true
    }

    // --- Character deletion ---

    fn delete_backward(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let current = self.cursor();
        let previous = self.previous_position(current);
        if previous == current {
            return false;
        }
        self.replace_range(previous, current, "")
    }

    fn delete_forward(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let current = self.cursor();
        let next = self.next_position(current);
        if next == current {
            return false;
        }
        self.replace_range(current, next, "")
    }

    // --- Word deletion ---

    fn delete_word_backward(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let (row, col) = self.cursor;
        if col == 0 {
            return self.delete_backward();
        }
        if let Some(line) = self.lines.get(row) {
            let new_col = find_word_start_backward(line, col);
            let start = Position::new(row, new_col);
            return self.replace_range(start, Position::new(row, col), "");
        }
        false
    }

    fn delete_to_line_start(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let (row, col) = self.cursor;
        if col == 0 {
            return self.delete_backward();
        }
        self.replace_range(Position::new(row, 0), Position::new(row, col), "")
    }

    fn delete_to_line_end(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let (row, col) = self.cursor;
        let line_len = self.line_char_len(row);
        if col < line_len {
            self.replace_range(Position::new(row, col), Position::new(row, line_len), "")
        } else if row + 1 < self.lines.len() {
            self.replace_range(Position::new(row, col), Position::new(row + 1, 0), "")
        } else {
            false
        }
    }

    // --- Cursor movement ---

    fn move_horizontal(&mut self, forward: bool, extend: bool) {
        if !extend {
            if let Some(selection) = self.selection() {
                let (start, end) = selection.normalized();
                self.cursor = if forward { end } else { start }.into();
                self.selection_anchor = None;
                return;
            }
            self.selection_anchor = None;
        } else if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor);
        }

        let current = self.cursor();
        let target = if forward {
            self.atomic_jump_right(current)
                .unwrap_or_else(|| self.next_position(current))
        } else {
            self.atomic_jump_left(current)
                .unwrap_or_else(|| self.previous_position(current))
        };
        self.cursor = target.into();
        if self.selection_anchor == Some(self.cursor) {
            self.selection_anchor = None;
        }
    }

    fn move_vertical(&mut self, up: bool, extend: bool) {
        if !extend {
            if let Some(selection) = self.selection() {
                let (start, end) = selection.normalized();
                self.cursor = if up { start } else { end }.into();
                self.selection_anchor = None;
                return;
            }
            self.selection_anchor = None;
        } else if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor);
        }

        let wrap_w = self.wrap_width();
        if wrap_w == 0 {
            return;
        }
        let (vis_line, display_col) = self.cursor_visual_position(wrap_w);
        if up {
            if vis_line > 0 {
                self.cursor = self.visual_to_cursor(vis_line - 1, display_col, wrap_w);
            }
        } else {
            let total = self.total_visual_lines(wrap_w);
            if vis_line + 1 < total {
                self.cursor = self.visual_to_cursor(vis_line + 1, display_col, wrap_w);
            }
        }
        let snapped = self.snap_out_of_atomic(self.cursor.into());
        self.cursor = snapped.into();
        if self.selection_anchor == Some(self.cursor) {
            self.selection_anchor = None;
        }
    }

    fn move_home(&mut self, extend: bool) {
        self.begin_navigation(extend);
        self.cursor.1 = 0;
        self.finish_navigation();
    }

    fn move_end(&mut self, extend: bool) {
        self.begin_navigation(extend);
        self.cursor.1 = self.line_char_len(self.cursor.0);
        self.finish_navigation();
    }

    fn begin_navigation(&mut self, extend: bool) {
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
        } else {
            self.selection_anchor = None;
        }
    }

    fn finish_navigation(&mut self) {
        if self.selection_anchor == Some(self.cursor) {
            self.selection_anchor = None;
        }
    }

    fn move_word_forward(&mut self) {
        self.selection_anchor = None;
        let (row, col) = self.cursor;
        let line_len = self.line_char_len(row);
        if col >= line_len {
            if row + 1 < self.lines.len() {
                self.cursor.0 += 1;
                self.cursor.1 = 0;
            }
            return;
        }
        if let Some(line) = self.lines.get(row) {
            self.cursor.1 = find_word_end_forward(line, col);
        }
    }

    fn move_word_backward(&mut self) {
        self.selection_anchor = None;
        let (row, col) = self.cursor;
        if col == 0 {
            if row > 0 {
                self.cursor.0 -= 1;
                self.cursor.1 = self.line_char_len(self.cursor.0);
            }
            return;
        }
        if let Some(line) = self.lines.get(row) {
            self.cursor.1 = find_word_start_backward(line, col);
        }
    }

    // --- Position helpers ---

    fn clamp_position(&self, pos: Position) -> Position {
        selection::clamp_position(&self.lines, pos)
    }

    fn line_char_len(&self, row: usize) -> usize {
        self.lines.get(row).map_or(0, |line| line.chars().count())
    }

    fn end_position(&self) -> Position {
        let row = self.lines.len().saturating_sub(1);
        Position::new(row, self.line_char_len(row))
    }

    fn previous_position(&self, pos: Position) -> Position {
        if pos.col > 0 {
            Position::new(pos.row, pos.col - 1)
        } else if pos.row > 0 {
            Position::new(pos.row - 1, self.line_char_len(pos.row - 1))
        } else {
            pos
        }
    }

    fn next_position(&self, pos: Position) -> Position {
        let len = self.line_char_len(pos.row);
        if pos.col < len {
            Position::new(pos.row, pos.col + 1)
        } else if pos.row + 1 < self.lines.len() {
            Position::new(pos.row + 1, 0)
        } else {
            pos
        }
    }

    /// If `pos` is strictly inside an atomic span, snap to the nearer boundary.
    fn snap_out_of_atomic(&self, pos: Position) -> Position {
        let pos = self.clamp_position(pos);
        if let Some(mark) = self.extmarks.atomic_span_at(pos) {
            let start = mark.start();
            let end = mark.end();
            if pos == start {
                return start;
            }
            let left = pos.col.saturating_sub(start.col);
            let right = end.col.saturating_sub(pos.col);
            return if left <= right { start } else { end };
        }
        pos
    }

    /// Target when moving right from `pos`, jumping over atomic spans.
    fn atomic_jump_right(&self, pos: Position) -> Option<Position> {
        if let Some(mark) = self
            .extmarks
            .atomic_span_starting_at(pos)
            .or_else(|| self.extmarks.atomic_span_at(pos))
        {
            return Some(mark.end());
        }
        let next = self.next_position(pos);
        self.extmarks.atomic_span_at(next).map(Extmark::end)
    }

    /// Target when moving left from `pos`, jumping over atomic spans.
    fn atomic_jump_left(&self, pos: Position) -> Option<Position> {
        if let Some(mark) = self
            .extmarks
            .atomic_span_ending_at(pos)
            .or_else(|| self.extmarks.atomic_span_at(pos))
        {
            return Some(mark.start());
        }
        let previous = self.previous_position(pos);
        self.extmarks.atomic_span_at(previous).map(Extmark::start)
    }

    /// Character range of the word under `pos`, or a collapsed range.
    ///
    /// Characters in the same class (word, whitespace, or punctuation) are
    /// grouped. A click at or past the end of a line selects the final run.
    fn word_range_at(&self, pos: Position) -> (Position, Position) {
        let Some(line) = self.lines.get(pos.row) else {
            return (pos, pos);
        };
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            return (pos, pos);
        }
        let index = pos.col.min(chars.len().saturating_sub(1));
        let class = char_class(chars[index]);

        let mut start = index;
        while start > 0 && char_class(chars[start - 1]) == class {
            start -= 1;
        }
        let mut end = index + 1;
        while end < chars.len() && char_class(chars[end]) == class {
            end += 1;
        }
        (Position::new(pos.row, start), Position::new(pos.row, end))
    }
}

impl Widget for &TextField {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        let wrap_w = self.wrap_width();

        // Fill background
        let bg_style = self.theme.input_style();
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_style(bg_style);
                    cell.set_char(' ');
                }
            }
        }

        // Draw left border
        let border_fg = if self.focused {
            self.border_color
        } else {
            self.theme.border
        };
        let border_style = Style::default().fg(border_fg).bg(self.theme.element_bg);
        for y in area.y..area.y + area.height {
            if let Some(cell) = buf.cell_mut((area.x, y)) {
                cell.set_style(border_style);
                cell.set_symbol(LEFT_BORDER);
            }
        }

        // Content area
        let text_x = area.x + BORDER_WIDTH + self.padding.left;
        let text_y = area.y + self.padding.top;
        let visible_rows = area.height.saturating_sub(self.padding.vertical());
        let right_edge = area.x
            + area
                .width
                .saturating_sub(self.padding.right + SCROLLBAR_WIDTH);

        // Render wrapped text with scroll offset
        let text_style = self.theme.input_style();
        let cursor_style = text_style.add_modifier(Modifier::REVERSED);
        let selection = self.selection().map(|selection| selection.normalized());

        let total_visual = self.total_visual_lines(wrap_w);

        let mut visual_line: u16 = 0; // absolute visual line index across all content

        for (line_idx, line) in self.lines.iter().enumerate() {
            let ranges = self.wrap_line_ranges(line, wrap_w);
            let num_ranges = ranges.len();

            let mut chars_counted: usize = 0;
            for (range_idx, &(start, end)) in ranges.iter().enumerate() {
                let in_viewport = visual_line >= self.scroll_offset
                    && visual_line < self.scroll_offset + visible_rows;

                if in_viewport {
                    let row_in_view = visual_line - self.scroll_offset;
                    let y = text_y + row_in_view;
                    let segment = &line[start..end];
                    let mut x = text_x;

                    for (char_idx_in_seg, ch) in segment.chars().enumerate() {
                        let absolute_char_idx = chars_counted + char_idx_in_seg;
                        let cell_column = usize::from(x.saturating_sub(text_x));
                        let ch_width = self.char_display_width(ch, cell_column) as u16;

                        if x.saturating_add(ch_width) > right_edge {
                            break;
                        }

                        let pos = Position::new(line_idx, absolute_char_idx);
                        let is_cursor =
                            self.focused && (line_idx, absolute_char_idx) == self.cursor;
                        let is_selected = selection
                            .is_some_and(|(sel_start, sel_end)| sel_start <= pos && pos < sel_end);

                        let mut base = match &self.style_fn {
                            Some(f) => match f(line_idx, absolute_char_idx, ch) {
                                Some(s) => text_style.patch(s),
                                None => text_style,
                            },
                            None => text_style,
                        };
                        if let Some(extmark_style) = self.extmarks.style_at(pos) {
                            base = base.patch(extmark_style);
                        }
                        let style = if is_cursor || is_selected {
                            base.add_modifier(Modifier::REVERSED)
                        } else {
                            base
                        };

                        if ch == '\t' {
                            for offset in 0..ch_width {
                                if let Some(cell) = buf.cell_mut((x + offset, y)) {
                                    cell.set_char(' ');
                                    cell.set_style(style);
                                }
                            }
                        } else if let Some(notation) = TextField::control_notation(ch) {
                            for (offset, notation_char) in notation.chars().enumerate() {
                                let offset = offset as u16;
                                if let Some(cell) = buf.cell_mut((x + offset, y)) {
                                    cell.set_char(notation_char);
                                    cell.set_style(style);
                                }
                            }
                        } else if let Some(cell) = buf.cell_mut((x, y)) {
                            cell.set_char(ch);
                            cell.set_style(style);
                        }
                        x = x.saturating_add(ch_width);
                    }

                    // Draw cursor at end of segment only for the LAST segment of
                    // a logical line. At wrap boundaries the cursor belongs to the
                    // start of the next visual line, not the end of this one.
                    let segment_char_count = segment.chars().count();
                    let is_last_segment = range_idx == num_ranges - 1;
                    let is_cursor_at_end = self.focused
                        && line_idx == self.cursor.0
                        && self.cursor.1 == chars_counted + segment_char_count
                        && is_last_segment
                        && x < right_edge;

                    if is_cursor_at_end && let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_char(' ');
                        cell.set_style(cursor_style);
                    }
                }

                chars_counted += line[start..end].chars().count();
                visual_line += 1;
            }
        }

        // --- Scrollbar ---
        let scrollbar = Scrollbar::new(total_visual, visible_rows, self.scroll_offset);
        if scrollbar.is_visible() {
            let sb_x = area.x + area.width - self.padding.right - SCROLLBAR_WIDTH;
            let sb_area = Rect::new(sb_x, text_y, SCROLLBAR_WIDTH, visible_rows);
            scrollbar.render(sb_area, buf);
        }
    }
}

/// Find the start of the word before `col` (for Ctrl+Left / Ctrl+Backspace).
/// Skips whitespace/punctuation backward, then skips word characters backward.
fn find_word_start_backward(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut i = col;
    // Skip whitespace/punctuation
    while i > 0 && !chars[i - 1].is_alphanumeric() {
        i -= 1;
    }
    // Skip word characters
    while i > 0 && chars[i - 1].is_alphanumeric() {
        i -= 1;
    }
    i
}

/// Find the end of the word after `col` (for Ctrl+Right).
/// Skips word characters forward, then skips whitespace/punctuation forward.
fn find_word_end_forward(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let mut i = col;
    // Skip word characters
    while i < len && chars[i].is_alphanumeric() {
        i += 1;
    }
    // Skip whitespace/punctuation
    while i < len && !chars[i].is_alphanumeric() {
        i += 1;
    }
    i
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Whitespace,
    Punctuation,
}

fn char_class(ch: char) -> CharClass {
    if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else if ch.is_whitespace() {
        CharClass::Whitespace
    } else {
        CharClass::Punctuation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::word_wrap::count_wrapped_lines;

    fn tf_with(text: &str) -> TextField {
        let mut tf = TextField::new(Theme::default());
        for c in text.chars() {
            if c == '\n' {
                tf.input(Input::Newline);
            } else {
                tf.input(Input::Char(c));
            }
        }
        tf
    }

    /// Build a TextField with the given text, zero padding, and a specific widget width
    /// so that `last_content_width` (and therefore `wrap_width()`) is set.
    fn tf_with_width(text: &str, widget_width: u16) -> TextField {
        let mut tf = tf_with(text);
        tf.set_padding(Padding::uniform(0));
        tf.required_height(widget_width);
        tf
    }

    fn pos(row: usize, col: usize) -> Position {
        Position::new(row, col)
    }

    #[test]
    fn new_text_field_is_empty() {
        let tf = TextField::new(Theme::default());
        assert_eq!(tf.content(), "");
    }

    #[test]
    fn insert_and_submit() {
        let mut tf = TextField::new(Theme::default());
        tf.input(Input::Char('h'));
        tf.input(Input::Char('i'));
        assert_eq!(tf.content(), "hi");

        let result = tf.input(Input::Enter);
        assert_eq!(result, TextFieldAction::Submit("hi".to_string()));
        assert_eq!(tf.content(), "");
    }

    #[test]
    fn newline_inserts_logical_line() {
        let mut tf = TextField::new(Theme::default());
        tf.input(Input::Char('a'));
        tf.input(Input::Newline);
        tf.input(Input::Char('b'));
        assert_eq!(tf.content(), "a\nb");
    }

    #[test]
    fn backspace_deletes_char() {
        let mut tf = TextField::new(Theme::default());
        tf.input(Input::Char('a'));
        tf.input(Input::Char('b'));
        tf.input(Input::Backspace);
        assert_eq!(tf.content(), "a");
    }

    #[test]
    fn backspace_joins_lines() {
        let mut tf = TextField::new(Theme::default());
        tf.input(Input::Char('a'));
        tf.input(Input::Newline);
        tf.input(Input::Backspace);
        assert_eq!(tf.content(), "a");
    }

    #[test]
    fn required_height_respects_min() {
        let mut tf = TextField::new(Theme::default());
        // min_height=3 + padding vertical=2 = 5
        assert_eq!(tf.required_height(80), 3 + 2);
    }

    #[test]
    fn required_height_grows_with_content() {
        let mut tf = TextField::new(Theme::default());
        for _ in 0..4 {
            tf.input(Input::Char('x'));
            tf.input(Input::Newline);
        }
        tf.input(Input::Char('x'));
        // 5 lines at width 80 → 5 content + 2 padding = 7
        assert_eq!(tf.required_height(80), 5 + 2);
    }

    #[test]
    fn required_height_capped_at_max() {
        let mut tf = TextField::new(Theme::default());
        // max_height = 8 by default
        for _ in 0..10 {
            tf.input(Input::Char('x'));
            tf.input(Input::Newline);
        }
        // 11 lines, capped to max=8, + padding=2 = 10
        assert_eq!(tf.required_height(80), 8 + 2);
    }

    #[test]
    fn empty_enter_is_ignored() {
        let mut tf = TextField::new(Theme::default());
        assert_eq!(tf.input(Input::Enter), TextFieldAction::Ignored);
    }

    #[test]
    fn clear_all_empties_buffer() {
        let mut tf = TextField::new(Theme::default());
        tf.input(Input::Char('h'));
        tf.input(Input::Char('e'));
        tf.input(Input::Char('l'));
        tf.input(Input::Char('l'));
        tf.input(Input::Char('o'));
        assert_eq!(tf.input(Input::ClearAll), TextFieldAction::Edited);
        assert_eq!(tf.content(), "");
        assert_eq!(tf.cursor, (0, 0));
    }

    #[test]
    fn clear_all_on_empty_is_ignored() {
        let mut tf = TextField::new(Theme::default());
        assert_eq!(tf.input(Input::ClearAll), TextFieldAction::Ignored);
    }

    #[test]
    fn clear_all_with_multiline() {
        let mut tf = TextField::new(Theme::default());
        tf.input(Input::Char('a'));
        tf.input(Input::Newline);
        tf.input(Input::Char('b'));
        assert_eq!(tf.content(), "a\nb");
        tf.input(Input::ClearAll);
        assert_eq!(tf.content(), "");
    }

    #[test]
    fn padding_affects_height() {
        let mut tf = TextField::new(Theme::default());
        tf.set_padding(Padding::symmetric(2, 3));
        // min_height=3 + top=3 + bottom=3 = 9
        assert_eq!(tf.required_height(80), 3 + 6);
    }

    #[test]
    fn scroll_keeps_cursor_visible() {
        let mut tf = TextField::new(Theme::default());
        tf.set_max_height(3);
        tf.set_padding(Padding::uniform(0));
        // Type 5 logical lines → exceeds max 3
        for _ in 0..4 {
            tf.input(Input::Char('x'));
            tf.input(Input::Newline);
        }
        tf.input(Input::Char('x'));
        // Cursor is on line 5 (index 4), viewport is 3 lines
        let h = tf.required_height(80);
        assert_eq!(h, 3); // capped
        assert!(tf.scroll_offset >= 2, "scroll_offset={}", tf.scroll_offset);
    }

    #[test]
    fn height_grows_before_cursor_hits_edge() {
        let mut tf = TextField::new(Theme::default());
        tf.set_padding(Padding::uniform(0));
        for c in "abcdefghi".chars() {
            tf.input(Input::Char(c));
        }
        assert_eq!(tf.required_height(12), 3);
        tf.input(Input::Char('j'));
        assert_eq!(tf.required_height(12), 3);
    }

    #[test]
    fn wrapping_with_cursor_reserve_at_exact_boundary() {
        let mut tf = TextField::new(Theme::default());
        tf.set_padding(Padding::uniform(0));
        for c in "abcd".chars() {
            tf.input(Input::Char(c));
        }
        tf.input(Input::Char('e'));
        assert_eq!(tf.required_height(7), 3);
        let wrap_w = tf.wrap_width();
        assert_eq!(wrap_w, 4);
        let lines = count_wrapped_lines("abcde", wrap_w);
        assert_eq!(lines, 2);
    }

    #[test]
    fn up_down_move_between_logical_lines() {
        let mut tf = tf_with("aaa\nbbb\nccc");
        tf.set_padding(Padding::uniform(0));
        tf.required_height(80);
        tf.cursor = (2, 2);
        tf.input(Input::Up);
        assert_eq!(tf.cursor, (1, 2));
        tf.input(Input::Up);
        assert_eq!(tf.cursor, (0, 2));
        tf.input(Input::Down);
        assert_eq!(tf.cursor, (1, 2));
    }

    // ====================================================================
    // Geometry helpers used by completion popups and history recall
    // ====================================================================

    #[test]
    fn public_wrap_width_is_content_width_minus_cursor_reserve() {
        let mut tf = tf_with("abc");
        tf.set_padding(Padding::uniform(0));
        tf.required_height(10);
        // border 1 + scrollbar 1 + cursor reserve 1.
        assert_eq!(tf.wrap_width(), 7);
    }

    #[test]
    fn visual_line_count_counts_wrapped_lines_at_a_narrow_width() {
        let tf = tf_with_width("abcdef", 6);
        assert_eq!(tf.visual_line_count(6), 2);

        let tf = tf_with_width("abc\ndefgh", 6);
        // Width 6: content 4, wrap 3 → "abc", "def", "gh".
        assert_eq!(tf.visual_line_count(6), 3);
    }

    #[test]
    fn visual_line_count_is_zero_without_content_width() {
        let tf = tf_with("abcdef");
        assert_eq!(tf.visual_line_count(0), 0);
        assert_eq!(tf.visual_line_count(2), 0);
    }

    #[test]
    fn is_multiline_detects_newlines_and_wrapping() {
        let tf = tf_with("abc");
        assert!(!tf.is_multiline(80));

        let tf = tf_with("abcdef");
        assert!(tf.is_multiline(6));

        let tf = tf_with("a\nb");
        assert!(tf.is_multiline(80));
    }

    #[test]
    fn cursor_line_bounds_finds_the_wrapped_segment() {
        let mut tf = tf_with_width("abcdef", 6);
        assert_eq!(tf.wrap_width(), 3);

        tf.set_cursor(pos(0, 1));
        assert_eq!(tf.cursor_line_bounds(6), Some((pos(0, 0), pos(0, 3))));

        tf.set_cursor(pos(0, 4));
        assert_eq!(tf.cursor_line_bounds(6), Some((pos(0, 3), pos(0, 6))));
    }

    #[test]
    fn cursor_at_a_wrap_boundary_belongs_to_the_next_line() {
        let mut tf = tf_with_width("abcdef", 6);
        tf.set_cursor(pos(0, 3));
        assert_eq!(tf.cursor_line_bounds(6), Some((pos(0, 3), pos(0, 6))));
    }

    #[test]
    fn cursor_line_bounds_handles_logical_lines_and_wide_characters() {
        let mut tf = tf_with_width("abc\ndefgh", 6);
        tf.set_cursor(pos(1, 4));
        assert_eq!(tf.cursor_line_bounds(6), Some((pos(1, 3), pos(1, 5))));

        let mut tf = tf_with_width("日本語", 6);
        tf.set_cursor(pos(0, 2));
        assert_eq!(tf.cursor_line_bounds(6), Some((pos(0, 2), pos(0, 3))));
    }

    #[test]
    fn cursor_line_bounds_returns_none_without_width() {
        let mut tf = tf_with("abc");
        assert_eq!(tf.cursor_line_bounds(0), None);
        assert_eq!(tf.cursor_line_bounds(2), None);
    }

    #[test]
    fn visual_start_and_end_only_report_the_absolute_edges() {
        let mut tf = tf_with_width("abc\ndefgh", 6);
        // Width 6: content 4, wrap 3 → "abc", "def", "gh".
        tf.set_cursor(pos(2, 5));
        assert!(tf.is_at_visual_end(6));
        tf.set_cursor(pos(2, 4));
        assert!(!tf.is_at_visual_end(6));

        tf.set_cursor(pos(0, 0));
        assert!(tf.is_at_visual_start(6));
        tf.set_cursor(pos(1, 0));
        assert!(!tf.is_at_visual_start(6));

        // Narrow enough to wrap, but no longer at the edges.
        tf.set_cursor(pos(0, 1));
        assert!(!tf.is_at_visual_start(6));
        assert!(!tf.is_at_visual_end(6));
    }

    #[test]
    fn visual_edges_handle_wrapping_and_empty_lines() {
        let mut tf = tf_with_width("abcdefgh", 6);
        // wrap 3: "abc", "def", "gh".
        tf.set_cursor(pos(0, 3));
        assert!(!tf.is_at_visual_start(6));
        tf.set_cursor(pos(0, 8));
        assert!(tf.is_at_visual_end(6));

        let mut tf = tf_with_width("a\n", 80);
        tf.set_cursor(pos(1, 0));
        assert!(tf.is_at_visual_end(80));
        assert!(!tf.is_at_visual_start(80));
    }

    #[test]
    fn visual_edges_are_false_without_width() {
        let mut tf = tf_with("abc");
        assert!(!tf.is_at_visual_start(0));
        assert!(!tf.is_at_visual_end(0));
    }

    #[test]
    fn state_restores_content_cursor_selection_and_scroll() {
        let mut tf = tf_with("hello\nworld");
        tf.set_selection(Selection::new(pos(1, 0), pos(1, 3)));
        tf.scroll_offset = 4;

        let state = tf.state();
        assert_eq!(state.content, "hello\nworld");
        assert_eq!(state.cursor, pos(1, 3));
        assert_eq!(state.selection, Some(Selection::new(pos(1, 0), pos(1, 3))));
        assert_eq!(state.scroll_offset, 4);

        let mut restored = TextField::new(Theme::default());
        restored.set_state(state);
        assert_eq!(restored.content(), "hello\nworld");
        assert_eq!(restored.cursor(), pos(1, 3));
        assert_eq!(restored.selected_text().as_deref(), Some("wor"));
        assert_eq!(restored.state().scroll_offset, 4);
    }

    #[test]
    fn set_content_moves_the_cursor_and_clears_stale_state() {
        let mut tf = TextField::new(Theme::default());
        tf.set_selection(Selection::new(pos(0, 0), pos(0, 1)));
        tf.set_content("a\nbc", pos(1, 2));
        assert_eq!(tf.content(), "a\nbc");
        assert_eq!(tf.cursor(), pos(1, 2));
        assert_eq!(tf.selection(), None);
        assert_eq!(tf.state().scroll_offset, 0);
    }

    #[test]
    fn set_state_clamps_positions_to_the_new_content() {
        let mut tf = TextField::new(Theme::default());
        tf.set_state(TextFieldState {
            content: "ab".to_string(),
            cursor: pos(9, 9),
            selection: None,
            scroll_offset: 0,
        });
        assert_eq!(tf.cursor(), pos(0, 2));
    }

    // ====================================================================
    // Regression tests for bugs that should FAIL with current broken code
    // ====================================================================

    // --- Bug: up/down ignores visual wrapped lines ---

    #[test]
    fn down_moves_across_visual_wrapped_lines() {
        // Widget width 6: border(1)+scrollbar(1)=2 overhead → content=4, wrap=3
        // "abcdef" → wrap_lines at width 3: ["abc", "def"]
        let mut tf = tf_with_width("abcdef", 6);
        assert_eq!(tf.wrap_width(), 3);
        tf.cursor = (0, 1); // visual line 0, display col 1
        tf.input(Input::Down);
        // Should move to visual line 1, display col 1 → char 3+1=4
        assert_eq!(tf.cursor, (0, 4));
    }

    #[test]
    fn up_moves_across_visual_wrapped_lines() {
        // "abcdef" at wrap_width 3 → ["abc", "def"]
        let mut tf = tf_with_width("abcdef", 6);
        assert_eq!(tf.wrap_width(), 3);
        // Cursor at end → (0, 6) on visual line 1
        assert_eq!(tf.cursor, (0, 6));
        tf.input(Input::Up);
        // Should move to visual line 0, display col 3 (clamped to segment end)
        assert_eq!(tf.cursor.0, 0);
        assert!(tf.cursor.1 <= 3, "cursor.1={}", tf.cursor.1);
    }

    // --- Bug: double cursor rendered at wrap boundary ---

    #[test]
    fn no_double_cursor_at_wrap_boundary() {
        // "abcdef" at wrap_width 3 → ["abc", "def"]
        // Place cursor at position 3 (start of "def" = wrap boundary)
        let mut tf = tf_with_width("abcdef", 6);
        tf.cursor = (0, 3);

        let area = Rect::new(0, 0, 6, 3);
        let mut buf = Buffer::empty(area);
        (&tf).render(area, &mut buf);

        let mut reversed_count = 0;
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                if let Some(cell) = buf.cell((x, y))
                    && cell.style().add_modifier.contains(Modifier::REVERSED)
                {
                    reversed_count += 1;
                }
            }
        }
        assert_eq!(
            reversed_count, 1,
            "cursor should appear exactly once, got {}",
            reversed_count
        );
    }

    // ====================================================================
    // Selection tests
    // ====================================================================

    #[test]
    fn shift_left_extends_selection_backward() {
        let mut tf = tf_with("hello");
        tf.set_cursor(pos(0, 2));
        tf.input(Input::SelectLeft);
        let selection = tf.selection();
        assert!(selection.is_some());
        if let Some(selection) = selection {
            assert_eq!(selection.anchor(), pos(0, 2));
            assert_eq!(selection.cursor(), pos(0, 1));
            assert_eq!(
                selection.direction(),
                crate::selection::SelectionDirection::Backward
            );
        }
        assert_eq!(tf.selected_text().as_deref(), Some("e"));
    }

    #[test]
    fn shift_right_extends_selection_forward() {
        let mut tf = tf_with("hello");
        tf.set_cursor(pos(0, 1));
        tf.input(Input::SelectRight);
        tf.input(Input::SelectRight);
        assert_eq!(tf.selected_text().as_deref(), Some("el"));
        assert_eq!(tf.cursor(), pos(0, 3));
    }

    #[test]
    fn shift_home_and_end_select_to_line_bounds() {
        let mut tf = tf_with("hello\nworld");
        tf.set_cursor(pos(0, 3));
        tf.input(Input::SelectHome);
        assert_eq!(tf.selected_text().as_deref(), Some("hel"));
        tf.clear_selection();
        tf.set_cursor(pos(1, 2));
        tf.input(Input::SelectEnd);
        assert_eq!(tf.selected_text().as_deref(), Some("rld"));
    }

    #[test]
    fn shift_up_and_down_extend_visually() {
        let mut tf = tf_with_width("aaa\nbbb", 20);
        tf.set_cursor(pos(1, 2));
        tf.input(Input::SelectUp);
        let selection = tf.selection();
        assert!(selection.is_some());
        if let Some(selection) = selection {
            assert_eq!(selection.anchor(), pos(1, 2));
            assert_eq!(selection.cursor(), pos(0, 2));
        }
        assert_eq!(tf.selected_text().as_deref(), Some("a\nbb"));
    }

    #[test]
    fn shift_movement_back_to_anchor_clears_selection() {
        let mut tf = tf_with("abc");
        tf.set_cursor(pos(0, 1));
        tf.input(Input::SelectRight);
        assert!(tf.has_selection());
        tf.input(Input::SelectLeft);
        assert!(!tf.has_selection());
    }

    #[test]
    fn select_all_selects_entire_buffer() {
        let mut tf = tf_with("ab\ncd");
        tf.input(Input::SelectAll);
        assert_eq!(tf.selected_text().as_deref(), Some("ab\ncd"));
        assert_eq!(tf.cursor(), pos(1, 2));
    }

    #[test]
    fn typing_replaces_selection() {
        let mut tf = tf_with("hello");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 4)));
        tf.input(Input::Char('X'));
        assert_eq!(tf.content(), "hXo");
        assert_eq!(tf.cursor(), pos(0, 2));
        assert!(!tf.has_selection());
    }

    #[test]
    fn backspace_deletes_selection_before_character() {
        let mut tf = tf_with("hello");
        tf.set_selection(Selection::new(pos(0, 4), pos(0, 1)));
        tf.input(Input::Backspace);
        assert_eq!(tf.content(), "ho");
        assert_eq!(tf.cursor(), pos(0, 1));
    }

    #[test]
    fn delete_deletes_selection_across_lines() {
        let mut tf = tf_with("ab\ncd\nef");
        tf.set_selection(Selection::new(pos(0, 1), pos(2, 1)));
        tf.input(Input::Delete);
        assert_eq!(tf.content(), "af");
        assert_eq!(tf.cursor(), pos(0, 1));
    }

    #[test]
    fn arrow_collapses_selection_without_moving() {
        let mut tf = tf_with("hello");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 4)));
        tf.input(Input::Left);
        assert_eq!(tf.cursor(), pos(0, 1));
        assert!(!tf.has_selection());
    }

    #[test]
    fn set_selection_clamps_positions() {
        let mut tf = tf_with("abc\ndef");
        tf.set_selection(Selection::new(pos(0, 1), pos(99, 99)));
        assert_eq!(tf.cursor(), pos(1, 3));
        assert_eq!(tf.selected_text().as_deref(), Some("bc\ndef"));

        tf.set_selection(Selection::new(pos(0, 99), pos(0, 0)));
        assert_eq!(tf.selected_text().as_deref(), Some("abc"));
    }

    #[test]
    fn collapsed_set_selection_clears_selection() {
        let mut tf = tf_with("abc");
        tf.set_selection(Selection::collapsed(pos(0, 2)));
        assert!(!tf.has_selection());
        assert_eq!(tf.cursor(), pos(0, 2));
    }

    #[test]
    fn clear_selection_keeps_cursor() {
        let mut tf = tf_with("abc");
        tf.set_selection(Selection::new(pos(0, 0), pos(0, 2)));
        tf.clear_selection();
        assert_eq!(tf.cursor(), pos(0, 2));
        assert_eq!(tf.selected_text(), None);
    }

    #[test]
    fn collapse_selection_moves_cursor_to_boundary() {
        let mut tf = tf_with("hello");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 4)));
        tf.collapse_selection(false);
        assert_eq!(tf.cursor(), pos(0, 1));
        assert!(!tf.has_selection());

        tf.set_selection(Selection::new(pos(0, 1), pos(0, 4)));
        tf.collapse_selection(true);
        assert_eq!(tf.cursor(), pos(0, 4));
        assert!(!tf.has_selection());
    }

    // ====================================================================
    // Extmark tests
    // ====================================================================

    #[test]
    fn extmark_moves_with_insertions() {
        let mut tf = tf_with("hello");
        let id = tf.add_extmark(pos(0, 2), pos(0, 4), ExtmarkKind::Span);
        tf.set_cursor(pos(0, 1));
        tf.input(Input::Char('X'));
        let mark = tf.extmark(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 3));
            assert_eq!(mark.end(), pos(0, 5));
        }
        tf.input(Input::Backspace);
        let mark = tf.extmark(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 2));
            assert_eq!(mark.end(), pos(0, 4));
        }
    }

    #[test]
    fn atomic_extmark_is_deleted_whole_by_backspace() {
        let mut tf = tf_with("abcdef");
        tf.add_atomic_extmark(pos(0, 2), pos(0, 4));
        tf.set_cursor(pos(0, 4));
        tf.input(Input::Backspace);
        assert_eq!(tf.content(), "abef");
        assert_eq!(tf.cursor(), pos(0, 2));
        assert!(tf.extmarks().is_empty());
    }

    #[test]
    fn atomic_extmark_is_deleted_whole_by_delete() {
        let mut tf = tf_with("abcdef");
        tf.add_atomic_extmark(pos(0, 2), pos(0, 4));
        tf.set_cursor(pos(0, 2));
        tf.input(Input::Delete);
        assert_eq!(tf.content(), "abef");
        assert_eq!(tf.cursor(), pos(0, 2));
    }

    #[test]
    fn atomic_extmark_deleted_when_typing_over_it() {
        let mut tf = tf_with("abcdef");
        tf.add_atomic_extmark(pos(0, 2), pos(0, 4));
        tf.set_selection(Selection::new(pos(0, 2), pos(0, 4)));
        tf.input(Input::Char('X'));
        assert_eq!(tf.content(), "abXef");
    }

    #[test]
    fn cursor_navigation_jumps_over_atomic_span() {
        let mut tf = tf_with("abcdef");
        tf.add_atomic_extmark(pos(0, 2), pos(0, 4));
        tf.set_cursor(pos(0, 2));
        tf.input(Input::Right);
        assert_eq!(tf.cursor(), pos(0, 4));
        tf.input(Input::Left);
        assert_eq!(tf.cursor(), pos(0, 2));
    }

    #[test]
    fn shift_navigation_jumps_over_atomic_span() {
        let mut tf = tf_with("abcdef");
        tf.add_atomic_extmark(pos(0, 2), pos(0, 4));
        tf.set_cursor(pos(0, 2));
        tf.input(Input::SelectRight);
        assert_eq!(tf.cursor(), pos(0, 4));
        assert_eq!(tf.selected_text().as_deref(), Some("cd"));
    }

    #[test]
    fn remove_and_clear_extmarks() {
        let mut tf = tf_with("abc");
        let id = tf.add_extmark(pos(0, 0), pos(0, 1), ExtmarkKind::Span);
        assert!(tf.extmark(id).is_some());
        assert!(tf.remove_extmark(id));
        assert!(tf.extmark(id).is_none());
        tf.add_extmark(pos(0, 0), pos(0, 1), ExtmarkKind::Span);
        tf.clear_extmarks();
        assert!(tf.extmarks().is_empty());
    }

    #[test]
    fn clear_resets_extmarks() {
        let mut tf = tf_with("abc");
        tf.add_extmark(pos(0, 0), pos(0, 1), ExtmarkKind::Span);
        tf.clear();
        assert!(tf.extmarks().is_empty());
    }

    #[test]
    fn extmark_style_is_applied_during_render() {
        let mut tf = tf_with("abc");
        tf.set_padding(Padding::uniform(0));
        tf.required_height(20);
        tf.add_extmark_with_style(
            pos(0, 0),
            pos(0, 2),
            ExtmarkKind::Span,
            Some(Style::default().fg(Color::Red)),
        );
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        (&tf).render(area, &mut buf);
        let cell = buf.cell((1, 0));
        assert!(cell.is_some());
        if let Some(cell) = cell {
            assert_eq!(cell.style().fg, Some(Color::Red));
        }
    }

    // ====================================================================
    // Mouse tests
    // ====================================================================

    #[test]
    fn single_click_moves_cursor() {
        let mut tf = tf_with_width("hello", 20);
        let area = Rect::new(0, 0, 20, 3);
        assert!(tf.handle_mouse(MouseEvent::new(1 + 3, 0), area));
        assert_eq!(tf.cursor(), pos(0, 3));
        assert!(!tf.has_selection());
    }

    #[test]
    fn single_click_clears_existing_selection() {
        let mut tf = tf_with_width("hello", 20);
        tf.select_all();
        let area = Rect::new(0, 0, 20, 3);
        assert!(tf.handle_mouse(MouseEvent::new(1, 0), area));
        assert!(!tf.has_selection());
    }

    #[test]
    fn double_click_selects_word() {
        let mut tf = tf_with_width("hello world", 20);
        let area = Rect::new(0, 0, 20, 3);
        let event = MouseEvent::new(1 + 7, 0).with_kind(ClickKind::Double);
        assert!(tf.handle_mouse(event, area));
        assert_eq!(tf.selected_text().as_deref(), Some("world"));
    }

    #[test]
    fn double_click_selects_punctuation_run() {
        let mut tf = tf_with_width("hi!!!there", 20);
        let area = Rect::new(0, 0, 20, 3);
        let event = MouseEvent::new(1 + 3, 0).with_kind(ClickKind::Double);
        assert!(tf.handle_mouse(event, area));
        assert_eq!(tf.selected_text().as_deref(), Some("!!!"));
    }

    #[test]
    fn triple_click_selects_line() {
        let mut tf = tf_with_width("hello world\nsecond", 20);
        let area = Rect::new(0, 0, 20, 3);
        let event = MouseEvent::new(1 + 4, 0).with_kind(ClickKind::Triple);
        assert!(tf.handle_mouse(event, area));
        assert_eq!(tf.selected_text().as_deref(), Some("hello world"));
        assert_eq!(tf.cursor(), pos(0, 11));
    }

    #[test]
    fn click_maps_second_logical_line() {
        let mut tf = tf_with_width("ab\ncd", 20);
        let area = Rect::new(0, 0, 20, 3);
        assert!(tf.handle_mouse(MouseEvent::new(1 + 1, 1), area));
        assert_eq!(tf.cursor(), pos(1, 1));
    }

    #[test]
    fn click_inside_atomic_span_snaps_to_boundary() {
        let mut tf = tf_with_width("abcdef", 20);
        tf.add_atomic_extmark(pos(0, 2), pos(0, 4));
        let area = Rect::new(0, 0, 20, 3);
        assert!(tf.handle_mouse(MouseEvent::new(1 + 3, 0), area));
        assert!(tf.cursor() == pos(0, 2) || tf.cursor() == pos(0, 4));
        assert!(!tf.has_selection());
    }

    #[test]
    fn right_click_is_ignored() {
        let mut tf = tf_with_width("hello", 20);
        let area = Rect::new(0, 0, 20, 3);
        let event = MouseEvent::new(1, 0).with_button(MouseButton::Right);
        assert!(!tf.handle_mouse(event, area));
    }

    #[test]
    fn click_outside_text_area_is_ignored() {
        let mut tf = tf_with_width("hello", 20);
        let area = Rect::new(0, 0, 20, 3);
        assert!(!tf.handle_mouse(MouseEvent::new(0, 0), area));
        assert!(!tf.handle_mouse(MouseEvent::new(5, 10), area));
    }

    // ====================================================================
    // Display-cell conversion tests
    // ====================================================================

    #[test]
    fn ascii_char_and_cell_offsets_match() {
        let tf = TextField::new(Theme::default());
        assert_eq!(tf.char_to_cell("abc", 0), 0);
        assert_eq!(tf.char_to_cell("abc", 2), 2);
        assert_eq!(tf.cell_to_char("abc", 2), 2);
        assert_eq!(tf.cell_to_char("abc", 99), 3);
    }

    #[test]
    fn wide_char_cell_offsets() {
        let tf = TextField::new(Theme::default());
        assert_eq!(tf.char_to_cell("a日b", 2), 3);
        assert_eq!(tf.cell_to_char("a日b", 1), 1);
        assert_eq!(tf.cell_to_char("a日b", 2), 1);
        assert_eq!(tf.cell_to_char("a日b", 3), 2);
    }

    #[test]
    fn tab_cell_offsets_respect_tab_stops() {
        let mut tf = TextField::new(Theme::default());
        tf.set_tab_width(4);
        assert_eq!(tf.char_to_cell("\tx", 1), 4);
        assert_eq!(tf.char_to_cell("ab\tx", 3), 4);
        assert_eq!(tf.cell_to_char("\tx", 3), 0);
        assert_eq!(tf.cell_to_char("\tx", 4), 1);

        tf.set_tab_width(8);
        assert_eq!(tf.char_to_cell("ab\tx", 3), 8);
    }

    #[test]
    fn tab_width_has_minimum_one() {
        let mut tf = TextField::new(Theme::default());
        tf.set_tab_width(0);
        assert_eq!(tf.tab_width(), 1);
    }

    #[test]
    fn line_conversion_helpers() {
        let tf = tf_with("a\tb");
        assert_eq!(tf.line_char_to_cell(0, 2), 4);
        assert_eq!(tf.line_cell_to_char(0, 4), 2);
        assert_eq!(tf.line_char_to_cell(9, 0), 0);
    }

    #[test]
    fn control_notation_is_two_cells() {
        let tf = TextField::new(Theme::default());
        assert_eq!(TextField::control_notation('\u{0c}').as_deref(), Some("^L"));
        assert_eq!(TextField::control_notation('\u{7f}').as_deref(), Some("^?"));
        assert_eq!(TextField::control_notation('a'), None);
        assert_eq!(tf.char_display_width('\u{0c}', 0), 2);
        assert_eq!(tf.char_to_cell("a\u{0c}b", 2), 3);
        assert_eq!(tf.char_to_cell("a\u{0c}b", 3), 4);
    }

    #[test]
    fn control_char_renders_with_caret_notation() {
        let mut tf = tf_with("a\u{0c}b");
        tf.set_padding(Padding::uniform(0));
        tf.required_height(20);
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        (&tf).render(area, &mut buf);
        let caret = buf.cell((2, 0));
        let letter = buf.cell((3, 0));
        assert!(caret.is_some());
        assert!(letter.is_some());
        if let Some(caret) = caret {
            assert_eq!(caret.symbol(), "^");
        }
        if let Some(letter) = letter {
            assert_eq!(letter.symbol(), "L");
        }
    }

    #[test]
    fn tab_renders_as_spaces_up_to_tab_stop() {
        let mut tf = tf_with("\tx");
        tf.set_padding(Padding::uniform(0));
        tf.set_tab_width(4);
        tf.required_height(20);
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        (&tf).render(area, &mut buf);
        let x_cell = buf.cell((1 + 4, 0));
        assert!(x_cell.is_some());
        if let Some(x_cell) = x_cell {
            assert_eq!(x_cell.symbol(), "x");
        }
    }

    // ====================================================================
    // Line deletion tests
    // ====================================================================

    #[test]
    fn delete_to_line_start_deletes_prefix() {
        let mut tf = tf_with("hello world");
        tf.set_cursor(pos(0, 6));
        tf.input(Input::DeleteToLineStart);
        assert_eq!(tf.content(), "world");
        assert_eq!(tf.cursor(), pos(0, 0));
    }

    #[test]
    fn delete_to_line_start_at_start_joins_previous_line() {
        let mut tf = tf_with("ab\ncd");
        tf.set_cursor(pos(1, 0));
        tf.input(Input::DeleteToLineStart);
        assert_eq!(tf.content(), "abcd");
        assert_eq!(tf.cursor(), pos(0, 2));
    }

    #[test]
    fn delete_to_line_end_deletes_suffix() {
        let mut tf = tf_with("hello world");
        tf.set_cursor(pos(0, 5));
        tf.input(Input::DeleteToLineEnd);
        assert_eq!(tf.content(), "hello");
        assert_eq!(tf.cursor(), pos(0, 5));
    }

    #[test]
    fn delete_to_line_end_at_end_joins_next_line() {
        let mut tf = tf_with("ab\ncd");
        tf.set_cursor(pos(0, 2));
        tf.input(Input::DeleteToLineEnd);
        assert_eq!(tf.content(), "abcd");
        assert_eq!(tf.cursor(), pos(0, 2));
    }

    #[test]
    fn delete_to_line_start_with_selection_deletes_selection_only() {
        let mut tf = tf_with("hello world");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 4)));
        tf.input(Input::DeleteToLineStart);
        assert_eq!(tf.content(), "ho world");
        assert_eq!(tf.cursor(), pos(0, 1));
    }

    // ====================================================================
    // Max length tests
    // ====================================================================

    #[test]
    fn max_length_rejects_extra_typing() {
        let mut tf = TextField::new(Theme::default());
        tf.set_max_length(3);
        tf.input(Input::Char('a'));
        tf.input(Input::Char('b'));
        tf.input(Input::Char('c'));
        assert_eq!(tf.input(Input::Char('d')), TextFieldAction::Ignored);
        assert_eq!(tf.content(), "abc");
    }

    #[test]
    fn max_length_insert_replaces_selection() {
        let mut tf = TextField::new(Theme::default());
        tf.set_max_length(3);
        tf.insert_str("abc");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 2)));
        tf.input(Input::Char('X'));
        assert_eq!(tf.content(), "aXc");
        assert_eq!(tf.content().chars().count(), 3);
    }

    #[test]
    fn max_length_truncates_paste_after_replacing_selection() {
        let mut tf = TextField::new(Theme::default());
        tf.set_max_length(3);
        tf.insert_str("abc");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 2)));
        assert!(tf.insert_str("XY"));
        assert_eq!(tf.content(), "aXc");
    }

    #[test]
    fn max_length_accepts_paste_when_selection_makes_room() {
        let mut tf = TextField::new(Theme::default());
        tf.set_max_length(5);
        tf.insert_str("hello");
        tf.set_selection(Selection::new(pos(0, 1), pos(0, 4)));
        assert!(tf.insert_str("XY"));
        assert_eq!(tf.content(), "hXYo");
    }

    #[test]
    fn clear_max_length_allows_more_input() {
        let mut tf = TextField::new(Theme::default());
        tf.set_max_length(1);
        tf.input(Input::Char('a'));
        assert_eq!(tf.input(Input::Char('b')), TextFieldAction::Ignored);
        tf.clear_max_length();
        assert_eq!(tf.input(Input::Char('b')), TextFieldAction::Edited);
        assert_eq!(tf.content(), "ab");
    }

    // ====================================================================
    // Selection rendering tests
    // ====================================================================

    #[test]
    fn selection_is_rendered_reversed() {
        let mut tf = tf_with("abc");
        tf.set_padding(Padding::uniform(0));
        tf.required_height(20);
        tf.set_selection(Selection::new(pos(0, 0), pos(0, 2)));
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        (&tf).render(area, &mut buf);
        let cell = buf.cell((1, 0));
        assert!(cell.is_some());
        if let Some(cell) = cell {
            assert!(
                cell.style().add_modifier.contains(Modifier::REVERSED),
                "selected cell should be reversed"
            );
        }
    }
}
