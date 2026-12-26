//! What people do with trunk, arms and the free foot over a stride, out of motion
//! capture. Where the feet land and when is not said here, that follows from the
//! forces in `step.rs`.
mod table;
use std::f64::consts::TAU;
pub(crate) use table::{AHEAD, ASIDE, BACK, RUN, STRIDES};

/// A turn that repeats with each stride, rad: its mean, then cosine and sine of the
/// first three harmonics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wave([f64; 7]);
impl Wave {
    /// At a phase of the stride, 0 to 1, with the swing about the mean `size` times as wide.
    pub fn at(&self, phase: f64, size: f64) -> f64 {
        let (sin, cos) = (TAU * phase).sin_cos();
        let (sin2, cos2) = (2. * sin * cos, cos * cos - sin * sin);
        let (sin3, cos3) = (sin2 * cos + cos2 * sin, cos2 * cos - sin2 * sin);
        let [mean, a, b, c, d, e, f] = self.0;
        mean + size * (a * cos + b * sin + c * cos2 + d * sin2 + e * cos3 + f * sin3)
    }
}

/// Points of a curve from the start to the end of a swing or of a stand.
pub(crate) const SAMPLES: usize = 13;

/// One way of going at the speed at which it was measured. Phase 0 is the landing of
/// the foot on the same side, for the trunk that of the left one. Turns in radians.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gait {
    pub speed: f64,
    /// Length of a stride, m, which is also how far the free foot goes.
    pub long: f64,
    /// Pelvis and chest: to the left, and with the left side up. Then the trunk forward.
    pub hips: Wave,
    pub tip: Wave,
    pub breast: Wave,
    pub lean: Wave,
    pub bow: Wave,
    /// Upper arm forward and outward from hanging down along the chest, the bend of the
    /// elbow, and how far that turns the hand inward.
    pub pitch: Wave,
    pub out: Wave,
    pub elbow: Wave,
    pub inward: Wave,
    /// The ankle of the free foot: its share of the way, metres over the straight line,
    /// and the turn of the foot with the heel up. The last is that of the foot that stands.
    pub along: [f64; SAMPLES],
    pub rise: [f64; SAMPLES],
    pub tips: [f64; SAMPLES],
    pub stands: [f64; SAMPLES],
}

/// How much of each gait there is: slow and brisk walk, run, backwards, sideways. What
/// lacks to 1 stands.
pub(crate) type Mix = [f64; 5];
pub(crate) const GAITS: [&Gait; 5] = [&AHEAD, &STRIDES, &RUN, &BACK, &ASIDE];

/// Length of a stride in the capture, m, for a mean of gaits.
pub(crate) fn long(mix: &Mix) -> f64 {
    let whole: f64 = mix.iter().sum();
    let sum: f64 = GAITS.iter().zip(mix).map(|(g, w)| w * g.long).sum();
    sum + (1. - whole).max(0.) * ASIDE.long
}

/// A mean of all gaits for a curve over a swing or a stand at `part` of it, 0 to 1.
/// Somebody who only shifts a foot does it as those do who go sideways.
pub(crate) fn along(mix: &Mix, part: f64, of: impl Fn(&Gait) -> &[f64; SAMPLES]) -> f64 {
    let x = part.clamp(0., 1.) * (SAMPLES - 1) as f64;
    let k = (x as usize).min(SAMPLES - 2);
    let t = x - k as f64;
    let read = |gait: &Gait| {
        let curve = of(gait);
        // Smooth in its slope as well, or a foot would jerk at each sample.
        let at = |i: isize| curve[i.clamp(0, SAMPLES as isize - 1) as usize];
        let i = k as isize;
        let [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
    };
    let whole: f64 = mix.iter().sum();
    let sum: f64 = GAITS
        .iter()
        .zip(mix)
        .filter(|(_, w)| **w > 0.)
        .map(|(g, w)| w * read(g))
        .sum();
    sum + (1. - whole).max(0.) * read(&ASIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_foot_leaves_and_lands_where_it_should() {
        for (i, gait) in GAITS.iter().enumerate() {
            let mut mix = [0.; 5];
            mix[i] = 1.;
            assert!(along(&mix, 0., |g| &g.along).abs() < 1e-9);
            assert!((along(&mix, 1., |g| &g.along) - 1.).abs() < 1e-9);
            let mut last = 0.;
            for k in 1..=200 {
                let now = along(&mix, f64::from(k) / 200., |g| &g.along);
                assert!(now >= last - 1e-3, "gait {i} goes back at {k}");
                last = now;
            }
            assert!(gait.speed > 0.4);
        }
    }

    /// Winter 1991 and Novacheck 1998: a walker lifts the heel to about 0.25 m, a runner
    /// folds the leg behind the body.
    #[test]
    fn a_runner_folds_the_free_leg_and_a_walker_does_not() {
        let most = |i: usize| {
            let mut mix = [0.; 5];
            mix[i] = 1.;
            (0..100)
                .map(|k| along(&mix, f64::from(k) / 99., |g| &g.tips))
                .fold(0., f64::max)
        };
        assert!((1.2..1.6).contains(&most(1)), "{}", most(1));
        assert!((2.1..2.5).contains(&most(2)), "{}", most(2));
    }
}
