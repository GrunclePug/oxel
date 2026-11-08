//! Seeded light flicker (SPEC 9.7): value noise over ticks, the same on every run.

use oxel_asset::format::Flicker;

use crate::Rng;
use crate::sim::{TICK_DT, Tick};

/// The intensity multiplier of a flickering light at `tick`: between
/// `1 - depth` and 1, wandering smoothly through a new random level
/// `hz` times a second.
pub fn flicker(f: &Flicker, tick: Tick) -> f32 {
    // Ticks stay far below 2^53, so the conversion is exact.
    let t = tick.0 as f64 * TICK_DT * f64::from(f.hz);
    let k = libm::floor(t);
    let s = t - k;
    let s = s * s * (3.0 - 2.0 * s);
    // t is non-negative and finite, so k fits.
    let knot = k as u64;
    let level = |k: u64| Rng::with_stream(f.seed, k).unit_f64();
    let noise = level(knot) + (level(knot + 1) - level(knot)) * s;
    // In [0, 1]; f32 holds it to far finer than a colour step.
    (1.0 - f64::from(f.depth) * noise) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const TORCH: Flicker = Flicker {
        hz: 10.0,
        depth: 0.25,
        seed: 7,
    };

    #[test]
    fn stays_in_range_and_moves() {
        let values: Vec<f32> = (0..600).map(|t| flicker(&TORCH, Tick(t))).collect();
        assert!(values.iter().all(|v| (0.75..=1.0).contains(v)), "range");
        let (lo, hi) = values
            .iter()
            .fold((1.0f32, 0.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(hi - lo > 0.15, "it flickers: {lo}..{hi}");
        // Smooth: one tick never jumps more than a level change spread over 6 ticks allows.
        assert!(
            values
                .windows(2)
                .all(|w| (w[0] - w[1]).abs() < 0.25 / 6.0 * 1.6)
        );
    }

    #[test]
    fn is_seeded_and_repeatable() {
        let a: Vec<f32> = (0..120).map(|t| flicker(&TORCH, Tick(t))).collect();
        let b: Vec<f32> = (0..120).map(|t| flicker(&TORCH, Tick(t))).collect();
        assert_eq!(a, b);
        let other = Flicker { seed: 8, ..TORCH };
        let c: Vec<f32> = (0..120).map(|t| flicker(&other, Tick(t))).collect();
        assert_ne!(a, c);
        let still = Flicker {
            depth: 0.0,
            ..TORCH
        };
        assert!((0..120).all(|t| flicker(&still, Tick(t)) == 1.0));
    }
}
