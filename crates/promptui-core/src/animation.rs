//! Shared animation clock for widgets.
//!
//! Applications own a single [`AnimationSystem`] and pass the [`Tick`] it
//! produces to every animated widget. This keeps all widgets on one timeline
//! instead of letting each widget read [`Instant::now`] independently and
//! drift apart.
//!
//! # Example
//!
//! ```
//! use std::time::{Duration, Instant};
//!
//! use promptui_core::animation::AnimationSystem;
//! use promptui_core::widgets::spinner::{Spinner, SpinnerStyle};
//!
//! let start = Instant::now();
//! let mut clock = AnimationSystem::starting_at(start);
//! let mut spinner = Spinner::new(SpinnerStyle::BREATHING_DOT);
//! spinner.start();
//!
//! // Advance eleven frames of 120 ms each: 1320 ms.
//! let tick = clock.advance(Duration::from_millis(1320));
//! assert!(spinner.advance(&tick));
//!
//! // BREATHING_DOT has eight frames, so eleven steps wrap to frame 3.
//! assert_eq!(spinner.frame(), "●");
//! ```

use std::time::{Duration, Instant};

/// A snapshot of the application's shared animation clock.
///
/// A tick is produced by [`AnimationSystem`] and handed to widgets through
/// their `advance` methods. It is cheap to copy, so the same value can be
/// passed to every animated widget in a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Tick {
    elapsed: Duration,
    delta: Duration,
    frame: u64,
}

impl Tick {
    /// A tick at the very start of a clock.
    pub const ZERO: Self = Self {
        elapsed: Duration::ZERO,
        delta: Duration::ZERO,
        frame: 0,
    };

    /// Construct a tick from its parts.
    ///
    /// This is primarily useful for tests and for adapters around another
    /// clock. Normal applications obtain ticks from [`AnimationSystem`].
    pub const fn new(elapsed: Duration, delta: Duration, frame: u64) -> Self {
        Self {
            elapsed,
            delta,
            frame,
        }
    }

    /// Total time since the clock started.
    pub const fn elapsed(&self) -> Duration {
        self.elapsed
    }

    /// Time since the previous tick.
    ///
    /// This is zero for a repeated or ignored tick.
    pub const fn delta(&self) -> Duration {
        self.delta
    }

    /// Monotonically increasing frame number.
    ///
    /// The frame only changes when time actually advances, which makes ticks
    /// safe to pass to several widgets in one render pass.
    pub const fn frame(&self) -> u64 {
        self.frame
    }

    /// Whether this tick carries no elapsed time.
    pub const fn is_empty(&self) -> bool {
        self.delta.is_zero()
    }
}

/// An application-owned clock shared by all animated widgets.
///
/// The clock is explicit: it never starts a background thread and never reads
/// the wall clock unless you call [`tick`](Self::tick). Tests can feed exact
/// instants with [`tick_at`](Self::tick_at) or durations with
/// [`advance`](Self::advance).
///
/// Time is monotonic. A timestamp before the previous tick is ignored, and
/// ticking at the exact same instant produces a zero-delta tick without
/// changing the frame number.
#[derive(Debug, Clone)]
pub struct AnimationSystem {
    last: Instant,
    elapsed: Duration,
    delta: Duration,
    frame: u64,
    paused: bool,
}

impl AnimationSystem {
    /// Create a clock starting at the current instant.
    pub fn new() -> Self {
        Self::starting_at(Instant::now())
    }

    /// Create a clock whose timeline starts at `now`.
    ///
    /// Use this in tests with a controlled [`Instant`], or when starting an
    /// animation at a known point in a larger simulation.
    pub fn starting_at(now: Instant) -> Self {
        Self {
            last: now,
            elapsed: Duration::ZERO,
            delta: Duration::ZERO,
            frame: 0,
            paused: false,
        }
    }

    /// Advance to the current wall-clock instant.
    ///
    /// See [`tick_at`](Self::tick_at) for the exact advancement rules.
    pub fn tick(&mut self) -> Tick {
        self.tick_at(Instant::now())
    }

    /// Advance to `now` and return the resulting tick.
    ///
    /// If `now` is not after the previous tick, nothing advances and the
    /// returned tick has a zero delta and the previous frame number. While the
    /// clock is [paused](Self::pause), ticks are also ignored.
    pub fn tick_at(&mut self, now: Instant) -> Tick {
        if self.paused || now <= self.last {
            return Tick::new(self.elapsed, Duration::ZERO, self.frame);
        }

        let delta = now.duration_since(self.last);
        self.last = now;
        self.elapsed = self.elapsed.saturating_add(delta);
        self.delta = delta;
        self.frame = self.frame.saturating_add(1);
        self.current()
    }

    /// Advance the clock by an explicit duration.
    ///
    /// This is the deterministic counterpart to [`tick`](Self::tick). A zero
    /// duration does not create a frame, and advancing a paused clock is
    /// ignored.
    pub fn advance(&mut self, delta: Duration) -> Tick {
        if self.paused || delta.is_zero() {
            return Tick::new(self.elapsed, Duration::ZERO, self.frame);
        }

        self.elapsed = self.elapsed.saturating_add(delta);
        self.delta = delta;
        self.frame = self.frame.saturating_add(1);
        self.last = self.last.checked_add(delta).unwrap_or(self.last);
        self.current()
    }

    /// The most recent tick without advancing the clock.
    pub fn current(&self) -> Tick {
        Tick::new(self.elapsed, self.delta, self.frame)
    }

    /// Freeze the clock.
    ///
    /// Widgets that receive ticks while the clock is paused see no time pass.
    /// Paused wall-clock time is skipped when the clock resumes.
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resume the clock at the current wall-clock instant.
    pub fn resume(&mut self) {
        self.resume_at(Instant::now());
    }

    /// Resume the clock at `now`, discarding time spent paused.
    pub fn resume_at(&mut self, now: Instant) {
        if now > self.last {
            self.last = now;
        }
        self.delta = Duration::ZERO;
        self.paused = false;
    }

    /// Whether the clock is paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Total time advanced since the clock started or was last reset.
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    /// The current frame number.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The delta carried by the most recent tick.
    pub fn delta(&self) -> Duration {
        self.delta
    }

    /// Restart the clock at the current instant.
    pub fn reset(&mut self) {
        self.reset_at(Instant::now());
    }

    /// Restart the clock with `now` as its origin.
    ///
    /// Elapsed time, delta and frame number are cleared. The paused state is
    /// preserved; call [`resume`](Self::resume) separately if needed.
    pub fn reset_at(&mut self, now: Instant) {
        self.last = now;
        self.elapsed = Duration::ZERO;
        self.delta = Duration::ZERO;
        self.frame = 0;
    }
}

impl Default for AnimationSystem {
    fn default() -> Self {
        Self::new()
    }
}

/// A widget that can be driven by a shared [`Tick`].
///
/// Implementations must be no-ops when the widget is not running. The return
/// value is `true` only when the visible output changed.
pub trait Animated {
    /// Advance the widget to `tick`.
    ///
    /// Returns `true` if the widget's rendered state changed.
    fn advance(&mut self, tick: &Tick) -> bool;

    /// Whether the widget currently accepts time from the clock.
    fn is_running(&self) -> bool;
}

/// Split `total` into whole `interval` steps and a remainder.
///
/// A zero interval treats any non-zero `total` as a single step. The
/// remainder can be carried into the next update so that stepping stays
/// exact over many frames.
pub(crate) fn split_duration(total: Duration, interval: Duration) -> (u64, Duration) {
    if total.is_zero() {
        return (0, Duration::ZERO);
    }
    if interval.is_zero() {
        return (1, Duration::ZERO);
    }

    let total_nanos = total.as_nanos();
    let interval_nanos = interval.as_nanos();
    let steps = u64::try_from(total_nanos / interval_nanos).unwrap_or(u64::MAX);
    let remainder_nanos = total_nanos % interval_nanos;
    let remainder = u64::try_from(remainder_nanos)
        .map(Duration::from_nanos)
        .unwrap_or(Duration::ZERO);

    (steps, remainder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn millis(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn starts_at_zero() {
        let start = Instant::now();
        let clock = AnimationSystem::starting_at(start);

        assert_eq!(clock.elapsed(), Duration::ZERO);
        assert_eq!(clock.delta(), Duration::ZERO);
        assert_eq!(clock.frame(), 0);
        assert_eq!(clock.current(), Tick::ZERO);
        assert!(!clock.is_paused());
    }

    #[test]
    fn tick_at_is_deterministic() {
        let start = Instant::now();
        let mut clock = AnimationSystem::starting_at(start);

        let first = clock.tick_at(start + millis(16));
        assert_eq!(first.elapsed(), millis(16));
        assert_eq!(first.delta(), millis(16));
        assert_eq!(first.frame(), 1);

        let second = clock.tick_at(start + millis(40));
        assert_eq!(second.elapsed(), millis(40));
        assert_eq!(second.delta(), millis(24));
        assert_eq!(second.frame(), 2);
    }

    #[test]
    fn duplicate_tick_does_not_advance() {
        let start = Instant::now();
        let mut clock = AnimationSystem::starting_at(start);
        let first = clock.tick_at(start + millis(10));

        let duplicate = clock.tick_at(start + millis(10));
        assert!(duplicate.is_empty());
        assert_eq!(duplicate.elapsed(), first.elapsed());
        assert_eq!(duplicate.frame(), first.frame());
        assert_eq!(clock.frame(), 1);
    }

    #[test]
    fn backwards_tick_is_ignored() {
        let start = Instant::now();
        let mut clock = AnimationSystem::starting_at(start);
        let first = clock.tick_at(start + millis(50));

        let backwards = clock.tick_at(start + millis(10));
        assert!(backwards.is_empty());
        assert_eq!(backwards.elapsed(), first.elapsed());
        assert_eq!(backwards.frame(), first.frame());

        // Time resumes from the previous high-water mark.
        let next = clock.tick_at(start + millis(70));
        assert_eq!(next.delta(), millis(20));
        assert_eq!(next.elapsed(), millis(70));
        assert_eq!(next.frame(), 2);
    }

    #[test]
    fn advance_accumulates() {
        let mut clock = AnimationSystem::new();

        let first = clock.advance(millis(5));
        assert_eq!(first.elapsed(), millis(5));
        assert_eq!(first.delta(), millis(5));
        assert_eq!(first.frame(), 1);

        let second = clock.advance(millis(7));
        assert_eq!(second.elapsed(), millis(12));
        assert_eq!(second.delta(), millis(7));
        assert_eq!(second.frame(), 2);
        assert_eq!(clock.elapsed(), millis(12));
        assert_eq!(clock.delta(), millis(7));
    }

    #[test]
    fn zero_advance_is_a_no_op() {
        let mut clock = AnimationSystem::new();
        clock.advance(millis(5));

        let tick = clock.advance(Duration::ZERO);
        assert!(tick.is_empty());
        assert_eq!(tick.frame(), 1);
        assert_eq!(clock.frame(), 1);
        assert_eq!(clock.elapsed(), millis(5));
    }

    #[test]
    fn pause_freezes_and_resume_skips_paused_time() {
        let start = Instant::now();
        let mut clock = AnimationSystem::starting_at(start);
        clock.tick_at(start + millis(10));

        clock.pause();
        assert!(clock.is_paused());
        let paused = clock.tick_at(start + millis(100));
        assert!(paused.is_empty());
        assert_eq!(paused.frame(), 1);
        assert_eq!(clock.elapsed(), millis(10));

        // Advancing while paused is also ignored.
        let advanced = clock.advance(millis(100));
        assert!(advanced.is_empty());
        assert_eq!(clock.elapsed(), millis(10));

        clock.resume_at(start + millis(100));
        assert!(!clock.is_paused());
        let resumed = clock.tick_at(start + millis(125));
        assert_eq!(resumed.delta(), millis(25));
        assert_eq!(resumed.elapsed(), millis(35));
        assert_eq!(resumed.frame(), 2);
    }

    #[test]
    fn reset_clears_time_and_frames() {
        let start = Instant::now();
        let mut clock = AnimationSystem::starting_at(start);
        clock.tick_at(start + millis(100));
        clock.tick_at(start + millis(150));

        clock.reset_at(start + millis(200));
        assert_eq!(clock.elapsed(), Duration::ZERO);
        assert_eq!(clock.delta(), Duration::ZERO);
        assert_eq!(clock.frame(), 0);

        let next = clock.tick_at(start + millis(210));
        assert_eq!(next.delta(), millis(10));
        assert_eq!(next.elapsed(), millis(10));
        assert_eq!(next.frame(), 1);
    }

    #[test]
    fn reset_preserves_pause_state() {
        let mut clock = AnimationSystem::new();
        clock.pause();
        clock.reset();

        assert!(clock.is_paused());
        assert!(clock.tick().is_empty());
        assert_eq!(clock.frame(), 0);
    }

    #[test]
    fn tick_carries_elapsed_and_frame_metadata() {
        let tick = Tick::new(millis(30), millis(10), 7);
        assert_eq!(tick.elapsed(), millis(30));
        assert_eq!(tick.delta(), millis(10));
        assert_eq!(tick.frame(), 7);
        assert!(!tick.is_empty());
        assert_eq!(Tick::default(), Tick::ZERO);
    }

    #[test]
    fn split_duration_carries_remainder() {
        let (steps, remainder) = split_duration(millis(200), millis(120));
        assert_eq!(steps, 1);
        assert_eq!(remainder, millis(80));

        let (steps, remainder) = split_duration(millis(240), millis(120));
        assert_eq!(steps, 2);
        assert_eq!(remainder, Duration::ZERO);

        let (steps, remainder) = split_duration(millis(10), millis(120));
        assert_eq!(steps, 0);
        assert_eq!(remainder, millis(10));
    }

    #[test]
    fn split_duration_handles_zero_values() {
        assert_eq!(
            split_duration(Duration::ZERO, millis(120)),
            (0, Duration::ZERO)
        );
        assert_eq!(
            split_duration(millis(1), Duration::ZERO),
            (1, Duration::ZERO)
        );
    }

    #[test]
    fn multiple_widgets_share_one_tick() {
        use crate::theme::Theme;
        use crate::widgets::spinner::{Spinner, SpinnerStyle};
        use crate::widgets::streaming_text::StreamingText;

        let start = Instant::now();
        let mut clock = AnimationSystem::starting_at(start);
        let mut first = Spinner::new(SpinnerStyle::BREATHING_DOT);
        let mut second = Spinner::new(SpinnerStyle::BREATHING_DOT);
        let mut text = StreamingText::new(Theme::default());
        first.start();
        second.start();
        text.push_str("abcdefghijklmnopqrst");

        for _ in 0..4 {
            let next = start + clock.elapsed() + millis(120);
            let tick = clock.tick_at(next);
            assert_eq!(first.is_running(), second.is_running());
            assert!(first.advance(&tick));
            assert!(second.advance(&tick));
            text.advance(&tick);
            assert_eq!(first.frame(), second.frame());
        }

        assert_eq!(first.frame(), "◉");
        assert_eq!(second.frame(), "◉");
        assert_eq!(text.revealed_text(), "abcdefghijklmnopqrst");
        assert_eq!(clock.frame(), 4);
    }
}
