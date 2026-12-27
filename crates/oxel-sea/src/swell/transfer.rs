//! Pass a short travelling wave on to the two layers of swell. Exchange
//! water between a crest and a trough. Even when the train ends at a seam,
//! every transfer has both a donor and a recipient.
use super::{CELLS, Gift, HOP, Pair, Swell, Waves, cell};
use oxel_systems::{CELL, GRAVITY as G, Location};
use std::{collections::BTreeMap, f64::consts::PI};

/// Shortest tested wave that kept 70% of its height after 100 m and
/// ran within 5% of its Airy speed in 4 m of water (water/far-waves).
/// The finest grid stays physical for contact and run-up.
pub fn shortest(level: usize) -> f64 {
    match level {
        1 | 2 => 56. * CELL,
        3 => 80. * CELL,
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
fn train(level: usize, axis: usize, row: [Sample; 6]) -> Option<Train> {
    let d: [f64; 5] = std::array::from_fn(|i| row[i].level - row[i + 1].level);
    let mid = &d[1..4];
    let lap: [f64; 3] = std::array::from_fn(|i| 2. * mid[i] - d[i] - d[i + 2]);
    let norm = mid.iter().map(|x| x * x).sum::<f64>();
    if norm < 1e-12 {
        return None;
    }
    let eig = lap.iter().zip(mid).map(|(l, x)| l * x).sum::<f64>() / norm;
    if !(eig > 0. && eig < 4.) {
        return None;
    }
    let error = lap
        .iter()
        .zip(mid)
        .map(|(l, x)| (l - eig * x).powi(2))
        .sum::<f64>();
    if error > 0.04 * eig * eig * norm {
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
    if residual > 0.01 * slope[axis].powi(2) * sum {
        return None;
    }
    let half = (0.5 * eig.sqrt()).asin();
    let dx = CELL * (1 << level) as f64;
    let length = PI * dx * cosine.abs() / half;
    if !((4. * CELLS[0]).max(2. * dx)..shortest(level)).contains(&length) {
        return None;
    }
    let k = 2. * PI / length;
    let omega = (G * k * (k * deep).tanh()).sqrt();
    // Allow a fifth for packet bandwidth. A much slower disturbance
    // may be a sub-grid wave folded back across the Nyquist limit.
    if !(0.8 * omega / k..=1.25 * (G * deep).sqrt()).contains(&speed) {
        return None;
    }
    // A half wave apart, the two levels are opposite. Their difference
    // is a quarter turn ahead of the level at their midpoint.
    let span = (PI / (2. * half)).round() as i32;
    Some(Train {
        span,
        weight,
        potential: cosine.signum() * 2. * (half * f64::from(span)).sin() * G / omega,
    })
}

type Key = (u32, [i128; 2]);
struct Exchange {
    ends: [Location; 2],
    dx: f64,
    weight: f64,
    change: [f64; 3],
    potential: f64,
}

#[derive(Default)]
pub struct Handoff {
    links: Vec<Exchange>,
    weights: BTreeMap<Key, f64>,
}

impl Handoff {
    /// Visit each coarse cell once on each axis. The caller supplies
    /// neighbours of equal area, stopping at contact, a shore or a seam.
    pub fn visit(
        &mut self,
        at: Location,
        level: usize,
        axis: usize,
        read: impl Fn(i32) -> Option<Sample>,
    ) {
        if shortest(level) == 0. {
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
        let Some(wave) = train(level, axis, row) else {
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
        if height.abs() > 0.25 * a.depth.min(b.depth) {
            return;
        }
        let ends = [lo, hi].map(|i| {
            let mut p = at;
            p.cell[axis] += i128::from(i) << level;
            *self.weights.entry((p.chart, p.cell)).or_default() += wave.weight;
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

    /// Each cell gives at most half its difference to all partners
    /// together. This is a convex average even if several wavelengths
    /// meet. A regular train has two neighbours and gives 1/4 to each.
    pub fn give(self, swell: &mut Swell, mut apply: impl FnMut(Location, [f64; 3])) {
        let mut gifts = Gifts::default();
        for link in self.links {
            let [a, b] = link.ends;
            let scale = 0.5 * link.weight
                / self.weights[&(a.chart, a.cell)]
                    .max(self.weights[&(b.chart, b.cell)])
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
        let lobes = if ratio > 2. { 8. } else { 4. };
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

    fn wave(
        level: usize,
        length: f64,
        angle: f64,
        current: [f64; 2],
        standing: bool,
    ) -> [Sample; 6] {
        let (s, c) = angle.sin_cos();
        let k = 2. * PI / length;
        let speed = (G / k * (k * 4.).tanh()).sqrt();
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
                    train(level, 0, wave(level, length, angle, [-4., 2.3], standing))
                };
                assert!(send(short, false).expect("travelling wave").potential > 0.);
                assert!(send(1.2, false).is_none());
                assert!(send(3., true).is_none());
                assert!(send(18., false).is_none());
            }
        }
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
