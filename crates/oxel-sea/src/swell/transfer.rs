//! Pass a short travelling wave on to the two layers of swell. Exchange
//! water between a crest and a trough. Even when the train ends at a seam,
//! every transfer has both a donor and a recipient.
use super::{CELLS, Gift, HOP, Pair, Swell, Waves, cell};
use oxel_systems::{CELL, Location};
use std::{collections::BTreeMap, f64::consts::PI};

/// Largest eigenvalue [1] of the centred second difference,
/// 4 sin²(k dx / 2) at the Nyquist frequency.
const NYQUIST: u32 = 4;
/// Wavelengths in fine ground cells, from the 100 m water/far-waves sweep.
const MIDDLE: u32 = 56;
const OUTER: u32 = 80;
oxel_systems::params! {
    /// Dimensionless limits from the packet and standing-wave separation tests.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Fit {
        /// Maximum relative squared error of the sine curvature.
        pub curvature: f64 = 0.04, "curvature residual" [0.0..=1.0];
        /// Maximum relative squared error of the travelling discharge.
        pub flux: f64 = 0.01, "discharge residual" [0.0..=1.0];
        /// Fraction of Airy speed. Its reciprocal sets the upper speed limit.
        pub band: f64 = 0.8, "packet speed band" [0.5..=1.0];
        /// Maximum crest-to-trough height as a fraction of depth for linear waves.
        pub height: f64 = 0.25, "linear wave height" [0.0..=0.5];
        /// Half leaves two equal partners at their mean without overshoot.
        pub share: f64 = 0.5, "share exchanged per beat" [0.0..=0.5];
    }
}

/// Minimum samples per drawn wavelength in the packet transfer tests.
const SAMPLES: u32 = 4;
/// Lanczos window radii [source cells]. Double support where the
/// first image approaches the 3 m signal in water/far-waves.
const LOBES: u32 = 4;
const WIDE_LOBES: u32 = 8;

/// Shortest tested wave that kept 70% of its height after 100 m and
/// ran within 5% of its Airy speed in 4 m of water (water/far-waves).
/// The finest grid stays physical for contact and run-up.
pub fn shortest(level: usize) -> f64 {
    match level {
        1 | 2 => f64::from(MIDDLE) * CELL,
        3 => f64::from(OUTER) * CELL,
        _ => 0.,
    }
}

/// Free surface and depth in m, horizontal discharge in m²/s.
#[derive(Clone, Copy, Default)]
pub struct Sample {
    pub level: f64,
    pub depth: f64,
    pub flux: [f64; 2],
}

struct Train {
    span: i32,
    weight: f64,
    potential: f64,
}

/// For a sinusoid d, 2d[i] - d[i-1] - d[i+1] = 4 sin²(k dx/2) d[i].
/// Fit level differences together, including at a crest. Velocity changes
/// in phase with height for a travelling wave, in quadrature for a
/// standing one. Subtract the background current before finding direction.
fn train(fit: Fit, level: usize, axis: usize, row: [Sample; 6], gravity: f64) -> Option<Train> {
    let d: [f64; 5] = std::array::from_fn(|i| row[i].level - row[i + 1].level);
    let mid = &d[1..4];
    let lap: [f64; 3] = std::array::from_fn(|i| 2. * mid[i] - d[i] - d[i + 2]);
    let norm = mid.iter().map(|x| x * x).sum::<f64>();
    if norm < 1e-12 {
        return None;
    }
    let eig = lap.iter().zip(mid).map(|(l, x)| l * x).sum::<f64>() / norm;
    if !(eig > 0. && eig < f64::from(NYQUIST)) {
        return None;
    }
    let error = lap
        .iter()
        .zip(mid)
        .map(|(l, x)| (l - eig * x).powi(2))
        .sum::<f64>();
    if error > fit.curvature * eig * eig * norm {
        return None;
    }
    let deep = 0.5 * (row[2].depth + row[3].depth);
    let current = [0, 1].map(|a| (row[2].flux[a] + row[3].flux[a]) / (2. * deep));
    let diff = |a: usize, i: usize| {
        row[i].flux[a] - row[i + 1].flux[a] - current[a] * (row[i].depth - row[i + 1].depth)
    };
    let sum = d.iter().map(|x| x * x).sum::<f64>();
    let slope = [0, 1].map(|a| (0..5).map(|i| d[i] * diff(a, i)).sum::<f64>() / sum);
    let speed = slope[0].hypot(slope[1]);
    if speed == 0. {
        return None;
    }
    let cosine = slope[axis] / speed;
    // The two directions share a diagonal front continuously. Their
    // weights add to one. Ignore nearly parallel stencils.
    let weight = (2. * cosine.powi(2) - 0.5).clamp(0., 1.);
    if weight == 0. {
        return None;
    }
    let residual = (0..5)
        .map(|i| (diff(axis, i) - slope[axis] * d[i]).powi(2))
        .sum::<f64>();
    if residual > fit.flux * slope[axis].powi(2) * sum {
        return None;
    }
    let half = (0.5 * eig.sqrt()).asin();
    let dx = CELL * (1 << level) as f64;
    let length = PI * dx * cosine.abs() / half;
    if !((f64::from(SAMPLES) * CELLS[0]).max(2. * dx)..shortest(level)).contains(&length) {
        return None;
    }
    let k = 2. * PI / length;
    let omega = (gravity * k * (k * deep).tanh()).sqrt();
    // Test both sides of the phase speed for this wavelength. A slope
    // on a single long pulse can fit a short sine locally but travels
    // at shallow-water speed. Giving that slope to a much slower Airy
    // mode splits the front (chunks/waves-choose-their-cells).
    let band = fit.band.clamp(0.5, 1.);
    let phase = omega / k;
    if !(band * phase..=phase / band).contains(&speed) {
        return None;
    }
    // A half wave apart, the two levels are opposite. Their difference
    // is a quarter turn ahead of the level at their midpoint.
    let span = (PI / (2. * half)).round() as i32;
    Some(Train {
        span,
        weight,
        potential: cosine.signum() * 2. * (half * f64::from(span)).sin() * gravity / omega,
    })
}

struct Exchange {
    ends: [Location; 2],
    dx: f64,
    weight: f64,
    change: [f64; 3],
    potential: f64,
}

#[derive(Default)]
pub struct Handoff {
    fit: Fit,
    links: Vec<Exchange>,
}

impl Handoff {
    pub fn new(fit: Fit) -> Self {
        Self {
            fit,
            ..Self::default()
        }
    }

    /// Visit each coarse cell once on each axis. The caller supplies
    /// neighbours of equal area, stopping at contact, a shore or a seam.
    pub fn visit(
        &mut self,
        at: Location,
        level: usize,
        axis: usize,
        gravity: f64,
        read: impl Fn(i32) -> Option<Sample>,
    ) {
        if shortest(level) == 0. || !gravity.is_finite() || gravity <= 0. {
            return;
        }
        let dx = CELL * (1 << level) as f64;
        let mut row = [Sample::default(); 6];
        for (i, s) in row.iter_mut().enumerate() {
            let Some(v) = read(i as i32 - 2) else {
                return;
            };
            if v.depth < 2. * dx {
                return;
            }
            *s = v;
        }
        let Some(wave) = train(self.fit, level, axis, row, gravity) else {
            return;
        };
        let lo = -(wave.span / 2);
        let hi = lo + wave.span;
        let mut ends = [row[2]; 2];
        for i in lo..=hi {
            let v = if (-2..=3).contains(&i) {
                row[(i + 2) as usize]
            } else if let Some(v) = read(i) {
                v
            } else {
                return;
            };
            if v.depth < 2. * dx {
                return;
            }
            if i == lo {
                ends[0] = v;
            }
            if i == hi {
                ends[1] = v;
            }
        }
        let [a, b] = ends;
        let height = a.level - b.level;
        if height.abs() > self.fit.height * a.depth.min(b.depth) {
            return;
        }
        let ends = [lo, hi].map(|i| {
            let mut p = at;
            p.cell[axis] += i128::from(i) << level;
            p
        });
        self.links.push(Exchange {
            ends,
            dx,
            weight: wave.weight,
            change: [height, a.flux[0] - b.flux[0], a.flux[1] - b.flux[1]],
            potential: wave.potential * height,
        });
    }

    /// Join visits from adjacent rows of the same pass, in row order.
    /// A train may straddle the boundary, so its cells share one budget.
    pub fn append(&mut self, mut other: Self) {
        assert_eq!(self.fit, other.fit);
        self.links.append(&mut other.links);
    }

    /// Each cell gives at most half its difference to all partners
    /// together. This is a convex average even if several wavelengths
    /// meet. A regular train has two neighbours and gives 1/4 to each.
    pub fn give(self, swell: &mut Swell, mut apply: impl FnMut(Location, [f64; 3])) {
        let mut weights = BTreeMap::<_, f64>::new();
        for link in &self.links {
            for p in link.ends {
                *weights.entry((p.chart, p.cell)).or_default() += link.weight;
            }
        }
        let mut gifts = Gifts::default();
        for link in self.links {
            let [a, b] = link.ends;
            let scale = self.fit.share.clamp(0., 0.5) * link.weight
                / weights[&(a.chart, a.cell)]
                    .max(weights[&(b.chart, b.cell)])
                    .max(2.);
            let change = link.change.map(|v| scale * v);
            apply(a, change.map(|v| -v));
            apply(b, change);
            let middle = a.translated(b.relative_to(a).map(|d| 0.5 * d));
            gifts.cover(a, link.dx, [change[0], 0.]);
            gifts.cover(b, link.dx, [-change[0], 0.]);
            gifts.cover(middle, link.dx, [0., scale * link.potential]);
        }
        gifts.give(swell);
    }
}

/// Windowed sinc reconstruction suppresses the image at the grid
/// frequency minus the wave frequency. Normalise each footprint so
/// opposite gifts cancel even across the seam between two squares.
#[derive(Default)]
struct Gifts(BTreeMap<(u32, [i128; 2]), Vec<Pair>>);

impl Gifts {
    fn cover(&mut self, at: Location, dx: f64, pair: [f64; 2]) {
        let ratio = dx / CELLS[0];
        let width = ratio.max(1.);
        // The coarsest grid has fewer than three points per 3 m
        // wave. Its alias lies much closer to the real crest.
        let lobes = f64::from(if ratio > 2. { WIDE_LOBES } else { LOBES });
        let radius = (lobes * width).ceil() as i128;
        let weights = |offset: f64| {
            let mut w = [0.; 53]; // 2 ceil(8 × 1.125 / 0.3515625) + 1
            let mut sum = 0.;
            for j in -radius..=radius {
                let t = (j as f64 + 0.5 - offset) / width;
                let sinc = |x: f64| {
                    if x.abs() < 1e-9 {
                        1.
                    } else {
                        (PI * x).sin() / (PI * x)
                    }
                };
                let v = if t.abs() >= lobes {
                    0.
                } else {
                    sinc(t) * sinc(t / lobes)
                };
                w[(j + radius) as usize] = v;
                sum += v;
            }
            w.map(|v| v * ratio / sum)
        };
        let [(x, u), (z, v)] = cell(at);
        let [wx, wz] = [u, v].map(weights);
        let hop = HOP as i128;
        let squares = |v: i128| (v - radius).div_euclid(hop)..=(v + radius).div_euclid(hop);
        for q in squares(z) {
            for p in squares(x) {
                let origin = [p * hop, q * hop];
                let cells = self
                    .0
                    .entry((at.chart, origin))
                    .or_insert_with(|| vec![[0.; 2]; HOP * HOP]);
                let [u, v] = [origin[0] - x, origin[1] - z];
                for j in v.max(-radius)..=(v + hop - 1).min(radius) {
                    let weight = wz[(j + radius) as usize];
                    for i in u.max(-radius)..=(u + hop - 1).min(radius) {
                        let out = &mut cells[(j - v) as usize * HOP + (i - u) as usize];
                        let area = wx[(i + radius) as usize] * weight;
                        out[0] += (area * pair[0]) as f32;
                        out[1] += (area * pair[1]) as f32;
                    }
                }
            }
        }
    }
    fn give(self, swell: &mut Swell) {
        for ((chart, corner), cells) in self.0 {
            swell.give(&Gift {
                chart,
                corner,
                size: [HOP; 2],
                cells: &cells,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::GRAVITY;

    fn wave(
        level: usize,
        length: f64,
        angle: f64,
        current: [f64; 2],
        standing: bool,
    ) -> [Sample; 6] {
        let (s, c) = angle.sin_cos();
        let k = 2. * PI / length;
        let speed = (GRAVITY / k * (k * 4.).tanh()).sqrt();
        std::array::from_fn(|i| {
            let x = i as f64 * CELL * (1 << level) as f64;
            let (sin, cos) = (k * c * x).sin_cos();
            let depth = 4. + 0.05 * cos;
            let q = 0.05 * speed * if standing { sin } else { cos };
            Sample {
                level: 0.05 * cos,
                depth,
                flux: [q * c + current[0] * depth, q * s + current[1] * depth],
            }
        })
    }

    #[test]
    fn cutoffs_use_the_whole_wave_and_direction_is_relative_to_the_current() {
        for level in 1..=3 {
            let short = if level == 3 { 9. } else { 6. };
            for angle in [0., PI / 4.] {
                let send = |length, standing| {
                    train(
                        Fit::default(),
                        level,
                        0,
                        wave(level, length, angle, [-4., 2.3], standing),
                        GRAVITY,
                    )
                };
                assert!(send(short, false).expect("travelling wave").potential > 0.);
                assert!(send(1.2, false).is_none());
                assert!(send(3., true).is_none());
                assert!(send(18., false).is_none());
            }
        }
    }

    #[test]
    fn a_short_arc_on_a_fast_long_wave_stays_with_the_front() {
        for level in 1..=3 {
            let mut row = wave(level, 3., 0., [0.; 2], false);
            let long = (GRAVITY * 4.).sqrt();
            for s in &mut row {
                s.flux[0] = long * s.level;
            }
            assert!(train(Fit::default(), level, 0, row, GRAVITY).is_none());
        }
    }

    #[test]
    fn a_wave_under_weaker_gravity_has_less_potential() {
        let mut row = wave(1, 3., 0., [0.; 2], false);
        let full = train(Fit::default(), 1, 0, row, GRAVITY).expect("regular train");
        for s in &mut row {
            s.flux[0] *= 0.5;
        }
        assert!(train(Fit::default(), 1, 0, row, GRAVITY).is_none());
        let weak = train(Fit::default(), 1, 0, row, GRAVITY / 4.).expect("half speed");
        assert!((weak.potential * 2. - full.potential).abs() < 1e-12);
    }

    #[test]
    fn no_spike_at_the_end_of_a_train() {
        for level in 1..=3 {
            let dx = CELL * (1 << level) as f64;
            let mut hand = Handoff::default();
            let mut eta = [0.; 96];
            for (i, v) in eta.iter_mut().enumerate() {
                *v = 0.08 * (i as f64 * dx * 2. * PI / 7.5).cos();
            }
            let mut left = eta;
            for i in 0..eta.len() {
                hand.visit(
                    Location::default().translated([i as f64 * dx, 0., 0.]),
                    level,
                    0,
                    GRAVITY,
                    |n| {
                        let h = *eta.get(i.checked_add_signed(n as isize)?)?;
                        Some(Sample {
                            level: h,
                            depth: 4. + h,
                            flux: [3. * h, 0.],
                        })
                    },
                );
            }
            let mut swell = Swell::default();
            hand.give(&mut swell, |p, change| {
                left[(p.cell[0] >> level) as usize] += change[0]
            });
            assert!(!swell.is_empty());
            assert!(left.iter().all(|v| v.abs() <= 0.080001));
            assert!((left.iter().sum::<f64>() - eta.iter().sum::<f64>()).abs() < 1e-12);
            assert!(
                left.iter().map(|v| v * v).sum::<f64>() < eta.iter().map(|v| v * v).sum::<f64>()
            );
        }
    }
}
