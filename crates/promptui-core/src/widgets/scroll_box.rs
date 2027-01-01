use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

use crate::widgets::scrollbar::Scrollbar;

const SCROLLBAR_WIDTH: u16 = 1;

/// Callback invoked after scroll state changes.
type ScrollCallback = Box<dyn FnMut(&ScrollEvent)>;

/// Content that can be rendered inside a [`ScrollBox`].
pub trait Scrollable {
    /// Total content height in rows for the given width.
    fn content_height(&self, width: u16) -> u16;

    /// Render content into `area` with bottom-aligned scrolling.
    ///
    /// `scroll_offset` is lines scrolled up from the bottom (0 = at bottom).
    fn render_scrolled(&self, area: Rect, buf: &mut Buffer, scroll_offset: u16);
}

/// Why a scroll position changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollCause {
    /// Direct user navigation (keyboard, mouse, ...).
    User,
    /// An explicit API call such as [`ScrollBox::scroll_to`].
    Programmatic,
    /// Content or viewport geometry changed (new messages, resize, ...).
    Content,
}

/// A snapshot of scroll state after a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollEvent {
    /// First visible row, measured from the top of the content.
    pub position: u16,
    /// Distance from the bottom of the content. `0` means the view is at the
    /// bottom, i.e. the same value [`ScrollBox::offset`] returns.
    pub offset: u16,
    /// Largest possible [`ScrollEvent::position`] for the current layout.
    pub max_offset: u16,
    /// Content height from the most recent layout pass.
    pub content_height: u16,
    /// Viewport height from the most recent layout pass.
    pub viewport_height: u16,
    /// Whether future content growth will keep the view pinned to the bottom.
    pub following: bool,
    /// Why the position changed.
    pub cause: ScrollCause,
}

/// How [`ScrollBox::ensure_visible`] aligns a row in the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollAlign {
    /// Place the row at the top of the viewport.
    Start,
    /// Place the row in the middle of the viewport.
    Center,
    /// Place the row at the bottom of the viewport.
    End,
    /// Scroll the minimum amount needed to make the row visible.
    Nearest,
}

/// A scrollable container with a scrollbar.
///
/// The scroll position is stored as a row offset from the top of the content,
/// but the container keeps the familiar bottom-aligned behavior: when
/// [`ScrollBox::is_following`] is true, new content keeps the view pinned to
/// the bottom. [`ScrollBox::offset`] reports the inverse (0 = at bottom).
///
/// Scrolling up pauses follow mode. Scrolling back to the bottom resumes it
/// when sticky mode is enabled (the default). While follow mode is paused,
/// content growth leaves the visible rows anchored in place instead of
/// dragging the viewport toward new content.
///
/// Renders any [`Scrollable`] content and adds a scrollbar when content
/// overflows.
pub struct ScrollBox {
    /// First visible row, measured from the top of the content.
    position: u16,
    /// Content height from the last layout pass.
    content_height: u16,
    /// Viewport height from the last layout pass.
    viewport_height: u16,
    /// Pin the view to the bottom when content grows.
    follow: bool,
    /// Resume follow mode when the user scrolls back to the bottom.
    sticky: bool,
    /// Called after each scroll state change.
    ///
    /// Callbacks are stored separately from the scroll state and only receive
    /// an immutable [`ScrollEvent`] snapshot. They are emitted after the state
    /// has been updated (including after layout resolution in
    /// [`ScrollBox::render`]), never while content or the scrollbar is being
    /// drawn. This keeps rendering free of borrow conflicts and means a
    /// callback must not try to re-enter the same `ScrollBox`.
    on_scroll: Option<ScrollCallback>,
}

/// Internal, callback-free view of the scroll state used to detect changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Snapshot {
    position: u16,
    content_height: u16,
    viewport_height: u16,
    follow: bool,
}

impl Default for ScrollBox {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollBox {
    pub fn new() -> Self {
        Self {
            position: 0,
            content_height: 0,
            viewport_height: 0,
            follow: true,
            sticky: true,
            on_scroll: None,
        }
    }

    /// Install a callback invoked once after each scroll state change.
    ///
    /// The callback receives an immutable snapshot. Install it outside the
    /// render path, e.g. once during widget construction.
    pub fn set_on_scroll<F>(&mut self, callback: F)
    where
        F: FnMut(&ScrollEvent) + 'static,
    {
        self.on_scroll = Some(Box::new(callback));
    }

    /// Remove a previously installed callback.
    pub fn clear_on_scroll(&mut self) {
        self.on_scroll = None;
    }

    /// First visible row, measured from the top of the content.
    pub fn position(&self) -> u16 {
        self.position
    }

    /// Distance from the bottom of the content. `0` means at the bottom.
    ///
    /// This is the value passed to [`Scrollable::render_scrolled`].
    pub fn offset(&self) -> u16 {
        self.max_offset().saturating_sub(self.position)
    }

    /// Largest possible [`ScrollBox::position`] for the current layout.
    pub fn max_offset(&self) -> u16 {
        self.content_height.saturating_sub(self.viewport_height)
    }

    /// Content height from the most recent layout pass.
    pub fn content_height(&self) -> u16 {
        self.content_height
    }

    /// Viewport height from the most recent layout pass.
    pub fn viewport_height(&self) -> u16 {
        self.viewport_height
    }

    /// Whether the view is currently at the bottom.
    pub fn is_at_bottom(&self) -> bool {
        self.position >= self.max_offset()
    }

    /// Whether the view is currently at the top.
    pub fn is_at_top(&self) -> bool {
        self.position == 0
    }

    /// Whether new content will keep the view pinned to the bottom.
    pub fn is_following(&self) -> bool {
        self.follow
    }

    /// Alias for [`ScrollBox::is_following`].
    pub fn follow(&self) -> bool {
        self.follow
    }

    /// Whether returning to the bottom resumes follow mode.
    pub fn is_sticky(&self) -> bool {
        self.sticky
    }

    /// Enable or disable sticky-bottom behavior.
    ///
    /// Enabling sticky mode while at the bottom resumes follow mode. Disabling
    /// it pauses follow mode without moving the viewport.
    pub fn set_sticky(&mut self, sticky: bool) {
        let before = self.snapshot();
        self.sticky = sticky;
        if sticky && self.is_at_bottom() {
            self.follow = true;
        } else if !sticky {
            self.follow = false;
        }
        self.emit(before, ScrollCause::Programmatic);
    }

    /// Explicitly enable or disable follow mode.
    ///
    /// Enabling follow mode jumps to the bottom immediately and keeps the view
    /// there. Disabling it leaves the current position unchanged but stops new
    /// content from moving the viewport.
    pub fn set_follow(&mut self, follow: bool) {
        let before = self.snapshot();
        self.follow = follow;
        if follow {
            self.position = self.max_offset();
        }
        self.emit(before, ScrollCause::Programmatic);
    }

    /// Resume follow mode and jump to the newest content.
    pub fn resume_follow(&mut self) {
        self.scroll_to_bottom();
    }

    /// Pause follow mode without changing the current position.
    pub fn pause_follow(&mut self) {
        self.set_follow(false);
    }

    /// Scroll up (toward older content) by n lines.
    pub fn scroll_up(&mut self, n: u16) {
        self.scroll_up_with_cause(n, ScrollCause::User);
    }

    fn scroll_up_with_cause(&mut self, n: u16, cause: ScrollCause) {
        let before = self.snapshot();
        self.position = self.position.saturating_sub(n);
        if self.position != before.position {
            self.follow = false;
        }
        self.emit(before, cause);
    }

    /// Scroll down (toward newer content) by n lines.
    pub fn scroll_down(&mut self, n: u16) {
        self.scroll_down_with_cause(n, ScrollCause::User);
    }

    /// Scroll by a signed number of rows in one state transition.
    ///
    /// Positive rows scroll down (toward newer content), matching
    /// [`ScrollBox::scroll_down`]; negative rows scroll up (toward older
    /// content). The position clamps to the content bounds and a no-op emits
    /// no event. This is the companion to
    /// [`ScrollAccumulator`](crate::scroll::ScrollAccumulator) for applying a
    /// coalesced wheel burst once.
    pub fn scroll_by(&mut self, rows: i32) {
        if rows > 0 {
            let amount = rows.min(i32::from(u16::MAX)) as u16;
            self.scroll_down(amount);
        } else if rows < 0 {
            let amount = rows.unsigned_abs().min(u32::from(u16::MAX)) as u16;
            self.scroll_up(amount);
        }
    }

    fn scroll_down_with_cause(&mut self, n: u16, cause: ScrollCause) {
        let before = self.snapshot();
        let max = self.max_offset();
        self.position = self.position.saturating_add(n).min(max);
        if self.sticky && self.position >= max {
            self.follow = true;
        }
        self.emit(before, cause);
    }

    /// Scroll up by half a viewport.
    pub fn page_up(&mut self) {
        let amount = (self.viewport_height / 2).max(1);
        self.scroll_up_with_cause(amount, ScrollCause::User);
    }

    /// Scroll down by half a viewport.
    pub fn page_down(&mut self) {
        let amount = (self.viewport_height / 2).max(1);
        self.scroll_down_with_cause(amount, ScrollCause::User);
    }

    /// Scroll to an absolute row, measured from the top of the content.
    ///
    /// The row is clamped to the valid range. If the resulting row is the
    /// bottom row and sticky mode is enabled, follow mode resumes.
    pub fn scroll_to(&mut self, position: u16) {
        self.scroll_to_with_cause(position, ScrollCause::Programmatic);
    }

    fn scroll_to_with_cause(&mut self, position: u16, cause: ScrollCause) {
        let before = self.snapshot();
        let max = self.max_offset();
        self.position = position.min(max);
        self.follow = self.sticky && self.position >= max;
        self.emit(before, cause);
    }

    /// Scroll to the top of the content.
    pub fn scroll_to_top(&mut self) {
        let before = self.snapshot();
        self.position = 0;
        // When everything fits there is no meaningful distinction between top
        // and bottom, so keep following the tail.
        self.follow = self.max_offset() == 0;
        self.emit(before, ScrollCause::Programmatic);
    }

    /// Scroll to the bottom (most recent content) and resume following it.
    pub fn scroll_to_bottom(&mut self) {
        let before = self.snapshot();
        self.position = self.max_offset();
        self.follow = true;
        self.emit(before, ScrollCause::Programmatic);
    }

    /// Ensure `row` is positioned according to `align`.
    ///
    /// `row` is an absolute content row (0-based). Rows past the end are
    /// clamped to the last row. With [`ScrollAlign::Nearest`], the view does
    /// not move if the row is already fully visible.
    pub fn ensure_visible(&mut self, row: u16, align: ScrollAlign) {
        if self.viewport_height == 0 || self.content_height == 0 {
            // Nothing is rendered yet; the next layout pass will place the
            // view at the bottom because follow mode starts enabled.
            return;
        }

        let last_row = self.content_height.saturating_sub(1);
        let row = row.min(last_row);
        let viewport = self.viewport_height;

        let target = match align {
            ScrollAlign::Start => row,
            ScrollAlign::Center => row.saturating_sub(viewport / 2),
            ScrollAlign::End => row.saturating_add(1).saturating_sub(viewport),
            ScrollAlign::Nearest => {
                if row < self.position {
                    row
                } else if row >= self.position.saturating_add(viewport) {
                    row.saturating_add(1).saturating_sub(viewport)
                } else {
                    return;
                }
            }
        };

        self.scroll_to_with_cause(target, ScrollCause::Programmatic);
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            position: self.position,
            content_height: self.content_height,
            viewport_height: self.viewport_height,
            follow: self.follow,
        }
    }

    fn event(&self, cause: ScrollCause) -> ScrollEvent {
        ScrollEvent {
            position: self.position,
            offset: self.offset(),
            max_offset: self.max_offset(),
            content_height: self.content_height,
            viewport_height: self.viewport_height,
            following: self.follow,
            cause,
        }
    }

    fn emit(&mut self, before: Snapshot, cause: ScrollCause) {
        if before == self.snapshot() {
            return;
        }
        let event = self.event(cause);
        if let Some(callback) = self.on_scroll.as_mut() {
            callback(&event);
        }
    }

    /// Update layout state and reconcile the scroll position.
    ///
    /// Follow mode pins the view to the new bottom. Paused follow mode keeps
    /// the first visible row anchored, which is the behavior users expect when
    /// reading history while new messages arrive.
    fn update_layout(&mut self, content_height: u16, viewport_height: u16) {
        let before = self.snapshot();
        self.content_height = content_height;
        self.viewport_height = viewport_height;

        let max = self.max_offset();
        if self.follow {
            self.position = max;
        } else {
            self.position = self.position.min(max);
            // If shrinking content moved us back to the bottom, follow mode
            // can resume (unless the caller disabled sticky behavior).
            if self.sticky && self.position >= max {
                self.follow = true;
            }
        }

        self.emit(before, ScrollCause::Content);
    }

    /// Render the scroll box with the given scrollable content.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer, content: &dyn Scrollable) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        // Check if scrollbar is needed at full width first
        let full_height = content.content_height(area.width);
        let needs_scrollbar = full_height > area.height;

        // Only reserve the scrollbar column when content actually overflows
        let content_width = if needs_scrollbar {
            area.width.saturating_sub(SCROLLBAR_WIDTH)
        } else {
            area.width
        };
        let content_area = Rect::new(area.x, area.y, content_width, area.height);

        // Recompute height at actual content width (may differ when scrollbar steals a column)
        let content_height = if needs_scrollbar {
            content.content_height(content_width)
        } else {
            full_height
        };
        self.update_layout(content_height, area.height);

        // Render content
        content.render_scrolled(content_area, buf, self.offset());

        // Render scrollbar
        if needs_scrollbar {
            let scrollbar = Scrollbar::new(content_height, area.height, self.position);
            let sb_area = Rect::new(area.x + content_width, area.y, SCROLLBAR_WIDTH, area.height);
            scrollbar.render(sb_area, buf);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    struct DummyContent {
        height: u16,
    }

    impl Scrollable for DummyContent {
        fn content_height(&self, _width: u16) -> u16 {
            self.height
        }

        fn render_scrolled(&self, _area: Rect, _buf: &mut Buffer, _scroll_offset: u16) {}
    }

    /// Build a `ScrollBox` with a resolved layout, positioned at the bottom.
    fn laid_out(content_height: u16, viewport_height: u16) -> ScrollBox {
        let mut sb = ScrollBox::new();
        sb.content_height = content_height;
        sb.viewport_height = viewport_height;
        sb.position = sb.max_offset();
        sb.follow = true;
        sb
    }

    fn render_height(sb: &mut ScrollBox, height: u16) {
        let area = Rect::new(0, 0, 20, height);
        let mut buf = Buffer::empty(area);
        sb.render(area, &mut buf, &DummyContent { height });
    }

    fn event_log(sb: &mut ScrollBox) -> Rc<RefCell<Vec<ScrollEvent>>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&events);
        sb.set_on_scroll(move |event| sink.borrow_mut().push(*event));
        events
    }

    #[test]
    fn scroll_clamps_to_max() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(200);
        assert_eq!(sb.position(), 0);
        assert_eq!(sb.offset(), 80);
    }

    #[test]
    fn scroll_up_saturates_at_top() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(200);
        sb.scroll_up(10);
        assert_eq!(sb.position(), 0);
    }

    #[test]
    fn scroll_down_clamps_to_zero_offset() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(10);
        sb.scroll_down(100);
        assert_eq!(sb.position(), 80);
        assert_eq!(sb.offset(), 0);
        assert!(sb.is_at_bottom());
    }

    #[test]
    fn scroll_down_clamps_at_bottom() {
        let mut sb = ScrollBox::new();
        sb.content_height = 100;
        sb.viewport_height = 20;
        sb.position = 50;
        sb.scroll_down(1000);
        assert_eq!(sb.position(), 80);
        assert_eq!(sb.offset(), 0);
    }

    #[test]
    fn scroll_by_moves_in_both_directions() {
        let mut sb = laid_out(100, 20);
        sb.scroll_by(-15);
        assert_eq!(sb.position(), 65);
        assert!(!sb.is_following());

        sb.scroll_by(15);
        assert_eq!(sb.position(), 80);
        assert!(sb.is_following());
    }

    #[test]
    fn scroll_by_clamps_extreme_deltas() {
        let mut sb = laid_out(100, 20);
        sb.scroll_by(i32::MIN);
        assert_eq!(sb.position(), 0);
        assert!(!sb.is_following());

        sb.scroll_by(i32::MAX);
        assert_eq!(sb.position(), 80);
        assert!(sb.is_following());
    }

    #[test]
    fn scroll_by_zero_is_a_no_op() {
        let mut sb = laid_out(100, 20);
        let events = event_log(&mut sb);
        sb.scroll_by(0);
        assert_eq!(sb.position(), 80);
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn scrolling_up_pauses_follow_and_bottom_resumes_it() {
        let mut sb = laid_out(100, 20);
        assert!(sb.is_following());

        sb.scroll_up(5);
        assert!(!sb.is_following());
        assert_eq!(sb.position(), 75);

        sb.scroll_down(100);
        assert!(sb.is_following());
        assert!(sb.is_at_bottom());
    }

    #[test]
    fn page_up_scrolls_half_viewport() {
        let mut sb = laid_out(100, 20);
        sb.page_up();
        assert_eq!(sb.position(), 70);
    }

    #[test]
    fn page_down_scrolls_half_viewport() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(30);
        sb.page_down();
        assert_eq!(sb.position(), 60);
    }

    #[test]
    fn page_scroll_uses_at_least_one_row() {
        let mut sb = laid_out(100, 0);
        sb.position = 50;
        sb.page_up();
        assert_eq!(sb.position(), 49);
    }

    #[test]
    fn scroll_to_bottom_restores_follow() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(30);
        sb.scroll_to_bottom();
        assert_eq!(sb.position(), 80);
        assert!(sb.is_following());
    }

    #[test]
    fn scroll_to_clamps_and_updates_follow() {
        let mut sb = laid_out(100, 20);

        sb.scroll_to(10);
        assert_eq!(sb.position(), 10);
        assert!(!sb.is_following());

        sb.scroll_to(10_000);
        assert_eq!(sb.position(), 80);
        assert!(sb.is_following());
    }

    #[test]
    fn scroll_to_top_pauses_follow_when_content_overflows() {
        let mut sb = laid_out(100, 20);
        sb.scroll_to_top();
        assert_eq!(sb.position(), 0);
        assert!(!sb.is_following());
        assert!(sb.is_at_top());
    }

    #[test]
    fn scroll_to_top_keeps_follow_when_content_fits() {
        let mut sb = laid_out(10, 20);
        sb.scroll_to_top();
        assert!(sb.is_following());
        assert!(sb.is_at_bottom());
    }

    #[test]
    fn content_growth_while_following_stays_at_bottom() {
        let mut sb = laid_out(100, 20);
        sb.content_height = 120;
        sb.update_layout(120, 20);
        assert_eq!(sb.position(), 100);
        assert_eq!(sb.offset(), 0);
        assert!(sb.is_following());
    }

    #[test]
    fn content_growth_while_scrolled_up_keeps_row_anchored() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(30);
        assert_eq!(sb.position(), 50);

        sb.update_layout(140, 20);
        assert_eq!(sb.position(), 50);
        assert_eq!(sb.offset(), 70);
        assert!(!sb.is_following());
    }

    #[test]
    fn content_shrink_clamps_and_resumes_follow() {
        let mut sb = laid_out(140, 20);
        sb.scroll_up(10);
        assert_eq!(sb.position(), 110);
        sb.update_layout(50, 20);
        assert_eq!(sb.position(), 30);
        assert!(sb.is_following());
        assert!(sb.is_at_bottom());
    }

    #[test]
    fn sticky_can_be_disabled() {
        let mut sb = laid_out(100, 20);
        assert!(sb.is_sticky());

        sb.set_sticky(false);
        assert!(!sb.is_following());
        assert!(!sb.is_sticky());

        // At the bottom, but content growth no longer follows.
        sb.update_layout(120, 20);
        assert_eq!(sb.position(), 80);
        assert!(!sb.is_following());

        // Even scrolling down does not re-enable follow mode.
        sb.scroll_down(100);
        assert_eq!(sb.position(), 100);
        assert!(!sb.is_following());

        sb.set_sticky(true);
        assert!(sb.is_following());
    }

    #[test]
    fn set_follow_pins_and_pauses() {
        let mut sb = laid_out(100, 20);
        sb.scroll_to(0);
        assert!(!sb.is_following());

        sb.set_follow(true);
        assert_eq!(sb.position(), 80);
        assert!(sb.is_following());

        sb.set_follow(false);
        assert_eq!(sb.position(), 80);
        assert!(!sb.is_following());
    }

    #[test]
    fn ensure_visible_start_center_end() {
        let mut sb = laid_out(100, 10);
        sb.scroll_to(0);

        sb.ensure_visible(50, ScrollAlign::Start);
        assert_eq!(sb.position(), 50);

        sb.ensure_visible(50, ScrollAlign::Center);
        assert_eq!(sb.position(), 45);

        sb.ensure_visible(50, ScrollAlign::End);
        assert_eq!(sb.position(), 41);
    }

    #[test]
    fn ensure_visible_nearest_is_a_no_op_when_visible() {
        let mut sb = laid_out(100, 10);
        sb.scroll_to(40); // visible rows 40..=49
        let events = event_log(&mut sb);
        let count_before = events.borrow().len();

        sb.ensure_visible(45, ScrollAlign::Nearest);
        assert_eq!(sb.position(), 40);
        assert_eq!(events.borrow().len(), count_before);
    }

    #[test]
    fn ensure_visible_nearest_scrolls_minimally() {
        let mut sb = laid_out(100, 10);
        sb.scroll_to(40);

        sb.ensure_visible(20, ScrollAlign::Nearest);
        assert_eq!(sb.position(), 20);

        sb.ensure_visible(55, ScrollAlign::Nearest);
        assert_eq!(sb.position(), 46);
    }

    #[test]
    fn ensure_visible_clamps_past_end() {
        let mut sb = laid_out(100, 10);
        sb.scroll_to(0);
        sb.ensure_visible(10_000, ScrollAlign::Start);
        assert_eq!(sb.position(), 90);
    }

    #[test]
    fn ensure_visible_does_nothing_before_layout() {
        let mut sb = ScrollBox::new();
        let events = event_log(&mut sb);
        sb.ensure_visible(10, ScrollAlign::Start);
        assert_eq!(sb.position(), 0);
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn render_updates_state() {
        let mut sb = ScrollBox::new();
        let content = DummyContent { height: 50 };
        let area = Rect::new(0, 0, 20, 10);
        let mut buf = Buffer::empty(area);
        sb.render(area, &mut buf, &content);
        assert_eq!(sb.content_height(), 50);
        assert_eq!(sb.viewport_height(), 10);
        assert_eq!(sb.position(), 40);
        assert!(sb.is_following());
    }

    #[test]
    fn render_with_zero_area_does_not_change_state() {
        for area in [
            Rect::new(0, 0, 0, 0),
            Rect::new(0, 0, 0, 10),
            Rect::new(0, 0, 20, 0),
        ] {
            let mut sb = laid_out(100, 20);
            sb.scroll_up(10);
            let events = event_log(&mut sb);
            let mut buf = Buffer::empty(Rect::new(0, 0, 20, 10));
            sb.render(area, &mut buf, &DummyContent { height: 100 });
            assert_eq!(sb.content_height(), 100);
            assert_eq!(sb.viewport_height(), 20);
            assert_eq!(sb.position(), 70);
            assert!(events.borrow().is_empty());
        }
    }

    #[test]
    fn render_emits_one_content_event_when_layout_changes() {
        let mut sb = ScrollBox::new();
        let events = event_log(&mut sb);
        render_height(&mut sb, 10);
        assert_eq!(events.borrow().len(), 1);
        if let Some(event) = events.borrow().last() {
            assert_eq!(event.cause, ScrollCause::Content);
            assert_eq!(event.position, 0);
            assert_eq!(event.max_offset, 0);
        }

        // Same layout again: no duplicate event.
        render_height(&mut sb, 10);
        assert_eq!(events.borrow().len(), 1);
    }

    #[test]
    fn event_reports_position_max_and_cause() {
        let mut sb = laid_out(100, 20);
        let events = event_log(&mut sb);

        sb.scroll_to(10);
        assert_eq!(events.borrow().len(), 1);
        if let Some(event) = events.borrow().last() {
            assert_eq!(event.cause, ScrollCause::Programmatic);
            assert_eq!(event.position, 10);
            assert_eq!(event.offset, 70);
            assert_eq!(event.max_offset, 80);
            assert_eq!(event.content_height, 100);
            assert_eq!(event.viewport_height, 20);
            assert!(!event.following);
        }

        sb.scroll_up(5);
        assert_eq!(events.borrow().len(), 2);
        if let Some(event) = events.borrow().last() {
            assert_eq!(event.cause, ScrollCause::User);
            assert_eq!(event.position, 5);
            assert_eq!(event.offset, 75);
        }
    }

    #[test]
    fn no_event_when_nothing_changes() {
        let mut sb = laid_out(100, 20);
        let events = event_log(&mut sb);

        sb.scroll_up(0);
        sb.scroll_down(0);
        sb.scroll_to(sb.position());
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn event_order_user_then_content() {
        let mut sb = laid_out(100, 20);
        let events = event_log(&mut sb);

        sb.scroll_up(10);
        sb.update_layout(120, 20);

        let events = events.borrow();
        assert_eq!(events.len(), 2);
        let causes: Vec<ScrollCause> = events.iter().map(|event| event.cause).collect();
        assert_eq!(causes, vec![ScrollCause::User, ScrollCause::Content]);
        assert_eq!(events[1].position, 70);
    }

    #[test]
    fn callback_replacement_and_clear() {
        let mut sb = laid_out(100, 20);

        let first = event_log(&mut sb);
        sb.scroll_up(1);
        assert_eq!(first.borrow().len(), 1);

        let second = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&second);
        sb.set_on_scroll(move |event| sink.borrow_mut().push(*event));
        sb.scroll_up(1);
        assert_eq!(first.borrow().len(), 1);
        assert_eq!(second.borrow().len(), 1);

        sb.clear_on_scroll();
        sb.scroll_up(1);
        assert_eq!(second.borrow().len(), 1);
    }

    #[test]
    fn viewport_resize_keeps_anchored_position() {
        let mut sb = laid_out(100, 20);
        sb.scroll_up(30);
        assert_eq!(sb.position(), 50);

        sb.update_layout(100, 30);
        assert_eq!(sb.position(), 50);
        assert!(!sb.is_following());
    }

    #[test]
    fn resize_while_following_stays_at_bottom() {
        let mut sb = laid_out(100, 20);
        sb.update_layout(100, 30);
        assert_eq!(sb.position(), 70);
        assert!(sb.is_at_bottom());
    }
}
