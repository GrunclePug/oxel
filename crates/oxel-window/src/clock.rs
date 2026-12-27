//! The windowed loop's fixed-tick clock.

use std::time::Duration;

/// The most ticks one frame runs. A longer stall drops the rest of the backlog,
/// so the game slows down instead of spiralling.
pub const MAX_TICKS_PER_FRAME: u32 = 4;

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Accumulates real time and says how many whole ticks are due.
///
/// Time is kept exactly, in units of 1/(HZ * 10^9) s, so whole ticks never drift.
#[derive(Clone, Debug, Default)]
pub struct Clock<const HZ: u32> {
    // Accumulated time times HZ, in nanoseconds: a tick is due per NANOS_PER_SECOND.
    acc: u128,
}

/// What [`Clock::advance`] says to do this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    /// Ticks to run now.
    pub ticks: u32,
    /// How far past the last tick the frame is, in ticks, from 0 to just under 1.
    pub alpha: f64,
}

impl<const HZ: u32> Clock<HZ> {
    /// Simulated seconds per whole tick.
    pub const STEP: f64 = {
        assert!(HZ > 0);
        1. / HZ as f64
    };

    /// Adds `elapsed` real time and takes the ticks it makes due.
    pub fn advance(&mut self, elapsed: Duration) -> Due {
        const { assert!(HZ > 0) };
        self.acc += elapsed.as_nanos() * u128::from(HZ);
        let due = self.acc / NANOS_PER_SECOND;
        self.acc %= NANOS_PER_SECOND;
        // Past the cap, the backlog is dropped; only the fraction of a tick is kept.
        let ticks = u32::try_from(due)
            .unwrap_or(u32::MAX)
            .min(MAX_TICKS_PER_FRAME);
        // acc < 10^9, which f64 holds exactly.
        let alpha = self.acc as f64 / NANOS_PER_SECOND as f64;
        Due { ticks, alpha }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_chooses_its_rate() {
        let mut clock = Clock::<120>::default();
        assert_eq!(clock.advance(Duration::from_millis(25)).ticks, 3);
        assert_eq!(Clock::<120>::STEP, 1. / 120.);
    }

    #[test]
    fn runs_sixty_ticks_a_second_without_drift() {
        let mut clock = Clock::<60>::default();
        let mut ticks = 0;
        // An awkward frame time: 7 ms, for 60 seconds.
        for _ in 0..(60_000 / 7) {
            ticks += clock.advance(Duration::from_millis(7)).ticks;
        }
        // 8571 frames of 7 ms is 59.997 s: 3599.82 ticks.
        assert_eq!(ticks, 3599);
        let due = clock.advance(Duration::from_millis(3));
        assert_eq!(due.ticks, 1, "the 3600th tick falls due at 60 s");
        assert!(due.alpha < 1e-6, "{}", due.alpha);
    }

    #[test]
    fn alpha_is_the_fraction_of_a_tick() {
        let mut clock = Clock::<60>::default();
        // 25 ms is exactly 1.5 ticks.
        let due = clock.advance(Duration::from_millis(25));
        assert_eq!(due.ticks, 1);
        assert!((due.alpha - 0.5).abs() < 1e-9, "{}", due.alpha);
        let due = clock.advance(Duration::from_millis(25));
        assert_eq!(due.ticks, 2);
        assert!(due.alpha.abs() < 1e-9, "{}", due.alpha);
    }

    #[test]
    fn a_stall_runs_at_most_four_ticks_and_drops_the_rest() {
        let mut clock = Clock::<60>::default();
        let tick = Duration::from_nanos(1_000_000_000 / 60);
        let due = clock.advance(tick * 10 + tick / 4);
        assert_eq!(due.ticks, MAX_TICKS_PER_FRAME);
        assert!((due.alpha - 0.25).abs() < 1e-6, "{}", due.alpha);
        assert_eq!(clock.advance(Duration::ZERO).ticks, 0, "backlog dropped");
        let due = clock.advance(Duration::from_secs(1_000_000));
        assert_eq!(due.ticks, MAX_TICKS_PER_FRAME, "huge stalls don't overflow");
    }
}
