//! What a plate does beyond moving as one stiff piece: a flange is a ring that
//! bends out of its plane and rolls about its own rim between the bolts, which
//! pull outside, and the gasket, which pushes inside. It has no mass here, for
//! it rings far faster than anybody turns a nut.
use crate::bolts::joint::Stuff;
use crate::bolts::part::{Mat6, Six, times};
use std::f64::consts::PI;

/// A flat ring with a hub, and an equal one below it when `pair` is set.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    /// Radii of the edges, and the thickness.
    pub inner: f64,
    pub outer: f64,
    pub thick: f64,
    pub metal: Stuff,
    /// Moment about the rim, per metre of it, against rolling by one radian:
    /// what hub and pipe add, N.
    pub hub: f64,
    pub pair: bool,
}
/// One way to bend: `lift` of the rim times the cosine or sine of `waves` times
/// the angle, and `roll` about it with the same waves.
#[derive(Clone, Copy, Debug)]
struct Shape {
    waves: f64,
    sine: bool,
    lift: f64,
    roll: f64,
}
/// Amplitudes in metres, in sixes, for the solver's blocks.
#[derive(Clone, Debug)]
pub struct Flex {
    /// The part that bends.
    pub of: usize,
    shapes: Vec<Shape>,
    middle: f64,
    /// Force against each amplitude, block by block.
    pub(crate) stiff: Vec<Mat6>,
    pub now: Vec<Six>,
    pub(crate) speed: Vec<Six>,
}
impl Flex {
    /// For as many bolts as this, evenly spaced from angle zero. `inside` is
    /// the radius of the gasket.
    pub fn new(of: usize, ring: &Ring, bolts: usize, inside: f64) -> Self {
        let middle = 0.5 * (ring.inner + ring.outer);
        let shape = |waves: usize, sine: bool, lift: f64, roll: f64| Shape {
            waves: waves as f64,
            sine,
            lift,
            roll,
        };
        // A stiff plate already lifts and leans. It cannot roll evenly, or lean
        // at the bolts more than at the gasket.
        let mut shapes = vec![shape(0, false, 0., 1.)];
        for waves in 1..=(bolts - 1) / 2 {
            for sine in [false, true] {
                if waves > 1 {
                    shapes.push(shape(waves, sine, 1., 0.));
                }
                shapes.push(shape(waves, sine, 0., 1.));
            }
        }
        if bolts.is_multiple_of(2) {
            // Every second bolt goes up. That is too short a wave for the
            // gasket, which stays where it is.
            shapes.push(shape(bolts / 2, false, 1., middle / (middle - inside)));
        }
        let rows = shapes.len().div_ceil(6);
        let mut stiff = vec![[[0.; 6]; 6]; rows * rows];
        let wide = ring.outer - ring.inner;
        let bend = ring.metal.young * wide * ring.thick.powi(3) / 12.;
        // Saint-Venant, for a flat bar.
        let twist = ring.metal.shear() * wide * ring.thick.powi(3) / 3.
            * (1. - 0.63 * (ring.thick / wide).min(1.));
        // Bending and twist of the rim per metre, and roll of the hub.
        let strains = |s: &Shape| {
            let w = s.waves;
            [
                (s.roll - w * w * s.lift) / (middle * middle),
                w * (s.roll - s.lift) / (middle * middle),
                s.roll / middle,
            ]
        };
        for r in 0..6 * rows {
            for s in 0..6 * rows {
                let k = &mut stiff[r / 6 * rows + s / 6][r % 6][s % 6];
                let (Some(a), Some(b)) = (shapes.get(r), shapes.get(s)) else {
                    // A row that nobody uses.
                    *k = if r == s { 1e9 } else { 0. };
                    continue;
                };
                if a.waves != b.waves || a.sine != b.sine {
                    continue;
                }
                let around = PI * middle * if a.waves == 0. { 2. } else { 1. };
                let (a, b) = (strains(a), strains(b));
                *k = around * (bend * a[0] * b[0] + twist * a[1] * b[1] + ring.hub * a[2] * b[2])
                    / if ring.pair { 2. } else { 1. };
            }
        }
        Self {
            of,
            shapes,
            middle,
            stiff,
            now: vec![[0.; 6]; rows],
            speed: vec![[0.; 6]; rows],
        }
    }
    pub fn rows(&self) -> usize {
        self.now.len()
    }
    /// How far each amplitude lifts a place of the plate. The angle runs from
    /// +Z towards +X.
    pub fn lifts(&self, angle: f64, radius: f64) -> Vec<Six> {
        let mut out = vec![[0.; 6]; self.rows()];
        for (i, s) in self.shapes.iter().enumerate() {
            let (sin, cos) = (s.waves * angle).sin_cos();
            out[i / 6][i % 6] =
                (s.lift + s.roll * (radius / self.middle - 1.)) * if s.sine { sin } else { cos };
        }
        out
    }
    /// How far the plate is bent up at a place now.
    pub fn lift(&self, lifts: &[Six]) -> f64 {
        dot(lifts, &self.now)
    }
    /// Force that bending by this much takes, for one row.
    pub(crate) fn pull(&self, row: usize, by: &[Six]) -> Six {
        let mut out = [0.; 6];
        for (k, six) in by.iter().enumerate() {
            let more = times(&self.stiff[row * self.rows() + k], six);
            (0..6).for_each(|i| out[i] += more[i]);
        }
        out
    }
    pub fn energy(&self) -> f64 {
        0.5 * (0..self.rows())
            .map(|r| dot(&[self.pull(r, &self.now)], &self.now[r..=r]))
            .sum::<f64>()
    }
}
pub(crate) fn dot(a: &[Six], b: &[Six]) -> f64 {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(x, y)| x * y)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bolts::joint::{SHEAR, STEEL};

    /// A ring that rolls freely bends out of its plane as the closed form of
    /// its natural modes says.
    #[test]
    fn a_ring_bends_as_the_closed_form() {
        let ring = Ring {
            inner: 0.0575,
            outer: 0.1145,
            thick: 0.024,
            metal: Stuff::STEEL,
            hub: 0.,
            pair: false,
        };
        let flex = Flex::new(0, &ring, 8, 0.068);
        let (wide, r) = (0.057, 0.086f64);
        let bend = STEEL * wide * 0.024f64.powi(3) / 12.;
        let twist = SHEAR * wide * 0.024f64.powi(3) / 3. * (1. - 0.63 * 0.024 / wide);
        for (at, m) in [(3, 2f64), (7, 3.)] {
            // Lift and roll of the cosine lie side by side.
            let k = |a: usize, b: usize| flex.stiff[a / 6 * 2 + b / 6][a % 6][b % 6];
            let free = k(at, at) - k(at, at + 1).powi(2) / k(at + 1, at + 1);
            let law = PI / r.powi(3) * bend * twist * m * m * (m * m - 1.).powi(2)
                / (bend + m * m * twist);
            assert!(
                (free / law - 1.).abs() < 1e-9,
                "{m} waves: {free} and {law}"
            );
        }
    }
}
