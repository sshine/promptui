use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Widget};
use unicode_width::UnicodeWidthStr;

use crate::input::{ClickKind, Input, MouseButton, MouseEvent};
use crate::theme::Theme;

/// Default number of item rows a popup shows before it scrolls.
pub const DEFAULT_POPUP_MAX_ROWS: usize = 8;

/// A row in a [`Popup`].
///
/// Implement this for domain types (commands, models, sessions) so they can be
/// handed to [`Popup::new`] directly. A popup renders the label on the left and
/// the optional summary in a muted style on the same row.
pub trait PopupItem {
    /// The primary text, rendered first on the row.
    fn label(&self) -> &str;

    /// Secondary text shown after the label. Defaults to empty.
    fn summary(&self) -> &str {
        ""
    }
}

/// A ready-made [`PopupItem`] for callers that do not need a domain type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PopupEntry {
    /// Primary text.
    pub label: String,
    /// Secondary text shown after the label.
    pub summary: String,
}

impl PopupEntry {
    /// Creates an entry with no summary.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            summary: String::new(),
        }
    }

    /// Sets the secondary text.
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }
}

impl PopupItem for PopupEntry {
    fn label(&self) -> &str {
        &self.label
    }

    fn summary(&self) -> &str {
        &self.summary
    }
}

/// Where a popup is drawn relative to its anchor rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopupPlacement {
    /// Directly above the anchor, growing upward. This is the default because
    /// most prompt inputs sit at the bottom of the screen.
    #[default]
    Above,
    /// Directly below the anchor, growing downward.
    Below,
}

/// What a popup consumed from an input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupAction {
    /// The popup accepted the visible item at this index (0-based).
    Accept(usize),
    /// The popup dismissed itself (Esc).
    Dismiss,
    /// The event was consumed but produced no action, or the popup is closed.
    None,
}

/// A filter that also ranks matches.
///
/// The returned score orders visible items: lower scores first. Matching items
/// with the same score keep their original order. `None` hides the item.
type RankedFilter<T> = Box<dyn Fn(&T, &str) -> Option<u32>>;

/// A filtered, scrollable selection list rendered as an overlay.
///
/// A `Popup` is presentation and selection state only: it has no focus of its
/// own, and opening or closing it never touches a [`TextField`](super::text_field::TextField)
/// or any other widget. It owns its items, a query, the visible subset, the
/// selected index, and a scroll offset. The query is matched by a closure so
/// the same widget serves command palettes, model pickers, session switchers,
/// and so on.
///
/// Selection is an index into the *visible* list and is clamped whenever the
/// query or the item set changes, so a disappearing item can never leave the
/// selection dangling. Navigation moves the selection without wrapping, and
/// the scroll offset follows the selection.
///
/// Rendering uses Ratatui [`Line`]s, which are display-width aware, and is a
/// no-op while the popup is closed. The rendered rectangle is returned so the
/// caller can route mouse clicks with [`Popup::handle_mouse`].
///
/// # Example
///
/// ```
/// use promptui_core::input::Input;
/// use promptui_core::theme::Theme;
/// use promptui_core::widgets::popup::{Popup, PopupAction, PopupEntry};
///
/// let mut popup = Popup::new(
///     Theme::default(),
///     vec![
///         PopupEntry::new("model").with_summary("Choose a model"),
///         PopupEntry::new("session").with_summary("Switch session"),
///     ],
/// );
/// popup.open();
/// assert_eq!(popup.visible_len(), 2);
/// assert_eq!(popup.handle_input(Input::Down), PopupAction::None);
/// assert_eq!(popup.selected_index(), 1);
/// popup.set_query("mod");
/// assert_eq!(popup.visible_len(), 1);
/// assert_eq!(popup.selected_index(), 0);
/// ```
pub struct Popup<T> {
    theme: Theme,
    items: Vec<T>,
    query: String,
    /// Indices into `items`, in display order.
    visible: Vec<usize>,
    selected: usize,
    scroll_offset: usize,
    max_rows: usize,
    placement: PopupPlacement,
    border: bool,
    title: Option<String>,
    label_prefix: String,
    label_width: Option<usize>,
    label_style: Style,
    summary_style: Style,
    selected_bg: Color,
    current: Option<usize>,
    current_marker: String,
    current_marker_style: Style,
    filter: RankedFilter<T>,
    open: bool,
}

impl<T: PopupItem + 'static> Popup<T> {
    /// Creates a closed popup over `items`.
    ///
    /// The default filter matches the query case-insensitively against the
    /// label (prefix first, then substring) and then the summary. Call
    /// [`Popup::set_filter`] or [`Popup::set_ranked_filter`] to replace it.
    pub fn new(theme: Theme, items: Vec<T>) -> Self {
        let mut popup = Self {
            theme,
            items,
            query: String::new(),
            visible: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            max_rows: DEFAULT_POPUP_MAX_ROWS,
            placement: PopupPlacement::default(),
            border: false,
            title: None,
            label_prefix: String::new(),
            label_width: None,
            label_style: Style::default().fg(theme.text),
            summary_style: Style::default().fg(theme.text_muted),
            selected_bg: theme.border,
            current: None,
            current_marker: "\u{25CF}".to_string(), // ●
            current_marker_style: Style::default().fg(theme.success),
            filter: Box::new(default_filter),
            open: false,
        };
        popup.rebuild_visible();
        popup
    }
}

impl<T: PopupItem + 'static> Popup<T> {
    /// Replaces every item and rebuilds the visible list, clamping the
    /// selection when the selected item disappears.
    pub fn set_items(&mut self, items: Vec<T>) {
        self.items = items;
        self.rebuild_visible();
    }

    /// Replaces the ranking filter with a simple yes/no predicate.
    ///
    /// Matching items keep their original order. For ranked matches use
    /// [`Popup::set_ranked_filter`].
    pub fn set_filter(&mut self, filter: impl Fn(&T, &str) -> bool + 'static) {
        self.filter = Box::new(move |item, query| filter(item, query).then_some(0));
        self.rebuild_visible();
    }

    /// Replaces the ranking filter with one that returns a score.
    ///
    /// Lower scores sort first; equal scores keep item order. Returning `None`
    /// hides the item. The query is passed exactly as set by
    /// [`Popup::set_query`], so the closure decides on case folding.
    pub fn set_ranked_filter(&mut self, filter: impl Fn(&T, &str) -> Option<u32> + 'static) {
        self.filter = Box::new(filter);
        self.rebuild_visible();
    }

    /// The current query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Sets the query and rebuilds the visible list.
    ///
    /// The selected index is clamped to the new visible list; it is not reset.
    /// Use [`Popup::select_first`] explicitly when a new query should start at
    /// the top (as a command palette usually does).
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.rebuild_visible();
    }

    /// Every item, including items hidden by the query.
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// The number of visible items.
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    /// Whether the query hides every item.
    pub fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }

    /// Iterates over visible items in display order.
    pub fn visible_items(&self) -> impl Iterator<Item = &T> + '_ {
        self.visible
            .iter()
            .filter_map(|&index| self.items.get(index))
    }

    /// Returns the visible item at `visible_index`.
    pub fn visible_item(&self, visible_index: usize) -> Option<&T> {
        self.visible
            .get(visible_index)
            .and_then(|&index| self.items.get(index))
    }

    /// The visible index of the selected item.
    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// Selects a visible index. Out-of-range values are clamped.
    pub fn set_selected(&mut self, visible_index: usize) {
        if self.visible.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = visible_index.min(self.visible.len() - 1);
        self.ensure_selected_visible(self.max_rows.max(1));
    }

    /// Selects the first visible item.
    pub fn select_first(&mut self) {
        self.set_selected(0);
    }

    /// Selects the last visible item.
    pub fn select_last(&mut self) {
        if !self.visible.is_empty() {
            self.set_selected(self.visible.len() - 1);
        }
    }

    /// The selected item, if the visible list is not empty.
    pub fn selected_item(&self) -> Option<&T> {
        self.visible_item(self.selected)
    }

    /// The item index marked as current, if any.
    ///
    /// This is independent of selection and is useful for a picker that shows
    /// which value is currently active (for example the current `/model`).
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// Marks an item index as current, or clears the marker with `None`.
    ///
    /// The marker is drawn right-aligned on that item's row. Marking an index
    /// that no longer exists simply draws nothing.
    pub fn set_current(&mut self, item_index: Option<usize>) {
        self.current = item_index;
    }

    /// The text drawn for the current item. Defaults to a filled circle.
    pub fn current_marker(&self) -> &str {
        &self.current_marker
    }

    /// Sets the text drawn for the current item.
    pub fn set_current_marker(&mut self, marker: impl Into<String>) {
        self.current_marker = marker.into();
    }

    /// Sets the style of the current marker. The background is supplied at
    /// render time.
    pub fn set_current_marker_style(&mut self, style: Style) {
        self.current_marker_style = style;
    }

    /// The current internal scroll offset, in item rows.
    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// The maximum number of item rows shown before scrolling.
    pub fn max_rows(&self) -> usize {
        self.max_rows
    }

    /// Sets the maximum number of item rows. Values below 1 are raised to 1.
    pub fn set_max_rows(&mut self, max_rows: usize) {
        self.max_rows = max_rows.max(1);
        self.ensure_selected_visible(self.max_rows);
    }

    /// Builder form of [`Popup::set_max_rows`].
    pub fn with_max_rows(mut self, max_rows: usize) -> Self {
        self.set_max_rows(max_rows);
        self
    }

    /// Where the popup is placed relative to its anchor.
    pub fn placement(&self) -> PopupPlacement {
        self.placement
    }

    /// Sets the placement relative to the anchor rectangle.
    pub fn set_placement(&mut self, placement: PopupPlacement) {
        self.placement = placement;
    }

    /// Builder form of [`Popup::set_placement`].
    pub fn with_placement(mut self, placement: PopupPlacement) -> Self {
        self.set_placement(placement);
        self
    }

    /// Whether a border is drawn around the popup.
    pub fn has_border(&self) -> bool {
        self.border
    }

    /// Enables or disables the border.
    pub fn set_border(&mut self, border: bool) {
        self.border = border;
    }

    /// Builder form of [`Popup::set_border`].
    pub fn with_border(mut self, border: bool) -> Self {
        self.set_border(border);
        self
    }

    /// The optional title, drawn in the top border when the border is enabled.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Sets a title. Titles are only visible together with a border.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }

    /// Builder form of [`Popup::set_title`].
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.set_title(title);
        self
    }

    /// Prefixes every label, e.g. `/` for a command popup.
    pub fn label_prefix(&self) -> &str {
        &self.label_prefix
    }

    /// Sets a prefix rendered before every label.
    pub fn set_label_prefix(&mut self, prefix: impl Into<String>) {
        self.label_prefix = prefix.into();
    }

    /// Builder form of [`Popup::set_label_prefix`].
    pub fn with_label_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.set_label_prefix(prefix);
        self
    }

    /// The minimum display width reserved for labels before summaries.
    pub fn label_width(&self) -> Option<usize> {
        self.label_width
    }

    /// Pads labels to a common display width before the summary, when set.
    pub fn set_label_width(&mut self, width: Option<usize>) {
        self.label_width = width;
    }

    /// Sets the label style. The background is supplied at render time.
    pub fn set_label_style(&mut self, style: Style) {
        self.label_style = style;
    }

    /// Sets the summary style. The background is supplied at render time.
    pub fn set_summary_style(&mut self, style: Style) {
        self.summary_style = style;
    }

    /// Sets the background color of the selected row.
    pub fn set_selected_bg(&mut self, color: Color) {
        self.selected_bg = color;
    }

    /// Opens the popup. Rendering starts on the next frame.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Closes the popup. Does not touch the selection or any other widget.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Whether the popup is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The number of item rows that fit within [`Popup::max_rows`].
    pub fn visible_rows(&self) -> usize {
        self.visible.len().min(self.max_rows.max(1))
    }

    /// The preferred total height, including border rows.
    ///
    /// Returns 0 when there is nothing visible.
    pub fn desired_height(&self) -> u16 {
        let rows = self.visible_rows();
        if rows == 0 {
            return 0;
        }
        let rows = rows + usize::from(self.border) * 2;
        rows.min(usize::from(u16::MAX)) as u16
    }

    /// Computes the rectangle the popup will occupy next to `anchor`.
    ///
    /// `bounds` is the region the popup may not leave, typically the whole
    /// frame. The popup takes the anchor's width (clipped to `bounds`) and its
    /// [`Popup::desired_height`] (clipped to the space above or below the
    /// anchor). It also commits a scroll offset that keeps the selection
    /// visible in the available item rows. Returns `None` when nothing fits.
    ///
    /// This may be called before [`Popup::render`] to reserve space.
    pub fn area(&mut self, anchor: Rect, bounds: Rect) -> Option<Rect> {
        let rows = self.visible_rows();
        if rows == 0 || anchor.width == 0 || bounds.width == 0 || bounds.height == 0 {
            return None;
        }

        let width = anchor.width.min(bounds.width);
        let border_rows = u16::from(self.border) * 2;
        let desired = self.desired_height();
        let available = match self.placement {
            PopupPlacement::Above => anchor.y.saturating_sub(bounds.y),
            PopupPlacement::Below => bounds.bottom().saturating_sub(anchor.bottom()),
        };
        let height = desired.min(available);
        if height == 0 || (self.border && height <= border_rows) {
            return None;
        }

        let mut y = match self.placement {
            PopupPlacement::Above => anchor.y.saturating_sub(height),
            PopupPlacement::Below => anchor.bottom(),
        };
        y = y.min(bounds.bottom().saturating_sub(height)).max(bounds.y);

        let mut x = anchor.x.min(bounds.right().saturating_sub(width));
        x = x.max(bounds.x);

        let area = Rect::new(x, y, width, height);
        let content_rows = usize::from(height.saturating_sub(border_rows));
        self.ensure_selected_visible(content_rows);
        Some(area)
    }

    /// Renders the popup above or below `anchor` and returns its rectangle.
    ///
    /// Nothing is drawn (and `None` is returned) while the popup is closed or
    /// when no rows fit.
    pub fn render(&mut self, anchor: Rect, bounds: Rect, buf: &mut Buffer) -> Option<Rect> {
        if !self.open {
            return None;
        }
        let area = self.area(anchor, bounds)?;

        let bg_style = Style::default().bg(self.theme.element_bg);
        fill_rect(buf, area, bg_style);

        let inner = if self.border {
            let border_style = Style::default()
                .fg(self.theme.border)
                .bg(self.theme.element_bg);
            let mut block = Block::default()
                .borders(Borders::ALL)
                .border_style(border_style)
                .style(bg_style);
            if let Some(title) = &self.title {
                block = block.title(title.as_str()).title_style(
                    Style::default()
                        .fg(self.theme.text_muted)
                        .bg(self.theme.element_bg),
                );
            }
            block.render(area, buf);
            Rect::new(
                area.x.saturating_add(1),
                area.y.saturating_add(1),
                area.width.saturating_sub(2),
                area.height.saturating_sub(2),
            )
        } else {
            area
        };

        let content_rows = usize::from(inner.height);
        for row in 0..content_rows {
            let visible_index = self.scroll_offset + row;
            let Some(&item_index) = self.visible.get(visible_index) else {
                break;
            };
            let Some(item) = self.items.get(item_index) else {
                continue;
            };
            let row_area = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
            self.render_row(
                buf,
                row_area,
                item,
                visible_index == self.selected,
                self.current == Some(item_index),
            );
        }

        Some(area)
    }

    /// Handles a mouse click inside an area returned by [`Popup::render`].
    ///
    /// Only a left single-click selects a row and returns
    /// [`PopupAction::Accept`]. Clicks outside the item rows return
    /// [`PopupAction::None`].
    pub fn handle_mouse(&mut self, event: MouseEvent, area: Rect) -> PopupAction {
        if !self.open || event.button != MouseButton::Left || event.kind != ClickKind::Single {
            return PopupAction::None;
        }

        let border = u16::from(self.border);
        let content = Rect::new(
            area.x.saturating_add(border),
            area.y.saturating_add(border),
            area.width.saturating_sub(border.saturating_mul(2)),
            area.height.saturating_sub(border.saturating_mul(2)),
        );
        if event.column < content.x
            || event.column >= content.right()
            || event.row < content.y
            || event.row >= content.bottom()
        {
            return PopupAction::None;
        }

        let visible_index = self.scroll_offset + usize::from(event.row - content.y);
        if visible_index >= self.visible.len() {
            return PopupAction::None;
        }
        self.selected = visible_index;
        self.ensure_selected_visible(usize::from(content.height));
        PopupAction::Accept(visible_index)
    }

    /// Handles navigation and acceptance keys.
    ///
    /// Up/Down move one row, PageUp/PageDown move by [`Popup::max_rows`],
    /// Home/End jump to the ends, Tab and Enter accept the selected visible
    /// index, and Esc closes the popup. Everything else (including text input)
    /// is left to the caller. When the popup is closed this returns
    /// [`PopupAction::None`] without consuming anything.
    pub fn handle_input(&mut self, input: Input) -> PopupAction {
        if !self.open {
            return PopupAction::None;
        }
        match input {
            Input::Up => {
                self.move_selection(-1);
                PopupAction::None
            }
            Input::Down => {
                self.move_selection(1);
                PopupAction::None
            }
            Input::PageUp => {
                let page = self.max_rows.max(1) as isize;
                self.move_selection(-page);
                PopupAction::None
            }
            Input::PageDown => {
                let page = self.max_rows.max(1) as isize;
                self.move_selection(page);
                PopupAction::None
            }
            Input::Home => {
                self.select_first();
                PopupAction::None
            }
            Input::End => {
                self.select_last();
                PopupAction::None
            }
            Input::Tab | Input::Enter => {
                if self.visible.is_empty() {
                    PopupAction::None
                } else {
                    PopupAction::Accept(self.selected)
                }
            }
            Input::Esc => {
                self.close();
                PopupAction::Dismiss
            }
            _ => PopupAction::None,
        }
    }

    fn rebuild_visible(&mut self) {
        let query = self.query.as_str();
        let mut scored: Vec<(usize, u32)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| (self.filter)(item, query).map(|score| (index, score)))
            .collect();
        scored.sort_by_key(|&(_, score)| score);
        self.visible = scored.into_iter().map(|(index, _)| index).collect();
        self.clamp_selection();
    }

    fn clamp_selection(&mut self) {
        if self.visible.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(self.visible.len() - 1);
        self.ensure_selected_visible(self.max_rows.max(1));
    }

    fn move_selection(&mut self, delta: isize) {
        if self.visible.is_empty() {
            return;
        }
        let last = (self.visible.len() - 1) as isize;
        let target = (self.selected as isize)
            .saturating_add(delta)
            .clamp(0, last);
        self.selected = target as usize;
        self.ensure_selected_visible(self.max_rows.max(1));
    }

    fn ensure_selected_visible(&mut self, rows: usize) {
        if rows == 0 || self.visible.is_empty() {
            self.scroll_offset = 0;
            return;
        }
        let rows = rows.min(self.visible.len());
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + rows {
            self.scroll_offset = self.selected + 1 - rows;
        }
        self.scroll_offset = self
            .scroll_offset
            .min(self.visible.len().saturating_sub(rows));
    }

    fn render_row(&self, buf: &mut Buffer, area: Rect, item: &T, selected: bool, current: bool) {
        let bg = if selected {
            self.selected_bg
        } else {
            self.theme.element_bg
        };
        if selected {
            fill_rect(buf, area, Style::default().bg(bg));
        }

        let mut spans = Vec::with_capacity(4);
        let marker_style = Style::default()
            .fg(if selected {
                self.theme.primary
            } else {
                self.theme.border
            })
            .bg(bg);
        spans.push(Span::styled(
            if selected { "\u{203A} " } else { "  " }, // "› "
            marker_style,
        ));

        let label = format!("{}{}", self.label_prefix, item.label());
        let label_display_width = UnicodeWidthStr::width(label.as_str());
        let mut label_style = self.label_style.bg(bg);
        if selected {
            label_style = label_style.add_modifier(Modifier::BOLD);
        }
        spans.push(Span::styled(label, label_style));

        let summary = item.summary();
        if !summary.is_empty() {
            let padding = match self.label_width {
                Some(width) => width.saturating_sub(label_display_width) + 2,
                None => 2,
            };
            spans.push(Span::styled(" ".repeat(padding), Style::default().bg(bg)));
            spans.push(Span::styled(summary.to_string(), self.summary_style.bg(bg)));
        }

        Line::from(spans).render(area, buf);

        if current && !self.current_marker.is_empty() {
            Line::from(Span::styled(
                self.current_marker.clone(),
                self.current_marker_style.bg(bg),
            ))
            .right_aligned()
            .render(area, buf);
        }
    }
}

fn default_filter<T: PopupItem>(item: &T, query: &str) -> Option<u32> {
    if query.is_empty() {
        return Some(0);
    }
    let query = query.to_lowercase();
    let label = item.label().to_lowercase();
    if label.starts_with(&query) {
        Some(0)
    } else if label.contains(&query) {
        Some(1)
    } else if item.summary().to_lowercase().contains(&query) {
        Some(2)
    } else {
        None
    }
}

fn fill_rect(buf: &mut Buffer, area: Rect, style: Style) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_char(' ');
                cell.set_style(style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(labels: &[&str]) -> Vec<PopupEntry> {
        labels.iter().map(|label| PopupEntry::new(*label)).collect()
    }

    fn popup(labels: &[&str]) -> Popup<PopupEntry> {
        let mut popup = Popup::new(Theme::default(), entries(labels));
        popup.open();
        popup
    }

    fn visible_labels(popup: &Popup<PopupEntry>) -> Vec<&str> {
        popup.visible_items().map(PopupItem::label).collect()
    }

    #[test]
    fn default_filter_matches_prefix_then_substring_then_summary() {
        let mut popup = Popup::new(
            Theme::default(),
            vec![
                PopupEntry::new("remote").with_summary("a host"),
                PopupEntry::new("model").with_summary("choose model"),
                PopupEntry::new("prompt").with_summary("the model prompt"),
            ],
        );
        popup.set_query("mo");
        assert_eq!(visible_labels(&popup), vec!["model", "remote", "prompt"]);
    }

    #[test]
    fn query_collapses_visible_items() {
        let mut popup = popup(&["alpha", "beta", "gamma"]);
        assert_eq!(popup.visible_len(), 3);
        popup.set_query("a");
        assert_eq!(visible_labels(&popup), vec!["alpha", "beta", "gamma"]);
        popup.set_query("ga");
        assert_eq!(visible_labels(&popup), vec!["gamma"]);
        popup.set_query("zzz");
        assert!(popup.is_empty());
        assert_eq!(popup.selected_index(), 0);
    }

    #[test]
    fn selection_clamps_when_query_narrows_the_list() {
        let mut popup = popup(&["alpha", "beta", "gamma"]);
        popup.set_selected(2);
        assert_eq!(popup.selected_index(), 2);
        popup.set_query("a");
        assert_eq!(popup.selected_index(), 2);
        popup.set_query("al");
        assert_eq!(visible_labels(&popup), vec!["alpha"]);
        assert_eq!(popup.selected_index(), 0);
    }

    #[test]
    fn selection_clamps_when_items_disappear() {
        let mut popup = popup(&["alpha", "beta", "gamma"]);
        popup.set_selected(2);
        popup.set_items(vec![PopupEntry::new("solo")]);
        assert_eq!(popup.visible_len(), 1);
        assert_eq!(popup.selected_index(), 0);
        popup.set_items(Vec::new());
        assert_eq!(popup.selected_index(), 0);
        assert!(popup.selected_item().is_none());
    }

    #[test]
    fn navigation_clamps_at_both_ends() {
        let mut popup = popup(&["a", "b", "c"]);
        popup.handle_input(Input::Up);
        assert_eq!(popup.selected_index(), 0);
        popup.handle_input(Input::End);
        assert_eq!(popup.selected_index(), 2);
        popup.handle_input(Input::Down);
        assert_eq!(popup.selected_index(), 2);
        popup.handle_input(Input::Home);
        assert_eq!(popup.selected_index(), 0);
    }

    #[test]
    fn page_keys_move_by_max_rows() {
        let mut popup = popup(&["a", "b", "c", "d", "e"]);
        popup.set_max_rows(2);
        popup.handle_input(Input::PageDown);
        assert_eq!(popup.selected_index(), 2);
        popup.handle_input(Input::PageDown);
        assert_eq!(popup.selected_index(), 4);
        popup.handle_input(Input::PageUp);
        assert_eq!(popup.selected_index(), 2);
    }

    #[test]
    fn scroll_offset_follows_selection() {
        let mut popup = popup(&["a", "b", "c", "d", "e", "f"]);
        popup.set_max_rows(2);
        popup.select_last();
        assert_eq!(popup.selected_index(), 5);
        assert_eq!(popup.scroll_offset(), 4);
        popup.select_first();
        assert_eq!(popup.scroll_offset(), 0);
    }

    #[test]
    fn tab_and_enter_accept_selected_index() {
        let mut popup = popup(&["a", "b"]);
        popup.handle_input(Input::Down);
        assert_eq!(popup.handle_input(Input::Tab), PopupAction::Accept(1));
        assert_eq!(popup.handle_input(Input::Enter), PopupAction::Accept(1));
    }

    #[test]
    fn esc_dismisses_and_closes() {
        let mut popup = popup(&["a"]);
        assert_eq!(popup.handle_input(Input::Esc), PopupAction::Dismiss);
        assert!(!popup.is_open());
        assert_eq!(popup.handle_input(Input::Enter), PopupAction::None);
    }

    #[test]
    fn closed_popup_ignores_input() {
        let popup = Popup::new(Theme::default(), entries(&["a"]));
        let mut popup = popup;
        assert_eq!(popup.handle_input(Input::Esc), PopupAction::None);
    }

    #[test]
    fn area_places_below_and_above_the_anchor() {
        let anchor = Rect::new(0, 5, 10, 1);
        let bounds = Rect::new(0, 0, 20, 20);
        let mut popup = popup(&["a", "b"]);

        popup.set_placement(PopupPlacement::Below);
        assert_eq!(popup.area(anchor, bounds), Some(Rect::new(0, 6, 10, 2)));

        popup.set_placement(PopupPlacement::Above);
        assert_eq!(popup.area(anchor, bounds), Some(Rect::new(0, 3, 10, 2)));
    }

    #[test]
    fn area_respects_bounds_and_max_rows() {
        let anchor = Rect::new(2, 4, 10, 1);
        let bounds = Rect::new(0, 0, 20, 7);
        let mut popup = popup(&["a", "b", "c", "d"]);
        popup.set_max_rows(2);
        popup.set_border(true);
        // Above: desired 2 rows + 2 border = 4, available = 4.
        let area = popup.area(anchor, bounds).expect("some area");
        assert_eq!(area, Rect::new(2, 0, 10, 4));
    }

    #[test]
    fn area_returns_none_when_nothing_visible() {
        let mut popup = popup(&["a"]);
        popup.set_query("zzz");
        assert_eq!(
            popup.area(Rect::new(0, 5, 10, 1), Rect::new(0, 0, 20, 20)),
            None
        );
    }

    #[test]
    fn render_is_a_noop_while_closed() {
        let mut popup = Popup::new(Theme::default(), entries(&["a"]));
        let area = Rect::new(0, 0, 20, 10);
        let mut buf = Buffer::empty(area);
        assert_eq!(popup.render(Rect::new(0, 5, 10, 1), area, &mut buf), None);
        assert_eq!(buf[(0, 0)].symbol(), " ");
    }

    #[test]
    fn render_draws_selected_row_with_marker_and_summary() {
        let mut popup = Popup::new(
            Theme::default(),
            vec![
                PopupEntry::new("alpha").with_summary("first"),
                PopupEntry::new("beta").with_summary("second"),
            ],
        );
        popup.open();
        popup.set_placement(PopupPlacement::Below);
        let area = Rect::new(0, 0, 24, 10);
        let mut buf = Buffer::empty(area);
        let rendered = popup
            .render(Rect::new(0, 4, 24, 1), area, &mut buf)
            .expect("popup renders");

        assert_eq!(rendered, Rect::new(0, 5, 24, 2));
        assert_eq!(buf[(0, 5)].symbol(), "\u{203A}");
        assert_eq!(buf[(2, 5)].symbol(), "a");
        assert_eq!(buf[(9, 5)].symbol(), "f");
        assert_eq!(buf[(2, 6)].symbol(), "b");
    }

    #[test]
    fn current_marker_is_independent_of_selection() {
        let mut popup = popup(&["alpha", "beta"]);
        popup.set_current(Some(1));
        popup.set_placement(PopupPlacement::Below);
        let area = Rect::new(0, 0, 24, 10);
        let mut buf = Buffer::empty(area);
        popup
            .render(Rect::new(0, 4, 24, 1), area, &mut buf)
            .expect("popup renders");

        // The first row is selected; the second is marked current at the right.
        assert_eq!(buf[(0, 5)].symbol(), "\u{203A}");
        assert_eq!(buf[(23, 6)].symbol(), "\u{25CF}");
    }

    #[test]
    fn render_handles_wide_labels_by_display_width() {
        let mut popup = Popup::new(Theme::default(), vec![PopupEntry::new("日本語")]);
        popup.open();
        popup.set_placement(PopupPlacement::Below);
        let area = Rect::new(0, 0, 12, 6);
        let mut buf = Buffer::empty(area);
        popup
            .render(Rect::new(0, 2, 12, 1), area, &mut buf)
            .expect("popup renders");

        // Marker is two cells, then each CJK character occupies two cells.
        assert_eq!(buf[(2, 3)].symbol(), "日");
        assert_eq!(buf[(4, 3)].symbol(), "本");
        assert_eq!(buf[(6, 3)].symbol(), "語");
    }

    #[test]
    fn render_with_border_and_title() {
        let mut popup = popup(&["alpha", "beta"]);
        popup.set_border(true);
        popup.set_title("Commands");
        popup.set_placement(PopupPlacement::Below);
        let area = Rect::new(0, 0, 24, 10);
        let mut buf = Buffer::empty(area);
        let rendered = popup
            .render(Rect::new(0, 2, 24, 1), area, &mut buf)
            .expect("popup renders");

        assert_eq!(rendered.height, 4);
        assert_eq!(buf[(0, 3)].symbol(), "\u{250C}");
        assert_eq!(buf[(0, 6)].symbol(), "\u{2514}");
        let title: String = (1..9).map(|x| buf[(x, 3)].symbol()).collect();
        assert_eq!(title, "Commands");
    }

    #[test]
    fn mouse_click_selects_visible_row() {
        let mut popup = popup(&["a", "b", "c"]);
        popup.set_placement(PopupPlacement::Below);
        let area = Rect::new(0, 0, 20, 10);
        let mut buf = Buffer::empty(area);
        let rendered = popup
            .render(Rect::new(0, 2, 20, 1), area, &mut buf)
            .expect("popup renders");

        let event = MouseEvent::new(rendered.x + 3, rendered.y + 1);
        assert_eq!(popup.handle_mouse(event, rendered), PopupAction::Accept(1));
        assert_eq!(popup.selected_index(), 1);

        let outside = MouseEvent::new(rendered.x + 3, rendered.y + 5);
        assert_eq!(popup.handle_mouse(outside, rendered), PopupAction::None);
    }

    #[test]
    fn ranked_filter_orders_matches_and_hides_non_matches() {
        let mut popup = Popup::new(Theme::default(), entries(&["abc", "xabc", "zzz"]));
        popup.set_ranked_filter(|item: &PopupEntry, query: &str| {
            if item.label.starts_with(query) {
                Some(0)
            } else if item.label.contains(query) {
                Some(1)
            } else {
                None
            }
        });
        popup.set_query("abc");
        assert_eq!(visible_labels(&popup), vec!["abc", "xabc"]);
    }

    #[test]
    fn filtering_is_optional() {
        let mut popup = popup(&["alpha", "beta"]);
        popup.set_filter(|_, _| true);
        popup.set_query("zzz");
        assert_eq!(popup.visible_len(), 2);
    }
}
