//! Coalescing for mouse-wheel input.
//!
//! A trackpad or a fast wheel can deliver a burst of SGR scroll events,
//! sometimes hundreds in one terminal read. Applying every event separately
//! costs a full redraw per event, which makes scrolling feel laggy. Fold a
//! burst into one signed row delta with [`ScrollAccumulator`], then apply it
//! once with [`ScrollBox::scroll_by`](crate::widgets::scroll_box::ScrollBox::scroll_by).
//!
//! The accumulator has no terminal or widget dependency. The recommended event
//! loop waits for one terminal event, drains any already-queued events in a
//! bounded batch, folds consecutive wheel events into the accumulator, and
//! applies the pending delta once. Commit the pending delta before handling a
//! non-scroll event so a click sees the viewport it pointed at. A wheel burst
//! does not need an immediate frame; let it settle into the next scheduled one.

use crossterm::event::MouseEventKind;

/// Rows moved by one wheel notch.
///
/// One notch usually reports one line; three keeps scrolling from feeling like
/// a crawl.
pub const MOUSE_SCROLL_LINES: i32 = 3;

/// Hard ceiling on the pending delta, independent of the viewport.
///
/// An application can clamp further to a fraction of its viewport before
/// applying the delta. This stops an unbounded burst from growing the
/// accumulator without limit.
pub const MAX_PENDING_SCROLL_ROWS: i32 = 240;

/// How many queued terminal events one loop iteration should consider folding.
///
/// A scroll flood must not starve keys, background work or the frame ticker.
pub const MAX_EVENTS_PER_BATCH: usize = 128;

/// Which way a wheel notch turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelDirection {
    /// Toward older content.
    Up,
    /// Toward newer content.
    Down,
}

impl WheelDirection {
    /// Map a crossterm mouse event kind to a vertical wheel direction.
    ///
    /// Returns `None` for clicks, drags, horizontal scrolling and other mouse
    /// events.
    pub const fn from_mouse_kind(kind: MouseEventKind) -> Option<Self> {
        match kind {
            MouseEventKind::ScrollUp => Some(Self::Up),
            MouseEventKind::ScrollDown => Some(Self::Down),
            _ => None,
        }
    }

    /// Signed row delta for one notch.
    ///
    /// Positive rows move toward newer content (down); negative rows move
    /// toward older content (up), matching
    /// [`ScrollBox::scroll_by`](crate::widgets::scroll_box::ScrollBox::scroll_by).
    pub const fn rows(self) -> i32 {
        match self {
            Self::Up => -MOUSE_SCROLL_LINES,
            Self::Down => MOUSE_SCROLL_LINES,
        }
    }
}

/// A signed row delta with latest-value semantics.
///
/// Positive rows scroll down (toward newer content); negative rows scroll up
/// (toward older content). Opposite directions cancel, so a wheel wobble does
/// not scroll twice.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ScrollAccumulator {
    pending: i32,
}

impl ScrollAccumulator {
    /// Creates an empty accumulator.
    pub const fn new() -> Self {
        Self { pending: 0 }
    }

    /// Folds one wheel notch into the pending delta.
    pub fn wheel(&mut self, direction: WheelDirection) {
        self.push(direction.rows());
    }

    /// Folds a raw signed row delta into the pending delta.
    ///
    /// Positive rows scroll down (toward newer content); negative rows scroll
    /// up (toward older content). The pending delta saturates at
    /// ±[`MAX_PENDING_SCROLL_ROWS`].
    pub fn push(&mut self, rows: i32) {
        self.pending = self
            .pending
            .saturating_add(rows)
            .clamp(-MAX_PENDING_SCROLL_ROWS, MAX_PENDING_SCROLL_ROWS);
    }

    /// The rows waiting to be applied, positive meaning down.
    pub const fn pending(&self) -> i32 {
        self.pending
    }

    /// Whether there is no pending scroll.
    pub const fn is_empty(&self) -> bool {
        self.pending == 0
    }

    /// Discards any pending scroll.
    pub fn clear(&mut self) {
        self.pending = 0;
    }

    /// Takes the pending delta, clamped to `max_rows` in its direction, and
    /// leaves the accumulator empty.
    ///
    /// A burst is one scroll, not a bank for later frames. `max_rows` is
    /// treated as at least one row so a zero-height viewport does not swallow
    /// the gesture entirely.
    pub fn take(&mut self, max_rows: u16) -> i32 {
        let pending = std::mem::take(&mut self.pending);
        let max = i32::from(max_rows.max(1));
        pending.clamp(-max, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_notch_is_three_lines() {
        let mut accumulator = ScrollAccumulator::new();
        accumulator.wheel(WheelDirection::Up);
        assert_eq!(accumulator.pending(), -MOUSE_SCROLL_LINES);
        assert_eq!(accumulator.take(u16::MAX), -MOUSE_SCROLL_LINES);

        accumulator.wheel(WheelDirection::Down);
        assert_eq!(accumulator.pending(), MOUSE_SCROLL_LINES);
    }

    #[test]
    fn a_thousand_notches_clamp_to_the_maximum() {
        let mut accumulator = ScrollAccumulator::new();
        for _ in 0..1000 {
            accumulator.wheel(WheelDirection::Up);
        }
        assert_eq!(accumulator.pending(), -MAX_PENDING_SCROLL_ROWS);

        // The frame clamp is tighter than the bank when the viewport is small.
        assert_eq!(accumulator.take(20), -20);
        assert!(accumulator.is_empty());
    }

    #[test]
    fn opposite_directions_cancel() {
        let mut accumulator = ScrollAccumulator::new();
        accumulator.wheel(WheelDirection::Up);
        accumulator.wheel(WheelDirection::Down);
        assert!(accumulator.is_empty());

        accumulator.wheel(WheelDirection::Down);
        accumulator.wheel(WheelDirection::Up);
        assert!(accumulator.is_empty());

        accumulator.wheel(WheelDirection::Up);
        accumulator.wheel(WheelDirection::Down);
        accumulator.wheel(WheelDirection::Up);
        assert_eq!(accumulator.pending(), -MOUSE_SCROLL_LINES);
    }

    #[test]
    fn one_application_drains_the_accumulator() {
        let mut accumulator = ScrollAccumulator::new();
        for _ in 0..10 {
            accumulator.wheel(WheelDirection::Up);
        }
        for _ in 0..4 {
            accumulator.wheel(WheelDirection::Down);
        }
        assert_eq!(accumulator.pending(), -6 * MOUSE_SCROLL_LINES);

        let applied = accumulator.take(1000);
        assert_eq!(applied, -6 * MOUSE_SCROLL_LINES);
        assert!(accumulator.is_empty());
        assert_eq!(accumulator.take(1000), 0);
    }

    #[test]
    fn take_clamps_in_both_directions() {
        let mut up = ScrollAccumulator::new();
        up.wheel(WheelDirection::Up);
        up.wheel(WheelDirection::Up);
        assert_eq!(up.take(2), -2);

        let mut down = ScrollAccumulator::new();
        down.wheel(WheelDirection::Down);
        down.wheel(WheelDirection::Down);
        assert_eq!(down.take(2), 2);
    }

    #[test]
    fn a_zero_row_limit_still_scrolls_one_row() {
        let mut accumulator = ScrollAccumulator::new();
        accumulator.wheel(WheelDirection::Down);
        assert_eq!(accumulator.take(0), 1);
    }

    #[test]
    fn raw_deltas_saturate_and_cancel() {
        let mut accumulator = ScrollAccumulator::new();
        accumulator.push(i32::MAX);
        assert_eq!(accumulator.pending(), MAX_PENDING_SCROLL_ROWS);
        accumulator.push(-MAX_PENDING_SCROLL_ROWS);
        assert!(accumulator.is_empty());

        accumulator.push(i32::MIN);
        assert_eq!(accumulator.pending(), -MAX_PENDING_SCROLL_ROWS);
        accumulator.clear();
        assert!(accumulator.is_empty());
    }

    #[test]
    fn mouse_kinds_map_only_wheel_events() {
        assert_eq!(
            WheelDirection::from_mouse_kind(MouseEventKind::ScrollUp),
            Some(WheelDirection::Up)
        );
        assert_eq!(
            WheelDirection::from_mouse_kind(MouseEventKind::ScrollDown),
            Some(WheelDirection::Down)
        );
        assert_eq!(WheelDirection::from_mouse_kind(MouseEventKind::Moved), None);
    }
}
