//! A diff viewer with unified and split layouts, parsed with `similar`.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{StatefulWidget, Widget};
use similar::{DiffOp, TextDiff};

use crate::theme::DiffTheme;

/// Layout used to display a [`Diff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffView {
    /// Removed and added lines stacked in one column.
    #[default]
    Unified,
    /// Removed and added lines side by side.
    Split,
}

/// The kind of a diff line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Addition,
    Deletion,
}

impl DiffLineKind {
    pub const fn sign(self) -> char {
        match self {
            Self::Context => ' ',
            Self::Addition => '+',
            Self::Deletion => '-',
        }
    }
}

/// One line in a [`DiffHunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    /// 1-based line number in the old file, if the line exists there.
    pub old_lineno: Option<usize>,
    /// 1-based line number in the new file, if the line exists there.
    pub new_lineno: Option<usize>,
    pub content: String,
}

/// A contiguous group of changes plus surrounding context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    /// First old line in the hunk. Zero for an insertion before the first
    /// line, otherwise 1-based.
    pub old_start: usize,
    pub old_count: usize,
    /// First new line in the hunk. Zero for a deletion before the first line,
    /// otherwise 1-based.
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<DiffLine>,
}

impl DiffHunk {
    /// Standard unified hunk header, for example `@@ -1,3 +1,4 @@`.
    pub fn header(&self) -> String {
        format!(
            "@@ -{},{} +{},{} @@",
            self.old_start, self.old_count, self.new_start, self.new_count
        )
    }
}

/// A renderable row produced from a hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffRow {
    HunkHeader(String),
    Unified(DiffLine),
    Split {
        left: Option<DiffLine>,
        right: Option<DiffLine>,
    },
}

/// Scroll state for rendering a [`Diff`] as a
/// [`StatefulWidget`](ratatui::widgets::StatefulWidget).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffState {
    pub scroll: u16,
    pub follow_tail: bool,
}

impl DiffState {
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
}

/// A scrollable diff of two text buffers.
///
/// ```
/// use promptui_code::{Diff, DiffView};
///
/// let diff = Diff::new("a\nb\n", "a\nc\n").with_view(DiffView::Unified);
/// assert_eq!(diff.hunks().len(), 1);
/// ```
pub struct Diff {
    old: String,
    new: String,
    context_lines: usize,
    view: DiffView,
    show_line_numbers: bool,
    min_line_number_digits: usize,
    gutter_padding: usize,
    hunks: Vec<DiffHunk>,
    rows: Vec<DiffRow>,
    scroll: u16,
    follow_tail: bool,
    theme: DiffTheme,
}

impl std::fmt::Debug for Diff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diff")
            .field("view", &self.view)
            .field("hunks", &self.hunks.len())
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl Diff {
    /// Create a diff with the default three lines of context.
    pub fn new(old: impl Into<String>, new: impl Into<String>) -> Self {
        let old = old.into();
        let new = new.into();
        let context_lines = 3;
        let hunks = build_hunks(&old, &new, context_lines);
        let rows = unified_rows(&hunks);
        Self {
            old,
            new,
            context_lines,
            view: DiffView::Unified,
            show_line_numbers: true,
            min_line_number_digits: 1,
            gutter_padding: 1,
            hunks,
            rows,
            scroll: 0,
            follow_tail: false,
            theme: DiffTheme::default(),
        }
    }

    /// Read two files and create a diff. IO errors are returned unchanged.
    pub fn from_paths(
        old_path: impl AsRef<std::path::Path>,
        new_path: impl AsRef<std::path::Path>,
    ) -> std::io::Result<Self> {
        let old = std::fs::read_to_string(old_path)?;
        let new = std::fs::read_to_string(new_path)?;
        Ok(Self::new(old, new))
    }

    pub fn with_view(mut self, view: DiffView) -> Self {
        self.set_view(view);
        self
    }

    pub fn with_context(mut self, context_lines: usize) -> Self {
        self.set_context(context_lines);
        self
    }

    pub fn with_line_numbers(mut self, show: bool) -> Self {
        self.show_line_numbers = show;
        self
    }

    pub fn with_min_line_number_digits(mut self, digits: usize) -> Self {
        self.min_line_number_digits = digits.max(1);
        self
    }

    pub fn with_gutter_padding(mut self, padding: usize) -> Self {
        self.gutter_padding = padding;
        self
    }

    pub fn with_theme(mut self, theme: DiffTheme) -> Self {
        self.theme = theme;
        self
    }

    pub fn old(&self) -> &str {
        &self.old
    }

    pub fn new_text(&self) -> &str {
        &self.new
    }

    pub fn view(&self) -> DiffView {
        self.view
    }

    pub fn set_view(&mut self, view: DiffView) {
        self.view = view;
        self.rebuild_rows();
    }

    pub fn context_lines(&self) -> usize {
        self.context_lines
    }

    pub fn set_context(&mut self, context_lines: usize) {
        self.context_lines = context_lines;
        self.hunks = build_hunks(&self.old, &self.new, context_lines);
        self.rebuild_rows();
    }

    pub fn hunks(&self) -> &[DiffHunk] {
        &self.hunks
    }

    /// Rows for the current view, including hunk headers.
    pub fn rows(&self) -> &[DiffRow] {
        &self.rows
    }

    pub fn set_line_numbers(&mut self, show: bool) {
        self.show_line_numbers = show;
    }

    pub const fn line_numbers(&self) -> bool {
        self.show_line_numbers
    }

    pub fn set_min_line_number_digits(&mut self, digits: usize) {
        self.min_line_number_digits = digits.max(1);
    }

    pub fn set_gutter_padding(&mut self, padding: usize) {
        self.gutter_padding = padding;
    }

    pub fn set_theme(&mut self, theme: DiffTheme) {
        self.theme = theme;
    }

    pub const fn theme(&self) -> &DiffTheme {
        &self.theme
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

    pub fn content_height(&self) -> u16 {
        self.rows.len().min(u16::MAX as usize) as u16
    }

    fn rebuild_rows(&mut self) {
        self.rows = match self.view {
            DiffView::Unified => unified_rows(&self.hunks),
            DiffView::Split => split_rows(&self.hunks),
        };
    }

    fn digits(&self) -> usize {
        let max_line = self
            .hunks
            .iter()
            .flat_map(|hunk| hunk.lines.iter())
            .flat_map(|line| [line.old_lineno, line.new_lineno])
            .flatten()
            .max()
            .unwrap_or(1);
        let mut digits = 1;
        let mut value = max_line.max(1);
        while value >= 10 {
            value /= 10;
            digits += 1;
        }
        digits.max(self.min_line_number_digits)
    }

    fn render_with(&self, area: Rect, buf: &mut Buffer, scroll: u16, follow_tail: bool) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ");
                    cell.set_style(self.theme.background.patch(self.theme.text));
                }
            }
        }

        let height = area.height as usize;
        let max_scroll = self.rows.len().saturating_sub(height);
        let offset = if follow_tail {
            max_scroll
        } else {
            (scroll as usize).min(max_scroll)
        };
        let digits = self.digits();

        for (index, row) in self.rows.iter().enumerate().skip(offset).take(height) {
            let y = area.y + (index - offset) as u16;
            match row {
                DiffRow::HunkHeader(header) => {
                    self.fill_row(buf, area, y, self.theme.hunk_header);
                    set_clipped(buf, area.x, y, area.right(), header, self.theme.hunk_header);
                }
                DiffRow::Unified(line) => self.render_unified_line(buf, area, y, line, digits),
                DiffRow::Split { left, right } => {
                    self.render_split_line(buf, area, y, left.as_ref(), right.as_ref(), digits)
                }
            }
        }
    }

    fn fill_row(&self, buf: &mut Buffer, area: Rect, y: u16, style: Style) {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(" ");
                cell.set_style(style);
            }
        }
    }

    fn line_style(&self, kind: DiffLineKind) -> Style {
        match kind {
            DiffLineKind::Context => self.theme.background.patch(self.theme.context),
            DiffLineKind::Addition => self.theme.background.patch(self.theme.addition),
            DiffLineKind::Deletion => self.theme.background.patch(self.theme.deletion),
        }
    }

    fn render_unified_line(
        &self,
        buf: &mut Buffer,
        area: Rect,
        y: u16,
        line: &DiffLine,
        digits: usize,
    ) {
        let style = self.line_style(line.kind);
        self.fill_row(buf, area, y, style);
        let gutter = self.unified_gutter(line, digits);
        let gutter_width = gutter.chars().count() as u16;
        set_clipped(
            buf,
            area.x,
            y,
            area.right(),
            &gutter,
            style.patch(self.theme.line_number),
        );
        set_clipped(
            buf,
            area.x.saturating_add(gutter_width),
            y,
            area.right(),
            &line.content,
            style,
        );
    }

    fn unified_gutter(&self, line: &DiffLine, digits: usize) -> String {
        let sign = line.kind.sign();
        if !self.show_line_numbers {
            return format!("{sign} ");
        }
        let old = format_lineno(line.old_lineno, digits);
        let new = format_lineno(line.new_lineno, digits);
        let padding = " ".repeat(self.gutter_padding);
        format!("{old}{padding}{new}{padding}{sign} ")
    }

    fn render_split_line(
        &self,
        buf: &mut Buffer,
        area: Rect,
        y: u16,
        left: Option<&DiffLine>,
        right: Option<&DiffLine>,
        digits: usize,
    ) {
        let available = area.width.saturating_sub(1);
        let left_width = available / 2;
        let right_width = available.saturating_sub(left_width);
        let divider_x = area.x.saturating_add(left_width);
        let right_x = divider_x.saturating_add(1);

        self.fill_row(buf, area, y, self.theme.background.patch(self.theme.text));
        self.render_split_side(buf, area.x, y, left_width, left, digits);
        set_clipped(
            buf,
            divider_x,
            y,
            area.right(),
            "│",
            self.theme.background.patch(self.theme.gutter),
        );
        self.render_split_side(buf, right_x, y, right_width, right, digits);
    }

    fn render_split_side(
        &self,
        buf: &mut Buffer,
        x: u16,
        y: u16,
        width: u16,
        line: Option<&DiffLine>,
        digits: usize,
    ) {
        let right = x.saturating_add(width);
        let Some(line) = line else {
            return;
        };
        let style = self.line_style(line.kind);
        for column in x..right {
            if let Some(cell) = buf.cell_mut((column, y)) {
                cell.set_symbol(" ");
                cell.set_style(style);
            }
        }
        let number = match line.kind {
            DiffLineKind::Deletion => line.old_lineno,
            DiffLineKind::Addition => line.new_lineno,
            DiffLineKind::Context => line.old_lineno,
        };
        let gutter = if self.show_line_numbers {
            let padding = " ".repeat(self.gutter_padding);
            format!(
                "{}{padding}{} ",
                format_lineno(number, digits),
                line.kind.sign()
            )
        } else {
            format!("{} ", line.kind.sign())
        };
        let gutter_width = gutter.chars().count() as u16;
        set_clipped(
            buf,
            x,
            y,
            right,
            &gutter,
            style.patch(self.theme.line_number),
        );
        set_clipped(
            buf,
            x.saturating_add(gutter_width),
            y,
            right,
            &line.content,
            style,
        );
    }
}

impl Widget for &Diff {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_with(area, buf, self.scroll, self.follow_tail);
    }
}

impl StatefulWidget for &Diff {
    type State = DiffState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut DiffState) {
        self.render_with(area, buf, state.scroll, state.follow_tail);
        let max_scroll = self.rows.len().saturating_sub(area.height as usize);
        if state.follow_tail {
            state.scroll = max_scroll.min(u16::MAX as usize) as u16;
        } else {
            state.scroll = (state.scroll as usize).min(max_scroll) as u16;
        }
    }
}

fn format_lineno(lineno: Option<usize>, digits: usize) -> String {
    match lineno {
        Some(lineno) => format!("{lineno:>digits$}"),
        None => " ".repeat(digits),
    }
}

fn set_clipped(buf: &mut Buffer, x: u16, y: u16, right: u16, text: &str, style: Style) {
    if x >= right {
        return;
    }
    let width = right.saturating_sub(x) as usize;
    buf.set_stringn(x, y, text, width, style);
}

fn line_content(line: &str) -> String {
    line.trim_end_matches(['\n', '\r']).to_string()
}

fn build_hunks(old: &str, new: &str, context_lines: usize) -> Vec<DiffHunk> {
    let diff = TextDiff::from_lines(old, new);
    let mut hunks = Vec::new();

    for group in diff.grouped_ops(context_lines) {
        if group.is_empty() {
            continue;
        }
        let old_start_index = group
            .iter()
            .map(|op| op.old_range().start)
            .min()
            .unwrap_or(0);
        let old_end_index = group
            .iter()
            .map(|op| op.old_range().end)
            .max()
            .unwrap_or(old_start_index);
        let new_start_index = group
            .iter()
            .map(|op| op.new_range().start)
            .min()
            .unwrap_or(0);
        let new_end_index = group
            .iter()
            .map(|op| op.new_range().end)
            .max()
            .unwrap_or(new_start_index);
        let old_count = old_end_index.saturating_sub(old_start_index);
        let new_count = new_end_index.saturating_sub(new_start_index);

        let mut lines = Vec::new();
        for op in &group {
            match *op {
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    for offset in 0..len {
                        let old_lineno = old_index + offset + 1;
                        let new_lineno = new_index + offset + 1;
                        lines.push(DiffLine {
                            kind: DiffLineKind::Context,
                            old_lineno: Some(old_lineno),
                            new_lineno: Some(new_lineno),
                            content: line_content(diff.old_slice(old_index + offset).unwrap_or("")),
                        });
                    }
                }
                DiffOp::Delete {
                    old_index, old_len, ..
                } => {
                    for offset in 0..old_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Deletion,
                            old_lineno: Some(old_index + offset + 1),
                            new_lineno: None,
                            content: line_content(diff.old_slice(old_index + offset).unwrap_or("")),
                        });
                    }
                }
                DiffOp::Insert {
                    new_index, new_len, ..
                } => {
                    for offset in 0..new_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Addition,
                            old_lineno: None,
                            new_lineno: Some(new_index + offset + 1),
                            content: line_content(diff.new_slice(new_index + offset).unwrap_or("")),
                        });
                    }
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    for offset in 0..old_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Deletion,
                            old_lineno: Some(old_index + offset + 1),
                            new_lineno: None,
                            content: line_content(diff.old_slice(old_index + offset).unwrap_or("")),
                        });
                    }
                    for offset in 0..new_len {
                        lines.push(DiffLine {
                            kind: DiffLineKind::Addition,
                            old_lineno: None,
                            new_lineno: Some(new_index + offset + 1),
                            content: line_content(diff.new_slice(new_index + offset).unwrap_or("")),
                        });
                    }
                }
            }
        }

        hunks.push(DiffHunk {
            old_start: display_start(old_start_index, old_count),
            old_count,
            new_start: display_start(new_start_index, new_count),
            new_count,
            lines,
        });
    }

    hunks
}

fn display_start(index: usize, count: usize) -> usize {
    if count == 0 { index } else { index + 1 }
}

fn unified_rows(hunks: &[DiffHunk]) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    for hunk in hunks {
        rows.push(DiffRow::HunkHeader(hunk.header()));
        rows.extend(hunk.lines.iter().cloned().map(DiffRow::Unified));
    }
    rows
}

fn split_rows(hunks: &[DiffHunk]) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    for hunk in hunks {
        rows.push(DiffRow::HunkHeader(hunk.header()));
        let mut index = 0;
        while index < hunk.lines.len() {
            let line = &hunk.lines[index];
            if line.kind == DiffLineKind::Context {
                rows.push(DiffRow::Split {
                    left: Some(line.clone()),
                    right: Some(line.clone()),
                });
                index += 1;
                continue;
            }

            let mut deletions = Vec::new();
            let mut additions = Vec::new();
            while index < hunk.lines.len() && hunk.lines[index].kind == DiffLineKind::Deletion {
                deletions.push(hunk.lines[index].clone());
                index += 1;
            }
            while index < hunk.lines.len() && hunk.lines[index].kind == DiffLineKind::Addition {
                additions.push(hunk.lines[index].clone());
                index += 1;
            }
            for pair in 0..deletions.len().max(additions.len()) {
                rows.push(DiffRow::Split {
                    left: deletions.get(pair).cloned(),
                    right: additions.get(pair).cloned(),
                });
            }
        }
    }
    rows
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

    fn render(diff: &Diff, width: u16, height: u16) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        Widget::render(diff, area, &mut buffer);
        buffer_text(&buffer)
    }

    #[test]
    fn unified_hunks_have_headers_and_line_numbers() {
        let diff = Diff::new("a\nb\nc\n", "a\nB\nc\n");
        assert_eq!(diff.hunks().len(), 1);
        let hunk = &diff.hunks()[0];
        assert_eq!(hunk.header(), "@@ -1,3 +1,3 @@");
        assert_eq!(hunk.lines.len(), 4);
        assert_eq!(hunk.lines[1].kind, DiffLineKind::Deletion);
        assert_eq!(hunk.lines[1].old_lineno, Some(2));
        assert_eq!(hunk.lines[1].new_lineno, None);
        assert_eq!(hunk.lines[2].kind, DiffLineKind::Addition);
        assert_eq!(hunk.lines[2].new_lineno, Some(2));
    }

    #[test]
    fn unified_rows_include_header() {
        let diff = Diff::new("a\n", "b\n");
        let rows = diff.rows();
        assert!(matches!(rows.first(), Some(DiffRow::HunkHeader(_))));
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn insertion_at_start_uses_zero_start() {
        let diff = Diff::new("a\n", "x\na\n").with_context(0);
        let hunk = &diff.hunks()[0];
        assert_eq!(hunk.header(), "@@ -0,0 +1,1 @@");
    }

    #[test]
    fn insertion_in_middle_has_empty_old_range() {
        let diff = Diff::new("a\nb\n", "a\nx\nb\n");
        let hunk = &diff.hunks()[0];
        assert_eq!(hunk.new_count, 3);
        assert!(
            hunk.lines
                .iter()
                .any(|line| line.kind == DiffLineKind::Addition)
        );
    }

    #[test]
    fn split_view_pairs_deletions_and_additions() {
        let diff = Diff::new("a\nb\nc\n", "a\nB\nC\n").with_view(DiffView::Split);
        let split_rows: Vec<&DiffRow> = diff
            .rows()
            .iter()
            .filter(|row| matches!(row, DiffRow::Split { .. }))
            .collect();
        assert_eq!(split_rows.len(), 3);
        let second = split_rows.get(1);
        assert!(matches!(
            second,
            Some(DiffRow::Split {
                left: Some(DiffLine { content, .. }),
                right: Some(DiffLine { content: right, .. }),
            }) if content == "b" && right == "B"
        ));
    }

    #[test]
    fn split_view_has_blank_sides_for_additions() {
        let diff = Diff::new("a\n", "a\nnew\n").with_view(DiffView::Split);
        let last = diff.rows().last();
        assert!(matches!(
            last,
            Some(DiffRow::Split {
                left: None,
                right: Some(DiffLine { content, .. }),
            }) if content == "new"
        ));
    }

    #[test]
    fn context_lines_control_hunk_size() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n";
        let new = "1\n2\n3\n4\nFIVE\n6\n7\n8\n";
        let wide = Diff::new(old, new);
        assert_eq!(wide.hunks()[0].lines.len(), 8);
        let narrow = Diff::new(old, new).with_context(1);
        assert_eq!(narrow.hunks()[0].lines.len(), 4);
    }

    #[test]
    fn renders_unified_with_gutter() {
        let diff = Diff::new("a\nb\n", "a\nc\n");
        let text = render(&diff, 30, 4);
        assert!(text.contains("@@ -1,2 +1,2 @@"));
        assert!(text.contains("1 1   a"), "got {text:?}");
        assert!(text.contains("2   - b"), "got {text:?}");
        assert!(text.contains("  2 + c"), "got {text:?}");
    }

    #[test]
    fn renders_without_line_numbers() {
        let diff = Diff::new("a\n", "b\n").with_line_numbers(false);
        let text = render(&diff, 30, 3);
        assert!(text.contains("- a"));
        assert!(text.contains("+ b"));
    }

    #[test]
    fn addition_and_deletion_rows_use_theme_colours() {
        let theme = DiffTheme::default();
        let diff = Diff::new("a\n", "b\n").with_line_numbers(false);
        let area = Rect::new(0, 0, 20, 3);
        let mut buffer = Buffer::empty(area);
        Widget::render(&diff, area, &mut buffer);
        let deletion = buffer.cell((0, 1)).map(|cell| cell.style().bg);
        let addition = buffer.cell((0, 2)).map(|cell| cell.style().bg);
        assert_eq!(deletion, Some(theme.deletion.bg));
        assert_eq!(addition, Some(theme.addition.bg));
    }

    #[test]
    fn min_digits_and_padding_widen_the_gutter() {
        let diff = Diff::new("a\n", "b\n")
            .with_min_line_number_digits(4)
            .with_gutter_padding(2);
        let text = render(&diff, 40, 3);
        assert!(text.contains("   1      "), "got {text:?}");
    }

    #[test]
    fn split_view_renders_divider() {
        let diff = Diff::new("a\n", "b\n").with_view(DiffView::Split);
        let text = render(&diff, 40, 3);
        assert!(text.contains('│'));
        assert!(text.contains('a'));
        assert!(text.contains('b'));
    }

    #[test]
    fn scrolling_shows_later_rows() {
        let old = (0..20).map(|n| format!("line {n}\n")).collect::<String>();
        let new = (0..20)
            .map(|n| format!("changed {n}\n"))
            .collect::<String>();
        let mut diff = Diff::new(old, new);
        diff.scroll_down(5);
        let text = render(&diff, 40, 4);
        assert!(!text.contains("line 0"), "got {text:?}");
        assert!(text.contains("line 4"), "got {text:?}");
    }

    #[test]
    fn diff_state_clamps_scroll() {
        let diff = Diff::new("a\nb\nc\n", "a\nB\nc\n");
        let mut state = DiffState::new();
        state.scroll_down(100);
        let area = Rect::new(0, 0, 30, 2);
        let mut buffer = Buffer::empty(area);
        StatefulWidget::render(&diff, area, &mut buffer, &mut state);
        assert_eq!(state.scroll, diff.content_height().saturating_sub(2));
    }

    #[test]
    fn identical_inputs_produce_no_rows() {
        let diff = Diff::new("same\n", "same\n");
        assert!(diff.hunks().is_empty());
        assert!(diff.rows().is_empty());
        assert_eq!(render(&diff, 10, 2), "          \n          \n");
    }
}
