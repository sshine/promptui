use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget, Wrap};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::input::{ClickKind, Input, MouseButton, MouseEvent};
use crate::theme::Theme;
use crate::widgets::word_wrap::count_wrapped_lines;

/// Summary marker while the turn is collapsed.
const COLLAPSED_MARKER: &str = "+";
/// Summary marker while the turn is expanded.
const EXPANDED_MARKER: &str = "\u{25BE}"; // ▾
/// Marker for a finished activity item.
const DONE_MARKER: &str = "\u{2022}"; // •
/// Marker for a running activity item.
const RUNNING_MARKER: &str = "\u{25CF}"; // ●
/// Marker for a failed activity item.
const ERROR_MARKER: &str = "\u{2717}"; // ✗
/// Appended to rows that do not fit.
const ELLIPSIS: &str = "\u{2026}"; // …
/// Prefix under an expanded item.
const DETAIL_INDENT: u16 = 2;

/// What kind of work an activity item represents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityKind {
    Command,
    Edit,
    Thought,
    Read,
    Tool,
    Instruction,
    /// A kind the caller wants to name itself.
    Other(String),
}

impl ActivityKind {
    /// Lower-case label used in the summary and as the row's type label.
    pub fn label(&self) -> &str {
        match self {
            Self::Command => "command",
            Self::Edit => "edit",
            Self::Thought => "thought",
            Self::Read => "read",
            Self::Tool => "tool",
            Self::Instruction => "instruction",
            Self::Other(name) => name,
        }
    }
}

/// Lifecycle of a single activity item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActivityStatus {
    Running,
    #[default]
    Done,
    Error,
}

impl ActivityStatus {
    fn marker(self) -> &'static str {
        match self {
            Self::Running => RUNNING_MARKER,
            Self::Done => DONE_MARKER,
            Self::Error => ERROR_MARKER,
        }
    }
}

/// One command, edit, thought, read or tool call inside a user turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityItem {
    pub kind: ActivityKind,
    /// A one-line title, such as the command or the file that changed.
    pub title: String,
    /// Expanded body: command output, thought text, a diff or tool details.
    pub details: String,
    pub tokens: Option<u64>,
    /// Command runtime, or the time it took a thought to arrive.
    pub duration: Option<Duration>,
    pub status: ActivityStatus,
}

impl ActivityItem {
    /// Creates a finished item with no details, tokens or timing.
    pub fn new(kind: ActivityKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            details: String::new(),
            tokens: None,
            duration: None,
            status: ActivityStatus::Done,
        }
    }

    /// Sets the expanded body.
    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        self.details = details.into();
        self
    }

    /// Sets the token count shown on the item row.
    pub fn with_tokens(mut self, tokens: u64) -> Self {
        self.tokens = Some(tokens);
        self
    }

    /// Sets the runtime shown on the item row.
    pub fn with_duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Sets the lifecycle status, which controls the row marker.
    pub fn with_status(mut self, status: ActivityStatus) -> Self {
        self.status = status;
        self
    }
}

/// Result of a click or key press handled by [`TurnActivity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityAction {
    /// The summary line expanded or collapsed.
    ToggleSummary,
    /// The item at this index expanded or collapsed.
    ToggleItem(usize),
    /// Keyboard navigation moved to this item.
    Select(usize),
    /// Nothing was consumed.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    Summary,
    Item(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hitbox {
    /// Row relative to the widget's top-left corner.
    row: u16,
    target: HitTarget,
}

/// A mouse-clickable, three-level view of one user turn's activity.
///
/// The levels are:
///
/// 1. collapsed: a single summary line, e.g. `+ 21 commands, 2 edits`;
/// 2. summary expanded: one one-line row per item, in execution order;
/// 3. one item expanded: that item's full details, wrapped, beneath its row.
///
/// Expanding the summary deliberately does not expand every item. At most one
/// item is expanded at a time.
///
/// The component owns its items, expansion state, selection and the hitboxes
/// from its last render. It does not scroll; a transcript `ScrollBox` owns the
/// scroll position and calls [`TurnActivity::required_height`] for layout.
///
/// # Example
///
/// ```
/// use std::time::Duration;
///
/// use promptui_core::theme::Theme;
/// use promptui_core::widgets::turn_activity::{
///     ActivityItem, ActivityKind, ActivityStatus, TurnActivity,
/// };
///
/// let mut activity = TurnActivity::new(Theme::default());
/// activity.push(
///     ActivityItem::new(ActivityKind::Command, "cargo test")
///         .with_tokens(42)
///         .with_duration(Duration::from_millis(800)),
/// );
/// activity.push(
///     ActivityItem::new(ActivityKind::Thought, "Checking the failure")
///         .with_status(ActivityStatus::Done),
/// );
///
/// assert_eq!(activity.summary_line(), "+ 1 command, 1 thought");
///```
pub struct TurnActivity {
    theme: Theme,
    items: Vec<ActivityItem>,
    expanded: bool,
    expanded_item: Option<usize>,
    selected: Option<usize>,
    hitboxes: Vec<Hitbox>,
}

impl TurnActivity {
    /// Creates a collapsed, empty turn.
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            items: Vec::new(),
            expanded: false,
            expanded_item: None,
            selected: None,
            hitboxes: Vec::new(),
        }
    }

    /// Appends an item, keeping any existing expansion state.
    pub fn push(&mut self, item: ActivityItem) {
        self.items.push(item);
    }

    /// Replaces every item and clamps expansion and selection to the new set.
    pub fn set_items(&mut self, items: Vec<ActivityItem>) {
        self.items = items;
        if self.items.is_empty() {
            self.expanded = false;
            self.expanded_item = None;
            self.selected = None;
            return;
        }
        if self
            .expanded_item
            .is_some_and(|index| index >= self.items.len())
        {
            self.expanded_item = None;
        }
        if self.selected.is_some_and(|index| index >= self.items.len()) {
            self.selected = Some(self.items.len() - 1);
        }
    }

    /// The items in execution order.
    pub fn items(&self) -> &[ActivityItem] {
        &self.items
    }

    /// Whether the summary line is expanded into one-line item rows.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// The item whose details are expanded, if any.
    pub fn expanded_item(&self) -> Option<usize> {
        self.expanded_item
    }

    /// The keyboard-selected item, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Expands or collapses the summary line.
    ///
    /// Collapsing also collapses any expanded item and clears the selection.
    pub fn toggle_summary(&mut self) {
        self.expanded = !self.expanded;
        if !self.expanded {
            self.expanded_item = None;
            self.selected = None;
        }
    }

    /// Expands or collapses the details of the item at `index`.
    ///
    /// Expanding an item also expands the summary so its row is visible. Out
    /// of range indices are ignored.
    pub fn toggle_item(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        self.expanded = true;
        if self.expanded_item == Some(index) {
            self.expanded_item = None;
        } else {
            self.expanded_item = Some(index);
            self.selected = Some(index);
        }
    }

    /// The summary line, e.g. `+ 21 commands, 2 edits, 20 thoughts`.
    ///
    /// While any item is running, a status marker and the running item's label
    /// are included.
    pub fn summary_line(&self) -> String {
        let marker = if self.expanded {
            EXPANDED_MARKER
        } else {
            COLLAPSED_MARKER
        };
        let counts = self.counts_summary();
        let running = self
            .items
            .iter()
            .find(|item| item.status == ActivityStatus::Running);

        match running {
            Some(item) => {
                let label = format!("{}: {}", running_verb(&item.kind), single_line(&item.title));
                if counts.is_empty() {
                    format!("{marker} {RUNNING_MARKER} {label}")
                } else {
                    format!("{marker} {RUNNING_MARKER} {counts} \u{2014} {label}")
                }
            }
            None if counts.is_empty() => format!("{marker} no activity"),
            None => format!("{marker} {counts}"),
        }
    }

    /// Total height needed to render at `width`, including wrapped details.
    ///
    /// Returns zero for a zero-width area. The summary line is always one row.
    pub fn required_height(&self, width: u16) -> u16 {
        if width == 0 {
            return 0;
        }
        let mut height = 1u16;
        if !self.expanded {
            return height;
        }
        height = height.saturating_add(saturating_u16(self.items.len()));
        if let Some(index) = self.expanded_item {
            height = height.saturating_add(self.details_height(index, width));
        }
        height
    }

    /// Renders the component and records clickable rows for
    /// [`TurnActivity::handle_mouse`].
    ///
    /// Returns the rectangle that was used, or `None` for an empty area.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer) -> Option<Rect> {
        if area.width == 0 || area.height == 0 {
            return None;
        }

        buf.set_style(area, Style::default().bg(self.theme.panel_bg));
        self.hitboxes.clear();

        let width = usize::from(area.width);
        let bottom = area.y.saturating_add(area.height);
        let mut y = area.y;

        let summary = truncate_to_width(&self.summary_line(), width);
        Paragraph::new(Line::from(summary))
            .style(self.theme.muted_style())
            .render(Rect::new(area.x, y, area.width, 1), buf);
        self.hitboxes.push(Hitbox {
            row: 0,
            target: HitTarget::Summary,
        });
        y = y.saturating_add(1);

        if self.expanded {
            for index in 0..self.items.len() {
                if y >= bottom {
                    break;
                }

                let row = self.item_row(index, width);
                let mut style = match self.items[index].status {
                    ActivityStatus::Done => self.theme.text_style(),
                    ActivityStatus::Running => Style::default()
                        .fg(self.theme.primary)
                        .bg(self.theme.panel_bg),
                    ActivityStatus::Error => Style::default()
                        .fg(self.theme.error)
                        .bg(self.theme.panel_bg),
                };
                if self.selected == Some(index) {
                    style = style.bg(self.theme.element_bg).add_modifier(Modifier::BOLD);
                }

                let mut text = row;
                if self.selected == Some(index) {
                    let used = UnicodeWidthStr::width(text.as_str());
                    if used < width {
                        text.push_str(&" ".repeat(width - used));
                    }
                }

                Paragraph::new(Line::from(text))
                    .style(style)
                    .render(Rect::new(area.x, y, area.width, 1), buf);
                self.hitboxes.push(Hitbox {
                    row: y.saturating_sub(area.y),
                    target: HitTarget::Item(index),
                });
                y = y.saturating_add(1);

                if self.expanded_item == Some(index) {
                    let details_height = self.details_height(index, area.width);
                    let visible = details_height.min(bottom.saturating_sub(y));
                    if visible > 0 {
                        let details_area = Rect::new(
                            area.x.saturating_add(DETAIL_INDENT),
                            y,
                            area.width.saturating_sub(DETAIL_INDENT),
                            visible,
                        );
                        Paragraph::new(self.items[index].details.as_str())
                            .style(self.theme.muted_style())
                            .wrap(Wrap { trim: false })
                            .render(details_area, buf);
                    }
                    y = y.saturating_add(details_height);
                }
            }
        }

        let used_height = self.required_height(area.width).min(area.height);
        Some(Rect::new(area.x, area.y, area.width, used_height))
    }

    /// Handles a left single-click inside `area`.
    ///
    /// `event` uses absolute terminal coordinates, matching the other
    /// promptui widgets. The recorded hitboxes are relative to the last render,
    /// so call this after rendering with the same area. A click anywhere on the
    /// summary line toggles the summary; a click anywhere on an item row
    /// toggles that item's details.
    pub fn handle_mouse(&mut self, event: MouseEvent, area: Rect) -> ActivityAction {
        if event.button != MouseButton::Left
            || event.kind != ClickKind::Single
            || area.width == 0
            || area.height == 0
        {
            return ActivityAction::None;
        }
        if event.column < area.x
            || event.column >= area.right()
            || event.row < area.y
            || event.row >= area.bottom()
        {
            return ActivityAction::None;
        }

        let row = event.row.saturating_sub(area.y);
        let target = self
            .hitboxes
            .iter()
            .find(|hitbox| hitbox.row == row)
            .map(|hitbox| hitbox.target);

        match target {
            Some(HitTarget::Summary) => {
                self.toggle_summary();
                ActivityAction::ToggleSummary
            }
            Some(HitTarget::Item(index)) if self.expanded => {
                self.selected = Some(index);
                self.toggle_item(index);
                ActivityAction::ToggleItem(index)
            }
            _ => ActivityAction::None,
        }
    }

    /// Handles keyboard navigation.
    ///
    /// Up/Down select an item row while the summary is expanded. Enter or
    /// Space toggles the summary when it is collapsed and the selected item
    /// when it is expanded. Esc collapses one level: first an expanded item,
    /// then the summary.
    pub fn handle_input(&mut self, input: Input) -> ActivityAction {
        match input {
            Input::Up | Input::Down if self.expanded && !self.items.is_empty() => {
                let last = self.items.len() - 1;
                let next = match (input, self.selected) {
                    (Input::Up, None) => last,
                    (Input::Up, Some(0)) => 0,
                    (Input::Up, Some(index)) => index - 1,
                    (Input::Down, None) => 0,
                    (Input::Down, Some(index)) => (index + 1).min(last),
                    _ => return ActivityAction::None,
                };
                self.selected = Some(next);
                ActivityAction::Select(next)
            }
            Input::Enter | Input::Char(' ') => {
                if !self.expanded {
                    self.toggle_summary();
                    ActivityAction::ToggleSummary
                } else if let Some(index) = self.selected {
                    self.toggle_item(index);
                    ActivityAction::ToggleItem(index)
                } else if self.items.is_empty() {
                    ActivityAction::None
                } else {
                    self.selected = Some(0);
                    ActivityAction::Select(0)
                }
            }
            Input::Esc => {
                if let Some(index) = self.expanded_item.take() {
                    ActivityAction::ToggleItem(index)
                } else if self.expanded {
                    self.expanded = false;
                    self.selected = None;
                    ActivityAction::ToggleSummary
                } else {
                    ActivityAction::None
                }
            }
            _ => ActivityAction::None,
        }
    }

    /// Width of the widest kind label, used to line titles up in a column.
    fn label_width(&self) -> usize {
        self.items
            .iter()
            .map(|item| UnicodeWidthStr::width(item.kind.label()))
            .max()
            .unwrap_or(0)
            .clamp(4, 12)
    }

    fn counts_summary(&self) -> String {
        let fixed = [
            ActivityKind::Command,
            ActivityKind::Edit,
            ActivityKind::Thought,
            ActivityKind::Read,
            ActivityKind::Tool,
            ActivityKind::Instruction,
        ];

        let mut parts = Vec::new();
        for kind in fixed {
            let count = self.items.iter().filter(|item| item.kind == kind).count();
            if count > 0 {
                parts.push(format_count(count, kind.label()));
            }
        }

        let mut others: Vec<(&str, usize)> = Vec::new();
        for item in &self.items {
            if let ActivityKind::Other(name) = &item.kind {
                if let Some(entry) = others
                    .iter_mut()
                    .find(|(existing, _)| *existing == name.as_str())
                {
                    entry.1 += 1;
                } else {
                    others.push((name.as_str(), 1));
                }
            }
        }
        for (name, count) in others {
            parts.push(format_count(count, name));
        }

        parts.join(", ")
    }

    /// A complete one-line item row, already truncated to `width` cells.
    fn item_row(&self, index: usize, width: usize) -> String {
        let item = &self.items[index];
        let label_width = self.label_width();
        let marker = if self.expanded_item == Some(index) {
            EXPANDED_MARKER
        } else {
            item.status.marker()
        };
        let title = single_line(&item.title);
        let left = format!(
            "{marker} {label:<label_width$}  {title}",
            label = item.kind.label()
        );
        let stats = item_stats(item);

        if stats.is_empty() {
            return truncate_to_width(&left, width);
        }

        let stats_width = UnicodeWidthStr::width(stats.as_str());
        // Keep the stats column when there is still room for a recognisable
        // type label and title. Otherwise truncate the narrative part.
        if stats_width.saturating_add(6) <= width {
            let left_budget = width.saturating_sub(stats_width).saturating_sub(1);
            let left = truncate_to_width(&left, left_budget);
            let used = UnicodeWidthStr::width(left.as_str()).saturating_add(stats_width);
            let gap = width.saturating_sub(used);
            format!("{left}{}{stats}", " ".repeat(gap))
        } else {
            truncate_to_width(&left, width)
        }
    }

    /// Wrapped height of an expanded item's details at `width`.
    fn details_height(&self, index: usize, width: u16) -> u16 {
        let Some(item) = self.items.get(index) else {
            return 0;
        };
        if item.details.is_empty() {
            return 0;
        }
        let text_width = width.saturating_sub(DETAIL_INDENT);
        if text_width == 0 {
            return 0;
        }
        item.details
            .lines()
            .map(|line| count_wrapped_lines(line, text_width))
            .fold(0u16, u16::saturating_add)
    }
}

fn running_verb(kind: &ActivityKind) -> String {
    match kind {
        ActivityKind::Command => "Running command".to_owned(),
        ActivityKind::Edit => "Editing".to_owned(),
        ActivityKind::Thought => "Thinking".to_owned(),
        ActivityKind::Read => "Reading".to_owned(),
        ActivityKind::Tool => "Running tool".to_owned(),
        ActivityKind::Instruction => "Reading instruction".to_owned(),
        ActivityKind::Other(name) => format!("Running {name}"),
    }
}

fn format_count(count: usize, label: &str) -> String {
    if count == 1 {
        format!("1 {label}")
    } else {
        format!("{count} {}", pluralize(label))
    }
}

fn pluralize(label: &str) -> String {
    let lower = label.to_lowercase();
    if lower.ends_with('s')
        || lower.ends_with("ch")
        || lower.ends_with("sh")
        || lower.ends_with('x')
        || lower.ends_with('z')
    {
        format!("{label}es")
    } else if lower.ends_with('y')
        && !matches!(
            lower.chars().rev().nth(1),
            Some('a' | 'e' | 'i' | 'o' | 'u')
        )
    {
        format!("{}ies", &label[..label.len() - 1])
    } else {
        format!("{label}s")
    }
}

fn item_stats(item: &ActivityItem) -> String {
    let mut parts = Vec::new();
    if let Some(tokens) = item.tokens {
        parts.push(format!("{tokens} tok"));
    }
    if let Some(duration) = item.duration {
        parts.push(format!("{:.1}s", duration.as_secs_f64()));
    }
    parts.join("   ")
}

fn single_line(text: &str) -> String {
    text.split(['\n', '\r'])
        .next()
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// Truncate `text` to at most `max_width` display cells, ending in an ellipsis.
fn truncate_to_width(text: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(text) <= max_width {
        return text.to_owned();
    }
    if max_width == 0 {
        return String::new();
    }

    let budget = max_width.saturating_sub(UnicodeWidthStr::width(ELLIPSIS));
    let mut truncated = String::new();
    let mut used = 0usize;
    for grapheme in text.graphemes(true) {
        let width = UnicodeWidthStr::width(grapheme);
        if used.saturating_add(width) > budget {
            break;
        }
        truncated.push_str(grapheme);
        used = used.saturating_add(width);
    }
    truncated.push_str(ELLIPSIS);
    truncated
}

fn saturating_u16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(items: Vec<ActivityItem>) -> TurnActivity {
        let mut activity = TurnActivity::new(Theme::default());
        activity.set_items(items);
        activity
    }

    fn command(title: &str) -> ActivityItem {
        ActivityItem::new(ActivityKind::Command, title)
            .with_tokens(12)
            .with_duration(Duration::from_millis(400))
    }

    fn render_lines(activity: &mut TurnActivity, area: Rect) -> Vec<String> {
        let mut buf = Buffer::empty(area);
        activity.render(area, &mut buf);
        (0..area.height)
            .map(|y| {
                let mut line = String::new();
                for x in 0..area.width {
                    line.push_str(buf[(area.x + x, area.y + y)].symbol());
                }
                line.trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn summary_counts_and_pluralizes_by_kind() {
        let activity = turn(vec![
            command("one"),
            command("two"),
            ActivityItem::new(ActivityKind::Edit, "README.md"),
            ActivityItem::new(ActivityKind::Thought, "thinking"),
            ActivityItem::new(ActivityKind::Read, "mod.rs"),
            ActivityItem::new(ActivityKind::Tool, "grep"),
            ActivityItem::new(ActivityKind::Instruction, "AGENTS.md"),
        ]);
        assert_eq!(
            activity.summary_line(),
            "+ 2 commands, 1 edit, 1 thought, 1 read, 1 tool, 1 instruction"
        );
    }

    #[test]
    fn summary_groups_other_kinds_in_first_seen_order() {
        let activity = turn(vec![
            ActivityItem::new(ActivityKind::Other("fetch".to_owned()), "GET /"),
            command("ls"),
            ActivityItem::new(ActivityKind::Other("fetch".to_owned()), "GET /health"),
        ]);
        assert_eq!(activity.summary_line(), "+ 1 command, 2 fetches");
    }

    #[test]
    fn empty_turn_has_a_summary() {
        let activity = TurnActivity::new(Theme::default());
        assert_eq!(activity.summary_line(), "+ no activity");
    }

    #[test]
    fn running_item_adds_status_and_label() {
        let activity = turn(vec![
            ActivityItem::new(ActivityKind::Command, "cargo test")
                .with_status(ActivityStatus::Running),
        ]);
        assert_eq!(
            activity.summary_line(),
            "+ \u{25CF} 1 command \u{2014} Running command: cargo test"
        );
    }

    #[test]
    fn summary_marker_changes_with_expansion() {
        let mut activity = turn(vec![command("ls")]);
        assert!(activity.summary_line().starts_with("+ "));
        activity.toggle_summary();
        assert!(activity.summary_line().starts_with("\u{25BE} "));
        assert!(activity.is_expanded());
        activity.toggle_summary();
        assert!(!activity.is_expanded());
    }

    #[test]
    fn toggle_item_expands_and_collapses_details() {
        let mut activity = turn(vec![command("ls"), command("pwd")]);
        activity.toggle_summary();
        activity.toggle_item(1);
        assert_eq!(activity.expanded_item(), Some(1));
        assert_eq!(activity.selected(), Some(1));
        activity.toggle_item(1);
        assert_eq!(activity.expanded_item(), None);
        assert!(activity.is_expanded());
    }

    #[test]
    fn expanding_an_item_outside_the_summary_expands_the_summary() {
        let mut activity = turn(vec![command("ls")]);
        activity.toggle_item(0);
        assert!(activity.is_expanded());
        assert_eq!(activity.expanded_item(), Some(0));
    }

    #[test]
    fn out_of_range_item_is_ignored() {
        let mut activity = turn(vec![command("ls")]);
        activity.toggle_item(9);
        assert_eq!(activity.expanded_item(), None);
        assert!(!activity.is_expanded());
    }

    #[test]
    fn required_height_covers_all_three_levels() {
        let mut activity = turn(vec![command("ls").with_details("a\nb"), command("pwd")]);
        assert_eq!(activity.required_height(40), 1);

        activity.toggle_summary();
        assert_eq!(activity.required_height(40), 3);

        activity.toggle_item(0);
        assert_eq!(activity.required_height(40), 5);
    }

    #[test]
    fn required_height_counts_wrapped_details() {
        let mut activity = turn(vec![command("ls").with_details("abcdefghij")]);
        activity.toggle_summary();
        activity.toggle_item(0);
        // Details are indented by 2, leaving 6 cells at width 8.
        assert_eq!(count_wrapped_lines("abcdefghij", 6), 2);
        assert_eq!(activity.required_height(8), 4);
    }

    #[test]
    fn required_height_is_zero_for_zero_width() {
        let activity = turn(vec![command("ls")]);
        assert_eq!(activity.required_height(0), 0);
    }

    #[test]
    fn item_rows_show_kind_title_tokens_and_timing_in_order() {
        let mut activity = turn(vec![command("kubectl get pods")]);
        activity.toggle_summary();
        let lines = render_lines(&mut activity, Rect::new(0, 0, 60, 3));
        let row = &lines[1];
        assert!(
            row.starts_with("\u{2022} command  kubectl get pods"),
            "{row}"
        );
        let kind = row.find("command").expect("kind");
        let title = row.find("kubectl get pods").expect("title");
        let tokens = row.find("12 tok").expect("tokens");
        let timing = row.find("0.4s").expect("timing");
        assert!(kind < title && title < tokens && tokens < timing, "{row}");
        assert!(row.ends_with("12 tok   0.4s"), "{row}");
    }

    #[test]
    fn item_rows_use_unicode_width_ellipsis_when_narrow() {
        let mut activity = turn(vec![command(
            "a very long title that cannot possibly fit into this narrow column",
        )]);
        activity.toggle_summary();
        let lines = render_lines(&mut activity, Rect::new(0, 0, 24, 3));
        assert!(lines[1].contains(ELLIPSIS), "{}", lines[1]);
        assert!(UnicodeWidthStr::width(lines[0].as_str()) <= 24);
        assert!(UnicodeWidthStr::width(lines[1].as_str()) <= 24);
    }

    #[test]
    fn summary_truncates_at_narrow_width() {
        let mut activity = turn(vec![command("ls"), command("pwd"), command("id")]);
        let lines = render_lines(&mut activity, Rect::new(0, 0, 11, 1));
        assert_eq!(lines[0], "+ 3 comman\u{2026}");
        assert!(UnicodeWidthStr::width(lines[0].as_str()) <= 11);
    }

    #[test]
    fn mouse_click_toggles_summary_then_item() {
        let mut activity = turn(vec![command("ls"), command("pwd")]);
        let area = Rect::new(5, 3, 60, 10);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 30));

        activity.render(area, &mut buf);
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(6, 3), area),
            ActivityAction::ToggleSummary
        );
        assert!(activity.is_expanded());

        activity.render(area, &mut buf);
        // Click the right edge: the whole row is clickable.
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(area.right() - 1, 4), area),
            ActivityAction::ToggleItem(0)
        );
        assert_eq!(activity.expanded_item(), Some(0));
    }

    #[test]
    fn mouse_click_outside_or_wrong_button_is_ignored() {
        let mut activity = turn(vec![command("ls")]);
        let area = Rect::new(5, 3, 40, 10);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 30));
        activity.render(area, &mut buf);

        assert_eq!(
            activity.handle_mouse(MouseEvent::new(4, 3), area),
            ActivityAction::None
        );
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(6, 2), area),
            ActivityAction::None
        );
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(6, 3).with_button(MouseButton::Right), area),
            ActivityAction::None
        );
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(6, 3).with_kind(ClickKind::Double), area),
            ActivityAction::None
        );
    }

    #[test]
    fn clicking_after_collapse_ignores_stale_item_hitboxes() {
        let mut activity = turn(vec![command("ls")]);
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);

        activity.toggle_summary();
        activity.render(area, &mut buf);
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(2, 1), area),
            ActivityAction::ToggleItem(0)
        );
        assert_eq!(activity.expanded_item(), Some(0));

        activity.render(area, &mut buf);
        activity.handle_mouse(MouseEvent::new(2, 0), area);
        assert!(!activity.is_expanded());
        assert_eq!(
            activity.handle_mouse(MouseEvent::new(2, 1), area),
            ActivityAction::None
        );
    }

    #[test]
    fn keyboard_navigation_selects_and_toggles() {
        let mut activity = turn(vec![command("one"), command("two"), command("three")]);
        activity.toggle_summary();

        assert_eq!(
            activity.handle_input(Input::Down),
            ActivityAction::Select(0)
        );
        assert_eq!(
            activity.handle_input(Input::Down),
            ActivityAction::Select(1)
        );
        assert_eq!(
            activity.handle_input(Input::Down),
            ActivityAction::Select(2)
        );
        assert_eq!(
            activity.handle_input(Input::Down),
            ActivityAction::Select(2)
        );
        assert_eq!(activity.handle_input(Input::Up), ActivityAction::Select(1));

        assert_eq!(
            activity.handle_input(Input::Enter),
            ActivityAction::ToggleItem(1)
        );
        assert_eq!(activity.expanded_item(), Some(1));

        assert_eq!(
            activity.handle_input(Input::Esc),
            ActivityAction::ToggleItem(1)
        );
        assert_eq!(activity.expanded_item(), None);
        assert!(activity.is_expanded());

        assert_eq!(
            activity.handle_input(Input::Esc),
            ActivityAction::ToggleSummary
        );
        assert!(!activity.is_expanded());
        assert_eq!(activity.selected(), None);

        assert_eq!(
            activity.handle_input(Input::Char(' ')),
            ActivityAction::ToggleSummary
        );
        assert!(activity.is_expanded());
    }

    #[test]
    fn up_from_no_selection_selects_the_last_item() {
        let mut activity = turn(vec![command("one"), command("two")]);
        activity.toggle_summary();
        assert_eq!(activity.handle_input(Input::Up), ActivityAction::Select(1));
    }

    #[test]
    fn keyboard_with_empty_turn_does_not_expand() {
        let mut activity = TurnActivity::new(Theme::default());
        assert_eq!(activity.handle_input(Input::Down), ActivityAction::None);
        assert_eq!(
            activity.handle_input(Input::Enter),
            ActivityAction::ToggleSummary
        );
        assert!(activity.is_expanded());
        assert_eq!(activity.required_height(40), 1);
    }

    #[test]
    fn set_items_clamps_expansion_and_selection() {
        let mut activity = turn(vec![command("one"), command("two")]);
        activity.toggle_summary();
        activity.toggle_item(1);
        activity.set_items(vec![command("only")]);
        assert_eq!(activity.expanded_item(), None);
        assert_eq!(activity.selected(), Some(0));

        activity.set_items(Vec::new());
        assert!(!activity.is_expanded());
        assert_eq!(activity.selected(), None);
    }

    #[test]
    fn render_returns_none_for_empty_area() {
        let mut activity = turn(vec![command("ls")]);
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 10));
        assert_eq!(activity.render(Rect::new(0, 0, 0, 5), &mut buf), None);
        assert_eq!(activity.render(Rect::new(0, 0, 10, 0), &mut buf), None);
    }

    #[test]
    fn render_reports_used_height() {
        let mut activity = turn(vec![command("ls")]);
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 10));
        let used = activity.render(Rect::new(0, 0, 40, 10), &mut buf);
        assert_eq!(used, Some(Rect::new(0, 0, 40, 1)));
        activity.toggle_summary();
        let used = activity.render(Rect::new(0, 0, 40, 10), &mut buf);
        assert_eq!(used, Some(Rect::new(0, 0, 40, 2)));
    }
}
