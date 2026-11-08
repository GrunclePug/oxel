//! Seeded random numbers: PCG32 (XSH RR, 64-bit state, 32-bit output).
//!
//! Implemented here rather than taken from a crate so the output sequence is
//! frozen forever; the test vectors at the bottom pin it.

use serde::{Deserialize, Serialize};

const MULTIPLIER: u64 = 6_364_136_223_846_793_005;

/// A PCG32 generator. Each `(seed, stream)` pair gives an independent sequence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    seed: u64,
    stream: u64,
    state: u64,
    inc: u64,
}

impl Rng {
    /// Creates the root generator (stream 0) for `seed`.
    pub fn new(seed: u64) -> Self {
        Self::with_stream(seed, 0)
    }

    /// Creates a generator for `seed` on `stream`, following PCG's reference
    /// `pcg32_srandom_r(seed, stream)`.
    ///
    /// As in the reference, bit 63 of `stream` is ignored. Prefer [`Rng::fork`],
    /// which derives well-spread stream numbers.
    pub fn with_stream(seed: u64, stream: u64) -> Self {
        let mut rng = Self {
            seed,
            stream,
            state: 0,
            inc: (stream << 1) | 1,
        };
        rng.step();
        rng.state = rng.state.wrapping_add(seed);
        rng.step();
        rng
    }

    /// Returns a child generator: stream `id` beneath this generator's stream.
    ///
    /// The child depends only on the seed, this generator's stream and `id`,
    /// not on how far `self` has advanced, so adding a draw in one system never
    /// changes another system's sequence. Different parents or ids give
    /// different streams (`a.fork(1).fork(2)` differs from `a.fork(2)`), and no
    /// fork reproduces its parent.
    pub fn fork(&self, id: u64) -> Self {
        let child = splitmix64(splitmix64(self.stream) ^ id);
        // Keep stream 0 for roots; a collision here has probability 2^-63.
        let child = if child & !(1 << 63) == 0 { 1 } else { child };
        Self::with_stream(self.seed, child)
    }

    /// The seed this generator was created from.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(MULTIPLIER).wrapping_add(self.inc);
    }

    /// Returns the next 32 random bits.
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.step();
        // The truncating casts are the PCG output function.
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    /// Returns the next 64 random bits (two outputs, high word first).
    pub fn next_u64(&mut self) -> u64 {
        let hi = u64::from(self.next_u32());
        let lo = u64::from(self.next_u32());
        (hi << 32) | lo
    }

    /// Returns a uniform integer in `0..bound`, without modulo bias.
    ///
    /// # Panics
    ///
    /// Panics if `bound` is 0.
    pub fn below(&mut self, bound: u32) -> u32 {
        assert!(bound > 0, "Rng::below needs a bound above 0");
        // PCG's reference bounded_rand: reject the low values that would bias the modulo.
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let r = self.next_u32();
            if r >= threshold {
                return r % bound;
            }
        }
    }

    /// Returns a uniform integer in `lo..=hi`.
    ///
    /// # Panics
    ///
    /// Panics if `lo > hi` or the range spans all of `i32`.
    pub fn range_i32(&mut self, lo: i32, hi: i32) -> i32 {
        assert!(lo <= hi, "Rng::range_i32 needs lo <= hi");
        let span = u32::try_from(i64::from(hi) - i64::from(lo) + 1)
            .expect("range_i32 span fits in u32 below the full i32 range");
        let offset = i64::from(self.below(span));
        i32::try_from(i64::from(lo) + offset).expect("lo + offset stays within lo..=hi")
    }

    /// Returns a uniform float in `[0, 1)` with 53 random bits.
    pub fn unit_f64(&mut self) -> f64 {
        // 2^53 values spaced 2^-53 apart; both conversions are exact.
        let bits = self.next_u64() >> 11;
        let scale = 1.0 / 9_007_199_254_740_992.0;
        f64::from(u32::try_from(bits >> 21).expect("53 - 21 = 32 bits")) * 2_097_152.0 * scale
            + f64::from(u32::try_from(bits & 0x1f_ffff).expect("21 bits")) * scale
    }

    /// Returns a uniform float from `lo` to `hi`. Rounding can return exactly
    /// `hi` when the range is only a few ULPs wide.
    pub fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit_f64()
    }

    /// Returns true with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        self.unit_f64() < p
    }
}

/// SplitMix64's output function: spreads nearby inputs across all 64 bits.
fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_pcg_reference_vectors() {
        // pcg32-demo from pcg-c-basic: pcg32_srandom_r(42, 54).
        let mut rng = Rng::with_stream(42, 54);
        let want = [
            0xa15c_02b7_u32,
            0x7b47_f409,
            0xba1d_3330,
            0x83d2_f293,
            0xbfa4_784b,
            0xcbed_606e,
        ];
        for w in want {
            assert_eq!(rng.next_u32(), w);
        }
    }

    #[test]
    fn engine_sequences_are_frozen() {
        // Pins the constructors, fork and every helper, not just the core generator.
        let mut rng = Rng::new(7);
        let raw: Vec<u32> = (0..4).map(|_| rng.next_u32()).collect();
        assert_eq!(
            raw,
            [4_063_834_449, 2_143_014_202, 2_740_157_135, 3_385_478_207]
        );
        let mut f = Rng::new(7).fork(3);
        let forked: Vec<u32> = (0..3).map(|_| f.next_u32()).collect();
        let mut h = Rng::new(7);
        let below: Vec<u32> = (0..4).map(|_| h.below(10)).collect();
        let ranged: Vec<i32> = (0..4).map(|_| h.range_i32(-5, 5)).collect();
        let unit: Vec<f64> = (0..2).map(|_| h.unit_f64()).collect();
        let vectors = format!("{forked:?} {below:?} {ranged:?} {unit:?}");
        assert_eq!(vectors, FROZEN, "a frozen RNG sequence changed");
    }

    const FROZEN: &str = "[407380536, 599551431, 1056514246] [9, 2, 5, 7] [-4, 3, 5, 0] [0.16859081936267495, 0.573527555735634]";

    #[test]
    fn forks_are_independent() {
        let mut a = Rng::new(99);
        let fresh = a.fork(3);
        for _ in 0..10 {
            a.next_u32();
        }
        assert_eq!(a.fork(3), fresh, "fork doesn't depend on progress");
        let root = Rng::new(99);
        let cases = [
            (root.fork(3), root.fork(4)),
            (root.fork(0), root.clone()),
            (root.fork(1).fork(2), root.fork(2)),
            (root.fork(1).fork(2), root.fork(2).fork(1)),
            (root.fork(1 << 63), root.fork(0)),
        ];
        for (i, (mut x, mut y)) in cases.into_iter().enumerate() {
            let xs: Vec<u32> = (0..4).map(|_| x.next_u32()).collect();
            let ys: Vec<u32> = (0..4).map(|_| y.next_u32()).collect();
            assert_ne!(xs, ys, "case {i} collides");
        }
    }

    #[test]
    fn bounded_values_stay_in_range() {
        let mut rng = Rng::new(1);
        let cases: &[(i32, i32)] = &[(0, 0), (-3, 3), (10, 11), (i32::MIN + 1, 0)];
        for &(lo, hi) in cases {
            for _ in 0..200 {
                let v = rng.range_i32(lo, hi);
                assert!((lo..=hi).contains(&v), "{v} outside {lo}..={hi}");
            }
        }
        for _ in 0..1000 {
            let f = rng.unit_f64();
            assert!((0.0..1.0).contains(&f));
        }
    }
}
