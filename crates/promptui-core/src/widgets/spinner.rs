use std::time::Duration;

use crate::animation::{Animated, AnimationSystem, Tick, split_duration};

/// A set of frames that define a spinner animation.
#[derive(Debug, Clone)]
pub struct SpinnerStyle {
    /// The display frames cycled in order.
    pub frames: &'static [&'static str],
    /// Time between frame advances.
    pub interval: Duration,
}

impl SpinnerStyle {
    /// Moon waxing and waning. Each frame is emoji + trailing space for alignment.
    pub const MOON_PHASES: Self = Self {
        frames: &["🌑 ", "🌒 ", "🌓 ", "🌔 ", "🌕 ", "🌖 ", "🌗 ", "🌘 "],
        interval: Duration::from_millis(150),
    };

    /// A dot that expands and contracts. 1 cell wide.
    pub const BREATHING_DOT: Self = Self {
        frames: &["·", "∙", "•", "●", "◉", "●", "•", "∙"],
        interval: Duration::from_millis(120),
    };

    /// A sine wave traveling across 3 braille cells. 3 cells wide.
    ///
    /// Uses 4 vertical dot positions (⡀ ⠄ ⠂ ⠁) with 120° phase
    /// offset between adjacent cells.
    pub const WAVE_RIPPLE: Self = Self {
        frames: &["⡀⠂⠂", "⠄⠁⠄", "⠂⠂⡀", "⠁⠄⠄", "⠂⡀⠂", "⠄⠄⠁"],
        interval: Duration::from_millis(100),
    };
}

/// A spinner animation that cycles through frames at a fixed interval.
///
/// Drive a spinner from the application's shared clock so it stays in step
/// with other animated widgets:
///
/// ```
/// use std::time::{Duration, Instant};
///
/// use promptui_core::animation::AnimationSystem;
/// use promptui_core::widgets::spinner::{Spinner, SpinnerStyle};
///
/// let mut clock = AnimationSystem::starting_at(Instant::now());
/// let mut spinner = Spinner::new(SpinnerStyle::BREATHING_DOT);
/// spinner.start();
///
/// assert!(!spinner.advance(&clock.advance(Duration::from_millis(60))));
/// assert!(spinner.advance(&clock.advance(Duration::from_millis(60))));
/// assert_eq!(spinner.frame(), "∙");
/// ```
///
/// The legacy [`tick`](Spinner::tick) method still works, but it owns a
/// private real-time clock and is kept for compatibility. Prefer
/// [`advance`](Spinner::advance) with a shared [`Tick`].
pub struct Spinner {
    style: SpinnerStyle,
    frame: usize,
    /// Time accumulated toward the next frame.
    accumulator: Duration,
    active: bool,
    /// Real-time clock used only by the compatibility [`tick`](Spinner::tick)
    /// method.
    compat: AnimationSystem,
}

impl Spinner {
    pub fn new(style: SpinnerStyle) -> Self {
        Self {
            style,
            frame: 0,
            accumulator: Duration::ZERO,
            active: false,
            compat: AnimationSystem::new(),
        }
    }

    /// Start the spinner, resetting to frame 0.
    pub fn start(&mut self) {
        self.active = true;
        self.reset_animation();
    }

    /// Stop the spinner.
    pub fn stop(&mut self) {
        self.active = false;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Advance the spinner to a shared clock tick.
    ///
    /// Returns `true` when the visible frame changed. Time is accumulated
    /// exactly, so several intervals in one tick advance several frames, and
    /// leftover time is carried into the next tick. Inactive spinners ignore
    /// ticks entirely.
    pub fn advance(&mut self, tick: &Tick) -> bool {
        if !self.active || tick.is_empty() || self.style.frames.is_empty() {
            return false;
        }

        self.accumulator = self.accumulator.saturating_add(tick.delta());
        let (steps, remainder) = split_duration(self.accumulator, self.style.interval);
        self.accumulator = remainder;
        if steps == 0 {
            return false;
        }

        let len = self.style.frames.len();
        let shift = usize::try_from(steps % len as u64).unwrap_or(0);
        if shift == 0 {
            return false;
        }

        self.frame = (self.frame + shift) % len;
        true
    }

    /// Advance using a private real-time clock.
    ///
    /// This compatibility method is equivalent to calling
    /// [`AnimationSystem::tick`] and passing the result to
    /// [`advance`](Spinner::advance). New code should share one
    /// [`AnimationSystem`] between widgets instead.
    pub fn tick(&mut self) -> bool {
        let tick = self.compat.tick();
        self.advance(&tick)
    }

    /// Current frame text. Returns empty string when inactive.
    pub fn frame(&self) -> &str {
        if self.active {
            self.style.frames.get(self.frame).copied().unwrap_or("")
        } else {
            ""
        }
    }

    /// Switch to a different spinner style, resetting the animation.
    pub fn set_style(&mut self, style: SpinnerStyle) {
        self.style = style;
        self.reset_animation();
    }

    fn reset_animation(&mut self) {
        self.frame = 0;
        self.accumulator = Duration::ZERO;
        self.compat = AnimationSystem::new();
    }
}

impl Animated for Spinner {
    fn advance(&mut self, tick: &Tick) -> bool {
        Spinner::advance(self, tick)
    }

    fn is_running(&self) -> bool {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::AnimationSystem;
    use std::time::Instant;

    fn millis(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn tick(delta_ms: u64) -> Tick {
        Tick::new(millis(delta_ms), millis(delta_ms), 1)
    }

    #[test]
    fn breathing_dot_cycles() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();
        assert_eq!(s.frame(), "·");

        assert!(!s.advance(&tick(119)));
        assert_eq!(s.frame(), "·");

        assert!(s.advance(&tick(1)));
        assert_eq!(s.frame(), "∙");
    }

    #[test]
    fn inactive_spinner_returns_empty() {
        let s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        assert!(!s.is_active());
        assert_eq!(s.frame(), "");
        assert!(!s.is_running());
    }

    #[test]
    fn inactive_spinner_does_not_advance() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        assert!(!s.advance(&tick(500)));
        assert_eq!(s.frame(), "");
        assert!(!s.tick());
    }

    #[test]
    fn tick_does_not_advance_too_early() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();
        assert!(!s.tick());
        assert_eq!(s.frame(), "·");
        assert!(!s.advance(&Tick::ZERO));
        assert_eq!(s.frame(), "·");
    }

    #[test]
    fn start_resets_frame() {
        let mut s = Spinner::new(SpinnerStyle::WAVE_RIPPLE);
        s.start();
        assert!(s.advance(&tick(100)));
        assert_eq!(s.frame(), "⠄⠁⠄");
        s.start();
        assert_eq!(s.frame(), "⡀⠂⠂");
    }

    #[test]
    fn stop_freezes_animation() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();
        assert!(s.advance(&tick(120)));
        s.stop();
        assert!(!s.advance(&tick(1000)));
        assert!(!s.tick());
        assert_eq!(s.frame(), "");
        s.start();
        assert_eq!(s.frame(), "·");
    }

    #[test]
    fn wave_ripple_has_six_frames() {
        assert_eq!(SpinnerStyle::WAVE_RIPPLE.frames.len(), 6);
    }

    #[test]
    fn moon_phases_has_eight_frames() {
        assert_eq!(SpinnerStyle::MOON_PHASES.frames.len(), 8);
    }

    #[test]
    fn set_style_resets() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();
        assert!(s.advance(&tick(120)));
        assert_eq!(s.frame(), "∙");
        s.set_style(SpinnerStyle::MOON_PHASES);
        assert_eq!(s.frame(), "🌑 ");
    }

    #[test]
    fn large_delta_skips_frames() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();

        // Three 120 ms intervals in one tick.
        assert!(s.advance(&tick(360)));
        assert_eq!(s.frame(), "●");
    }

    #[test]
    fn leftover_time_is_carried_between_ticks() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();

        assert!(!s.advance(&tick(100)));
        assert!(s.advance(&tick(20)));
        assert_eq!(s.frame(), "∙");

        // No leftover: 119 ms more is still short of the next frame.
        assert!(!s.advance(&tick(119)));
        assert!(s.advance(&tick(1)));
        assert_eq!(s.frame(), "•");
    }

    #[test]
    fn full_cycle_wraps_to_first_frame() {
        let mut s = Spinner::new(SpinnerStyle::BREATHING_DOT);
        s.start();

        // Eight intervals in one tick.
        assert!(!s.advance(&tick(960)));
        assert_eq!(s.frame(), "·");
    }

    #[test]
    fn two_spinners_stay_in_lockstep() {
        let mut clock = AnimationSystem::starting_at(Instant::now());
        let mut first = Spinner::new(SpinnerStyle::MOON_PHASES);
        let mut second = Spinner::new(SpinnerStyle::MOON_PHASES);
        first.start();
        second.start();

        for _ in 0..5 {
            let tick = clock.advance(millis(150));
            assert_eq!(first.advance(&tick), second.advance(&tick));
            assert_eq!(first.frame(), second.frame());
        }
        assert_eq!(first.frame(), "🌖 ");
    }

    #[test]
    fn empty_style_is_safe() {
        let mut s = Spinner::new(SpinnerStyle {
            frames: &[],
            interval: millis(100),
        });
        s.start();
        assert!(!s.advance(&tick(100)));
        assert_eq!(s.frame(), "");
    }

    #[test]
    fn zero_interval_advances_once_per_non_empty_tick() {
        let mut s = Spinner::new(SpinnerStyle {
            frames: &["a", "b"],
            interval: Duration::ZERO,
        });
        s.start();

        assert!(s.advance(&tick(1)));
        assert_eq!(s.frame(), "b");
        assert!(!s.advance(&Tick::ZERO));
        assert!(s.advance(&tick(1)));
        assert_eq!(s.frame(), "a");
    }
}
