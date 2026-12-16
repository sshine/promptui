use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;
use unicode_width::UnicodeWidthStr;

use crate::theme::Theme;
use crate::widgets::padding::Padding;

/// Heavy vertical rule that marks the left edge of each tab.
const LEFT_BAR: &str = "\u{2503}"; // ┃
/// Horizontal space between the bar/text and the next tab.
const DEFAULT_PADDING: u16 = 2;
/// Blank columns between adjacent tabs.
const DEFAULT_GAP: u16 = 1;

/// A fat, wrapping tab strip with a left accent bar on each tab.
///
/// Every tab is a card one row taller than its label on both top and bottom
/// (three rows by default), with horizontal padding around the label. The
/// active tab has a bright accent bar and label on the elevated element
/// background; inactive tabs sit on the panel background with a muted bar.
///
/// Tabs wrap onto additional rows when the terminal is too narrow. Use
/// [`height`](Self::height) to reserve the space for the current width before
/// rendering.
#[derive(Debug, Clone)]
pub struct TabBar {
    theme: Theme,
    labels: Vec<String>,
    selected: usize,
    padding: Padding,
    gap: u16,
}

impl TabBar {
    /// Create an empty tab bar with default fat padding (two columns
    /// horizontal, one row vertical) and a one-column gap between tabs.
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            labels: Vec::new(),
            selected: 0,
            padding: Padding::symmetric(DEFAULT_PADDING, 1),
            gap: DEFAULT_GAP,
        }
    }

    /// Create a tab bar with labels and the first tab selected.
    pub fn with_labels<S>(theme: Theme, labels: impl IntoIterator<Item = S>) -> Self
    where
        S: Into<String>,
    {
        let mut bar = Self::new(theme);
        bar.set_labels(labels);
        bar
    }

    /// Replace the tab labels.
    pub fn set_labels<S>(&mut self, labels: impl IntoIterator<Item = S>)
    where
        S: Into<String>,
    {
        self.labels = labels.into_iter().map(Into::into).collect();
        self.selected = self.selected.min(self.labels.len().saturating_sub(1));
    }

    /// The tab labels in display order.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Select a tab by index, clamping to the last tab when out of range.
    pub fn set_selected(&mut self, index: usize) {
        self.selected = index.min(self.labels.len().saturating_sub(1));
    }

    /// The active tab index.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Set the inner padding around tab labels.
    pub fn set_padding(&mut self, padding: Padding) {
        self.padding = padding;
    }

    /// Set the blank columns between adjacent tabs.
    pub fn set_gap(&mut self, gap: u16) {
        self.gap = gap;
    }

    /// Height of one row of tabs, including vertical padding.
    pub fn row_height(&self) -> u16 {
        1 + self.padding.vertical()
    }

    /// Total height needed for the current labels at `width`, including
    /// rows added by wrapping. Returns 0 for an empty tab bar.
    pub fn height(&self, width: u16) -> u16 {
        if self.labels.is_empty() || width == 0 {
            return 0;
        }
        let mut rows = 1u16;
        let mut x = 0u16;
        for (index, label) in self.labels.iter().enumerate() {
            let tab_width = self.tab_width(label);
            let gap = if index == 0 { 0 } else { self.gap };
            if x > 0 && x.saturating_add(gap).saturating_add(tab_width) > width {
                rows = rows.saturating_add(1);
                x = tab_width;
            } else {
                x = x.saturating_add(gap).saturating_add(tab_width);
            }
        }
        rows.saturating_mul(self.row_height())
    }

    fn tab_width(&self, label: &str) -> u16 {
        let label_width = UnicodeWidthStr::width(label) as u16;
        1u16.saturating_add(self.padding.horizontal())
            .saturating_add(label_width)
    }
}

impl Widget for &TabBar {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.labels.is_empty() {
            return;
        }
        let row_height = self.row_height();
        let mut x = area.x;
        let mut y = area.y;

        for (index, label) in self.labels.iter().enumerate() {
            let tab_width = self.tab_width(label);
            let gap = if x == area.x { 0 } else { self.gap };
            let advance = gap.saturating_add(tab_width);
            if x > area.x && x.saturating_add(advance) > area.right() {
                x = area.x;
                y = y.saturating_add(row_height);
                if y >= area.bottom() {
                    break;
                }
            } else {
                x = x.saturating_add(gap);
            }
            if x >= area.right() {
                break;
            }

            let active = index == self.selected;
            let tab_bg = if active {
                self.theme.element_bg
            } else {
                self.theme.panel_bg
            };
            let bar_fg = if active {
                self.theme.secondary
            } else {
                self.theme.border
            };
            let text_style = Style::default()
                .fg(if active {
                    self.theme.secondary
                } else {
                    self.theme.text_muted
                })
                .bg(tab_bg);
            let text_style = if active {
                text_style.add_modifier(Modifier::BOLD)
            } else {
                text_style
            };
            let bg_style = Style::default().bg(tab_bg);

            let visible_width = tab_width.min(area.right().saturating_sub(x));
            let visible_height = row_height.min(area.bottom().saturating_sub(y));
            if visible_width == 0 || visible_height == 0 {
                break;
            }

            for ty in y..y + visible_height {
                for tx in x..x + visible_width {
                    if let Some(cell) = buf.cell_mut((tx, ty)) {
                        cell.set_char(' ');
                        cell.set_style(bg_style);
                    }
                }
                if let Some(cell) = buf.cell_mut((x, ty)) {
                    cell.set_char(
                        LEFT_BAR
                            .chars()
                            .next()
                            .unwrap_or_else(|| unreachable!("LEFT_BAR is one character")),
                    );
                    cell.set_style(Style::default().fg(bar_fg).bg(tab_bg));
                }
            }

            let text_x = x.saturating_add(1).saturating_add(self.padding.left);
            let text_y = y.saturating_add(self.padding.top);
            let max_width = tab_width
                .saturating_sub(1)
                .saturating_sub(self.padding.horizontal())
                .min(area.right().saturating_sub(text_x)) as usize;
            if text_y < area.bottom() && text_y < y + visible_height && max_width > 0 {
                buf.set_stringn(text_x, text_y, label, max_width, text_style);
            }

            x = x.saturating_add(tab_width);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    #[test]
    fn default_rows_are_three_lines_tall() {
        let theme = Theme::default();
        let bar = TabBar::with_labels(theme, ["All", "Skills"]);
        assert_eq!(bar.row_height(), 3);
        assert_eq!(bar.height(80), 3);
    }

    #[test]
    fn height_wraps_and_counts_rows() {
        let theme = Theme::default();
        let bar = TabBar::with_labels(theme, ["Alpha", "Beta", "Gamma", "Delta"]);
        // Each tab is 1 bar + 2 left + label + 2 right columns.
        assert_eq!(bar.height(200), 3);
        assert_eq!(bar.height(22), 6);
        assert_eq!(bar.height(20), 9);
        assert_eq!(bar.height(0), 0);
    }

    #[test]
    fn active_tab_has_accent_bar_text_and_element_background() {
        let theme = Theme::default();
        let mut bar = TabBar::with_labels(theme, ["All", "Build"]);
        bar.set_selected(1);
        let area = Rect::new(0, 0, 40, 3);
        let mut buf = Buffer::empty(area);
        (&bar).render(area, &mut buf);

        let active_x = 1 + 2 + 3 + 2 + 1; // first tab width + gap
        for y in 0..3 {
            let bar_cell = buf.cell((active_x, y)).expect("bar cell");
            assert_eq!(bar_cell.symbol(), LEFT_BAR);
            assert_eq!(bar_cell.fg, theme.secondary);
            assert_eq!(bar_cell.bg, theme.element_bg);
        }
        let label_cell = buf.cell((active_x + 3, 1)).expect("label cell");
        assert_eq!(label_cell.symbol(), "B");
        assert_eq!(label_cell.fg, theme.secondary);
        assert!(label_cell.modifier.contains(Modifier::BOLD));

        let inactive_bar = buf.cell((0, 0)).expect("inactive bar");
        assert_eq!(inactive_bar.symbol(), LEFT_BAR);
        assert_eq!(inactive_bar.fg, theme.border);
        assert_eq!(inactive_bar.bg, theme.panel_bg);
        let inactive_label = buf.cell((3, 1)).expect("inactive label");
        assert_eq!(inactive_label.symbol(), "A");
        assert_eq!(inactive_label.fg, theme.text_muted);
        assert_eq!(inactive_label.bg, theme.panel_bg);
        // Top and bottom padding rows carry the tab background and bar.
        assert_eq!(buf.cell((3, 0)).expect("top pad").bg, theme.panel_bg);
        assert_eq!(buf.cell((3, 2)).expect("bottom pad").bg, theme.panel_bg);
    }

    #[test]
    fn tabs_wrap_onto_a_second_three_line_row() {
        let theme = Theme::default();
        let bar = TabBar::with_labels(theme, ["Alpha", "Beta", "Gamma"]);
        let area = Rect::new(0, 0, 16, 6);
        let mut buf = Buffer::empty(area);
        (&bar).render(area, &mut buf);

        // Alpha (10 cols) and gap + Beta (9 cols) do not fit in 16, so Beta
        // starts at x=0 on the second row (y=3).
        assert_eq!(buf.cell((0, 0)).expect("first bar").symbol(), LEFT_BAR);
        assert_eq!(buf.cell((0, 3)).expect("second row bar").symbol(), LEFT_BAR);
        assert_eq!(buf.cell((3, 4)).expect("beta label").symbol(), "B");
    }

    #[test]
    fn clips_without_panicking_on_tiny_areas() {
        let theme = Theme::default();
        let mut bar = TabBar::with_labels(theme, ["All", "Skills", "Plugins", "Agents"]);
        bar.set_selected(99);
        assert_eq!(bar.selected(), 3);
        for (width, height) in [(0, 0), (1, 1), (4, 2), (12, 3)] {
            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            (&bar).render(area, &mut buf);
        }
    }

    #[test]
    fn empty_bar_has_no_height() {
        let bar = TabBar::new(Theme::default());
        assert_eq!(bar.height(80), 0);
    }

    #[test]
    fn selected_color_defaults_to_secondary() {
        let bar = TabBar::with_labels(Theme::default(), ["Build"]);
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        (&bar).render(area, &mut buf);
        assert_eq!(
            buf.cell((0, 1)).expect("bar").fg,
            Theme::default().secondary
        );
        assert_ne!(buf.cell((0, 1)).expect("bar").fg, Color::Reset);
    }
}
