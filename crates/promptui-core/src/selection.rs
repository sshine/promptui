//! Text selection and extmark types shared by editing widgets.
//!
//! Positions are expressed as `(row, col)` character offsets into a buffer
//! represented as a `Vec<String>`. They deliberately are not byte offsets so
//! they survive multi-byte characters and can be moved by edits.
//!
//! The module contains:
//!
//! - [`Selection`], an anchor/cursor pair with direction and normalization.
//! - Buffer helpers that extract, replace, and delete a selected range.
//! - [`ExtmarkSet`], named ranges that move with text edits. Atomic extmarks
//!   are ranges that editing operations delete as a whole and that cursor
//!   navigation jumps over.

use std::ops::Range;

use ratatui::style::Style;

/// A character position in a multi-line text buffer.
///
/// Ordering is lexicographic by row and then by column, which makes it
/// suitable for normalizing selection ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Position {
    /// Zero-based logical line index.
    pub row: usize,
    /// Zero-based character offset within the line.
    pub col: usize,
}

impl Position {
    /// Creates a new position.
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

impl From<(usize, usize)> for Position {
    fn from((row, col): (usize, usize)) -> Self {
        Self::new(row, col)
    }
}

impl From<Position> for (usize, usize) {
    fn from(pos: Position) -> Self {
        (pos.row, pos.col)
    }
}

/// Direction from a selection's anchor towards its cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionDirection {
    /// Anchor and cursor are at the same position.
    #[default]
    Collapsed,
    /// The cursor is after the anchor.
    Forward,
    /// The cursor is before the anchor.
    Backward,
}

/// A text selection with a fixed anchor and a moving cursor.
///
/// The cursor is the active end of the selection and is the position where
/// editing resumes. The anchor is the fixed end. Either can come first in the
/// buffer, hence [`SelectionDirection`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    anchor: Position,
    cursor: Position,
}

impl Selection {
    /// Creates a selection from an anchor and a cursor.
    pub const fn new(anchor: Position, cursor: Position) -> Self {
        Self { anchor, cursor }
    }

    /// Creates a collapsed selection at `pos`.
    pub const fn collapsed(pos: Position) -> Self {
        Self {
            anchor: pos,
            cursor: pos,
        }
    }

    /// The fixed end of the selection.
    pub const fn anchor(&self) -> Position {
        self.anchor
    }

    /// The active end of the selection.
    pub const fn cursor(&self) -> Position {
        self.cursor
    }

    /// Replaces the fixed end of the selection.
    pub fn set_anchor(&mut self, anchor: Position) {
        self.anchor = anchor;
    }

    /// Replaces the active end of the selection.
    pub fn set_cursor(&mut self, cursor: Position) {
        self.cursor = cursor;
    }

    /// The direction from anchor to cursor.
    pub fn direction(&self) -> SelectionDirection {
        match self.anchor.cmp(&self.cursor) {
            std::cmp::Ordering::Less => SelectionDirection::Forward,
            std::cmp::Ordering::Greater => SelectionDirection::Backward,
            std::cmp::Ordering::Equal => SelectionDirection::Collapsed,
        }
    }

    /// Whether the selection covers no characters.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.cursor
    }

    /// Returns `(start, end)` in buffer order, regardless of direction.
    pub fn normalized(&self) -> (Position, Position) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    /// The normalized selection as a standard range.
    pub fn normalized_range(&self) -> Range<Position> {
        let (start, end) = self.normalized();
        start..end
    }

    /// Collapses the selection to its start (in buffer order).
    pub fn collapse_to_start(&mut self) {
        let start = self.normalized().0;
        self.anchor = start;
        self.cursor = start;
    }

    /// Collapses the selection to its end (in buffer order).
    pub fn collapse_to_end(&mut self) {
        let end = self.normalized().1;
        self.anchor = end;
        self.cursor = end;
    }

    /// Extracts the selected text from `lines`.
    ///
    /// Lines are joined with `\n` when the selection spans multiple logical
    /// lines. Out-of-range positions are treated as line boundaries.
    pub fn text(&self, lines: &[String]) -> String {
        let (start, end) = self.normalized();
        if start == end {
            return String::new();
        }

        if start.row == end.row {
            return lines
                .get(start.row)
                .map_or_else(String::new, |line| char_slice(line, start.col, end.col));
        }

        let mut parts = Vec::new();
        if let Some(first) = lines.get(start.row) {
            parts.push(char_slice(first, start.col, usize::MAX));
        }
        for line in lines.iter().take(end.row).skip(start.row.saturating_add(1)) {
            parts.push(line.clone());
        }
        if let Some(last) = lines.get(end.row) {
            parts.push(char_slice(last, 0, end.col));
        }
        parts.join("\n")
    }
}

/// Clamps a position into the bounds of `lines`.
pub fn clamp_position(lines: &[String], pos: Position) -> Position {
    let row = pos.row.min(lines.len().saturating_sub(1));
    let len = lines.get(row).map_or(0, |line| line.chars().count());
    Position::new(row, pos.col.min(len))
}

/// Returns the number of characters in a normalized range.
pub fn char_count(lines: &[String], start: Position, end: Position) -> usize {
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    if start == end {
        return 0;
    }
    Selection::new(start, end).text(lines).chars().count()
}

/// Replaces the half-open range `start..end` with `text`.
///
/// Returns the cursor position immediately after the inserted text. The
/// returned position is before any suffix that followed the replaced range on
/// the final line.
pub fn replace_range(
    lines: &mut Vec<String>,
    start: Position,
    end: Position,
    text: &str,
) -> Position {
    if lines.is_empty() {
        lines.push(String::new());
    }

    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let start = clamp_position(lines, start);
    let end = clamp_position(lines, end);

    let prefix: String = lines
        .get(start.row)
        .map_or_else(String::new, |line| char_slice(line, 0, start.col));
    let suffix: String = lines
        .get(end.row)
        .map_or_else(String::new, |line| char_slice(line, end.col, usize::MAX));

    let replacement: Vec<&str> = text.split('\n').collect();
    let replacement_len = replacement.len();
    let mut new_lines = Vec::with_capacity(replacement_len);

    for (index, part) in replacement.iter().enumerate() {
        let mut line = String::new();
        if index == 0 {
            line.push_str(&prefix);
        }
        line.push_str(part);
        if index + 1 == replacement_len {
            line.push_str(&suffix);
        }
        new_lines.push(line);
    }

    lines.splice(start.row..=end.row, new_lines);

    let cursor_row = start.row + replacement_len.saturating_sub(1);
    let cursor_col = if replacement_len == 1 {
        start
            .col
            .saturating_add(replacement.first().map_or(0, |part| part.chars().count()))
    } else {
        replacement.last().map_or(0, |part| part.chars().count())
    };
    Position::new(cursor_row, cursor_col)
}

/// Deletes the half-open range `start..end`.
///
/// Returns the position where the deleted text used to start.
pub fn delete_range(lines: &mut Vec<String>, start: Position, end: Position) -> Position {
    replace_range(lines, start, end, "")
}

/// Replaces the selected text with `text`.
///
/// Returns `None` when the selection is collapsed.
pub fn replace_selection(
    lines: &mut Vec<String>,
    selection: &Selection,
    text: &str,
) -> Option<Position> {
    if selection.is_empty() {
        return None;
    }
    let (start, end) = selection.normalized();
    Some(replace_range(lines, start, end, text))
}

/// Deletes the selected text.
///
/// Returns `None` when the selection is collapsed.
pub fn delete_selection(lines: &mut Vec<String>, selection: &Selection) -> Option<Position> {
    if selection.is_empty() {
        return None;
    }
    let (start, end) = selection.normalized();
    Some(delete_range(lines, start, end))
}

/// Identifier of an extmark within an [`ExtmarkSet`].
pub type ExtmarkId = u64;

/// The behavior of an extmark range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtmarkKind {
    /// A range that moves with edits but does not alter editing behavior.
    Span,
    /// A range that is deleted as a whole and that the cursor jumps over.
    Atomic,
}

/// A named range attached to buffer content.
///
/// Extmarks are half-open ranges `start..end`. Their positions are character
/// based so they move correctly with insertions and deletions. Optional styles
/// are patched onto the text style during rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct Extmark {
    id: ExtmarkId,
    start: Position,
    end: Position,
    kind: ExtmarkKind,
    style: Option<Style>,
}

impl Extmark {
    /// Unique identifier within its [`ExtmarkSet`].
    pub const fn id(&self) -> ExtmarkId {
        self.id
    }

    /// Inclusive start position.
    pub const fn start(&self) -> Position {
        self.start
    }

    /// Exclusive end position.
    pub const fn end(&self) -> Position {
        self.end
    }

    /// The extmark behavior.
    pub const fn kind(&self) -> ExtmarkKind {
        self.kind
    }

    /// Whether this is an atomic span.
    pub const fn is_atomic(&self) -> bool {
        matches!(self.kind, ExtmarkKind::Atomic)
    }

    /// Optional style patched over the text style while rendering.
    pub const fn style(&self) -> Option<Style> {
        self.style
    }

    /// Whether this extmark covers `pos` (half-open range).
    pub fn contains(&self, pos: Position) -> bool {
        self.start <= pos && pos < self.end
    }
}

/// A collection of extmarks with stable IDs.
///
/// Deleting content removes marks that collapse to an empty range. Inserting
/// content at a mark's start pushes the start forward, but inserting exactly
/// at a mark's end does not extend the mark.
#[derive(Debug, Clone, Default)]
pub struct ExtmarkSet {
    next_id: ExtmarkId,
    marks: Vec<Extmark>,
}

impl ExtmarkSet {
    /// Creates an empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an extmark without a style.
    pub fn add(&mut self, start: Position, end: Position, kind: ExtmarkKind) -> ExtmarkId {
        self.add_with_style(start, end, kind, None)
    }

    /// Adds an extmark with an optional rendering style.
    pub fn add_with_style(
        &mut self,
        start: Position,
        end: Position,
        kind: ExtmarkKind,
        style: Option<Style>,
    ) -> ExtmarkId {
        let (start, end) = normalize(start, end);
        let id = self.next_id.saturating_add(1);
        self.next_id = id;
        self.marks.push(Extmark {
            id,
            start,
            end,
            kind,
            style,
        });
        id
    }

    /// Removes an extmark by ID. Returns whether it existed.
    pub fn remove(&mut self, id: ExtmarkId) -> bool {
        let before = self.marks.len();
        self.marks.retain(|mark| mark.id != id);
        self.marks.len() != before
    }

    /// Removes all extmarks. IDs are not reused.
    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// Number of extmarks.
    pub fn len(&self) -> usize {
        self.marks.len()
    }

    /// Whether there are no extmarks.
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Looks up an extmark by ID.
    pub fn get(&self, id: ExtmarkId) -> Option<&Extmark> {
        self.marks.iter().find(|mark| mark.id == id)
    }

    /// Iterates over all extmarks in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &Extmark> + '_ {
        self.marks.iter()
    }

    /// Iterates over extmarks covering `pos`.
    pub fn marks_at(&self, pos: Position) -> impl Iterator<Item = &Extmark> + '_ {
        self.marks.iter().filter(move |mark| mark.contains(pos))
    }

    /// Iterates over extmarks overlapping the half-open range `start..end`.
    pub fn overlapping(
        &self,
        start: Position,
        end: Position,
    ) -> impl Iterator<Item = &Extmark> + '_ {
        self.marks
            .iter()
            .filter(move |mark| mark.start < end && start < mark.end)
    }

    /// The atomic span covering `pos`, if any.
    pub fn atomic_span_at(&self, pos: Position) -> Option<&Extmark> {
        self.marks
            .iter()
            .find(|mark| mark.is_atomic() && mark.contains(pos))
    }

    /// The atomic span starting at `pos`, if any.
    pub fn atomic_span_starting_at(&self, pos: Position) -> Option<&Extmark> {
        self.marks
            .iter()
            .find(|mark| mark.is_atomic() && mark.start == pos && mark.start < mark.end)
    }

    /// The atomic span ending at `pos`, if any.
    pub fn atomic_span_ending_at(&self, pos: Position) -> Option<&Extmark> {
        self.marks
            .iter()
            .find(|mark| mark.is_atomic() && mark.end == pos && mark.start < mark.end)
    }

    /// The merged style of every styled extmark covering `pos`.
    pub fn style_at(&self, pos: Position) -> Option<Style> {
        let mut result: Option<Style> = None;
        for mark in self.marks_at(pos) {
            if let Some(style) = mark.style {
                result = Some(match result {
                    Some(base) => base.patch(style),
                    None => style,
                });
            }
        }
        result
    }

    /// Extends `start..end` to fully cover every atomic span it overlaps.
    pub fn expand_to_atomics(&self, start: Position, end: Position) -> (Position, Position) {
        let (mut start, mut end) = normalize(start, end);
        if start == end {
            return (start, end);
        }

        loop {
            let before = (start, end);
            let mut new_start = start;
            let mut new_end = end;
            for mark in self.marks.iter().filter(|mark| mark.is_atomic()) {
                if mark.start < new_end && new_start < mark.end {
                    new_start = new_start.min(mark.start);
                    new_end = new_end.max(mark.end);
                }
            }
            start = new_start;
            end = new_end;
            if (start, end) == before {
                break;
            }
        }
        (start, end)
    }

    /// Moves positions for text inserted at `at`, ending at `inserted_end`.
    pub fn apply_insert(&mut self, at: Position, inserted_end: Position) {
        if at == inserted_end {
            return;
        }
        for mark in &mut self.marks {
            mark.start = shift_for_insert(mark.start, at, inserted_end, true);
            mark.end = shift_for_insert(mark.end, at, inserted_end, false);
        }
        self.marks.retain(|mark| mark.start < mark.end);
    }

    /// Moves positions for the deleted half-open range `start..end`.
    pub fn apply_delete(&mut self, start: Position, end: Position) {
        let (start, end) = normalize(start, end);
        if start == end {
            return;
        }
        for mark in &mut self.marks {
            mark.start = shift_for_delete(mark.start, start, end);
            mark.end = shift_for_delete(mark.end, start, end);
        }
        self.marks.retain(|mark| mark.start < mark.end);
    }
}

fn normalize(start: Position, end: Position) -> (Position, Position) {
    if start <= end {
        (start, end)
    } else {
        (end, start)
    }
}

fn shift_for_insert(
    pos: Position,
    at: Position,
    inserted_end: Position,
    is_start: bool,
) -> Position {
    if pos < at {
        return pos;
    }
    if pos == at {
        return if is_start { inserted_end } else { pos };
    }

    if pos.row == at.row {
        Position::new(
            inserted_end.row,
            inserted_end
                .col
                .saturating_add(pos.col.saturating_sub(at.col)),
        )
    } else {
        Position::new(
            pos.row
                .saturating_add(inserted_end.row.saturating_sub(at.row)),
            pos.col,
        )
    }
}

fn shift_for_delete(pos: Position, start: Position, end: Position) -> Position {
    if pos <= start {
        pos
    } else if pos >= end {
        if pos.row == end.row {
            Position::new(
                start.row,
                start.col.saturating_add(pos.col.saturating_sub(end.col)),
            )
        } else {
            Position::new(
                pos.row.saturating_sub(end.row.saturating_sub(start.row)),
                pos.col,
            )
        }
    } else {
        start
    }
}

fn char_slice(line: &str, start: usize, end: usize) -> String {
    line.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| (*part).to_string()).collect()
    }

    fn pos(row: usize, col: usize) -> Position {
        Position::new(row, col)
    }

    #[test]
    fn selection_direction_forward() {
        let selection = Selection::new(pos(0, 1), pos(0, 3));
        assert_eq!(selection.direction(), SelectionDirection::Forward);
        assert!(!selection.is_empty());
        assert_eq!(selection.normalized(), (pos(0, 1), pos(0, 3)));
    }

    #[test]
    fn selection_direction_backward() {
        let selection = Selection::new(pos(1, 2), pos(0, 1));
        assert_eq!(selection.direction(), SelectionDirection::Backward);
        assert_eq!(selection.normalized(), (pos(0, 1), pos(1, 2)));
    }

    #[test]
    fn selection_direction_collapsed() {
        let selection = Selection::collapsed(pos(2, 2));
        assert_eq!(selection.direction(), SelectionDirection::Collapsed);
        assert!(selection.is_empty());
        assert_eq!(selection.normalized(), (pos(2, 2), pos(2, 2)));
    }

    #[test]
    fn selection_text_single_line_forward() {
        let buffer = lines(&["hello world"]);
        let selection = Selection::new(pos(0, 6), pos(0, 11));
        assert_eq!(selection.text(&buffer), "world");
    }

    #[test]
    fn selection_text_single_line_backward() {
        let buffer = lines(&["hello world"]);
        let selection = Selection::new(pos(0, 11), pos(0, 6));
        assert_eq!(selection.text(&buffer), "world");
    }

    #[test]
    fn selection_text_multiline() {
        let buffer = lines(&["alpha", "beta", "gamma"]);
        let selection = Selection::new(pos(0, 2), pos(2, 3));
        assert_eq!(selection.text(&buffer), "pha\nbeta\ngam");
    }

    #[test]
    fn selection_text_multiple_newlines() {
        let buffer = lines(&["a", "", "c"]);
        let selection = Selection::new(pos(0, 0), pos(2, 1));
        assert_eq!(selection.text(&buffer), "a\n\nc");
    }

    #[test]
    fn selection_text_unicode_uses_char_offsets() {
        let buffer = lines(&["aé日z"]);
        let selection = Selection::new(pos(0, 1), pos(0, 3));
        assert_eq!(selection.text(&buffer), "é日");
    }

    #[test]
    fn collapse_to_start_and_end() {
        let mut selection = Selection::new(pos(1, 3), pos(0, 2));
        selection.collapse_to_start();
        assert_eq!(selection.anchor(), pos(0, 2));
        assert_eq!(selection.cursor(), pos(0, 2));

        let mut selection = Selection::new(pos(1, 3), pos(0, 2));
        selection.collapse_to_end();
        assert_eq!(selection.anchor(), pos(1, 3));
        assert_eq!(selection.cursor(), pos(1, 3));
    }

    #[test]
    fn replace_range_single_line() {
        let mut buffer = lines(&["hello world"]);
        let cursor = replace_range(&mut buffer, pos(0, 6), pos(0, 11), "there");
        assert_eq!(buffer, lines(&["hello there"]));
        assert_eq!(cursor, pos(0, 11));
    }

    #[test]
    fn replace_range_multiline_with_multiline_text() {
        let mut buffer = lines(&["aaa", "bbb", "ccc"]);
        let cursor = replace_range(&mut buffer, pos(0, 1), pos(2, 2), "X\nY");
        assert_eq!(buffer, lines(&["aX", "Yc"]));
        assert_eq!(cursor, pos(1, 1));
    }

    #[test]
    fn replace_range_insert_without_delete() {
        let mut buffer = lines(&["ab"]);
        let cursor = replace_range(&mut buffer, pos(0, 1), pos(0, 1), "XY");
        assert_eq!(buffer, lines(&["aXYb"]));
        assert_eq!(cursor, pos(0, 3));
    }

    #[test]
    fn delete_range_joins_lines() {
        let mut buffer = lines(&["abc", "def"]);
        let cursor = delete_range(&mut buffer, pos(0, 2), pos(1, 1));
        assert_eq!(buffer, lines(&["abef"]));
        assert_eq!(cursor, pos(0, 2));
    }

    #[test]
    fn replace_selection_returns_none_when_collapsed() {
        let mut buffer = lines(&["abc"]);
        let selection = Selection::collapsed(pos(0, 1));
        assert_eq!(replace_selection(&mut buffer, &selection, "x"), None);
        assert_eq!(buffer, lines(&["abc"]));
    }

    #[test]
    fn delete_selection_deletes_range() {
        let mut buffer = lines(&["abcdef"]);
        let selection = Selection::new(pos(0, 4), pos(0, 1));
        assert_eq!(delete_selection(&mut buffer, &selection), Some(pos(0, 1)));
        assert_eq!(buffer, lines(&["aef"]));
    }

    #[test]
    fn char_count_matches_selected_text() {
        let buffer = lines(&["ab", "cd"]);
        assert_eq!(char_count(&buffer, pos(0, 1), pos(1, 1)), 3);
    }

    #[test]
    fn clamp_position_clamps_row_and_column() {
        let buffer = lines(&["abc", "de"]);
        assert_eq!(clamp_position(&buffer, pos(9, 9)), pos(1, 2));
        assert_eq!(clamp_position(&buffer, pos(0, 2)), pos(0, 2));
    }

    #[test]
    fn extmark_add_get_and_remove() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 1), pos(0, 3), ExtmarkKind::Span);
        assert_eq!(set.len(), 1);
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 1));
            assert_eq!(mark.end(), pos(0, 3));
            assert_eq!(mark.kind(), ExtmarkKind::Span);
            assert!(!mark.is_atomic());
        }
        assert!(set.remove(id));
        assert!(!set.remove(id));
        assert!(set.is_empty());
    }

    #[test]
    fn extmark_ids_are_unique_and_clear_does_not_reuse() {
        let mut set = ExtmarkSet::new();
        let first = set.add(pos(0, 0), pos(0, 1), ExtmarkKind::Span);
        set.clear();
        let second = set.add(pos(0, 0), pos(0, 1), ExtmarkKind::Span);
        assert_ne!(first, second);
    }

    #[test]
    fn extmark_insert_before_moves_mark() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 4), ExtmarkKind::Span);
        set.apply_insert(pos(0, 1), pos(0, 3));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 4));
            assert_eq!(mark.end(), pos(0, 6));
        }
    }

    #[test]
    fn extmark_insert_inside_grows_mark() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 6), ExtmarkKind::Span);
        set.apply_insert(pos(0, 4), pos(0, 5));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 2));
            assert_eq!(mark.end(), pos(0, 7));
        }
    }

    #[test]
    fn extmark_insert_at_end_does_not_extend() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 4), ExtmarkKind::Span);
        set.apply_insert(pos(0, 4), pos(0, 5));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 2));
            assert_eq!(mark.end(), pos(0, 4));
        }
    }

    #[test]
    fn extmark_insert_at_start_pushes_mark() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 4), ExtmarkKind::Span);
        set.apply_insert(pos(0, 2), pos(0, 3));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 3));
            assert_eq!(mark.end(), pos(0, 5));
        }
    }

    #[test]
    fn extmark_insert_multiline_shifts_later_lines() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 1), pos(1, 2), ExtmarkKind::Span);
        set.apply_insert(pos(0, 1), pos(1, 0));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(1, 0));
            assert_eq!(mark.end(), pos(2, 2));
        }
    }

    #[test]
    fn extmark_insert_before_on_same_row_shifts_column() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(1, 0), pos(1, 3), ExtmarkKind::Span);
        set.apply_insert(pos(1, 0), pos(1, 2));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(1, 2));
            assert_eq!(mark.end(), pos(1, 5));
        }
    }

    #[test]
    fn extmark_delete_before_shifts_mark() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 3), pos(0, 5), ExtmarkKind::Span);
        set.apply_delete(pos(0, 1), pos(0, 3));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 1));
            assert_eq!(mark.end(), pos(0, 3));
        }
    }

    #[test]
    fn extmark_delete_across_lines_shifts_mark() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(2, 1), pos(2, 3), ExtmarkKind::Span);
        set.apply_delete(pos(0, 2), pos(1, 1));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(1, 1));
            assert_eq!(mark.end(), pos(1, 3));
        }
    }

    #[test]
    fn extmark_delete_intersecting_collapses_to_start() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 6), ExtmarkKind::Span);
        set.apply_delete(pos(0, 4), pos(0, 7));
        let mark = set.get(id);
        assert!(mark.is_some());
        if let Some(mark) = mark {
            assert_eq!(mark.start(), pos(0, 2));
            assert_eq!(mark.end(), pos(0, 4));
        }
    }

    #[test]
    fn extmark_delete_covered_mark_is_removed() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 4), ExtmarkKind::Span);
        set.apply_delete(pos(0, 1), pos(0, 5));
        assert!(set.get(id).is_none());
        assert!(set.is_empty());
    }

    #[test]
    fn expand_to_atomics_covers_overlapping_spans() {
        let mut set = ExtmarkSet::new();
        set.add(pos(0, 1), pos(0, 3), ExtmarkKind::Atomic);
        set.add(pos(0, 5), pos(0, 8), ExtmarkKind::Atomic);
        assert_eq!(
            set.expand_to_atomics(pos(0, 2), pos(0, 4)),
            (pos(0, 1), pos(0, 4))
        );
        assert_eq!(
            set.expand_to_atomics(pos(0, 2), pos(0, 6)),
            (pos(0, 1), pos(0, 8))
        );
    }

    #[test]
    fn expand_to_atomics_ignores_regular_spans() {
        let mut set = ExtmarkSet::new();
        set.add(pos(0, 1), pos(0, 8), ExtmarkKind::Span);
        assert_eq!(
            set.expand_to_atomics(pos(0, 2), pos(0, 3)),
            (pos(0, 2), pos(0, 3))
        );
    }

    #[test]
    fn atomic_span_queries() {
        let mut set = ExtmarkSet::new();
        let id = set.add(pos(0, 2), pos(0, 5), ExtmarkKind::Atomic);
        assert_eq!(set.atomic_span_at(pos(0, 3)).map(Extmark::id), Some(id));
        assert_eq!(
            set.atomic_span_starting_at(pos(0, 2)).map(Extmark::id),
            Some(id)
        );
        assert_eq!(
            set.atomic_span_ending_at(pos(0, 5)).map(Extmark::id),
            Some(id)
        );
        assert!(set.atomic_span_at(pos(0, 5)).is_none());
    }

    #[test]
    fn style_at_patches_all_marks() {
        let mut set = ExtmarkSet::new();
        set.add_with_style(
            pos(0, 0),
            pos(0, 4),
            ExtmarkKind::Span,
            Some(Style::default().fg(ratatui::style::Color::Red)),
        );
        set.add_with_style(
            pos(0, 0),
            pos(0, 4),
            ExtmarkKind::Span,
            Some(Style::default().bg(ratatui::style::Color::Blue)),
        );
        let style = set.style_at(pos(0, 1));
        assert!(style.is_some());
        if let Some(style) = style {
            assert_eq!(style.fg, Some(ratatui::style::Color::Red));
            assert_eq!(style.bg, Some(ratatui::style::Color::Blue));
        }
    }
}
