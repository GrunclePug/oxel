//! What the clouds do to light on its way through the box.
use super::Billows;
use rayon::prelude::*;
use std::f32::consts::PI;

/// Lower than this a sun shines through the box as if it stood there, as a sine. Else
/// its rays would go around the box many times.
const LOWEST: f64 = 0.1;

impl Billows {
    /// What drops take out of light in each cell, 1/m.
    pub fn thick(&self, into: &mut Vec<f32>) {
        let area = self.shape.side * self.shape.side;
        into.resize(self.air.len(), 0.);
        into.par_chunks_mut(area)
            .zip(self.air.par_chunks(area))
            .enumerate()
            .for_each(|(k, (into, level))| {
                for (to, cell) in into.iter_mut().zip(level) {
                    *to = if cell[super::DROPS] > 1e-7 {
                        self.takes(cell, k)
                    } else {
                        0.
                    };
                }
            });
    }
    /// What rain takes out of light in each cell, 1/m. Drops as many as Marshall and
    /// Palmer 1948 found of each size, and each takes the light that hits it.
    pub fn rains(&self, into: &mut Vec<f32>) {
        /// 1/m4
        const MANY: f32 = 8e6;
        let area = self.shape.side * self.shape.side;
        into.clear();
        for (level, still) in self.air.chunks(area).zip(&self.still) {
            into.extend(level.iter().map(|cell| {
                let wet = still.density * cell[super::RAIN];
                if wet < 1e-8 {
                    return 0.;
                }
                let wide = (wet / (PI * 1000. * MANY)).powf(0.75);
                0.5 * PI * MANY * wide
            }));
        }
    }
    /// How fast the air of each cell rises, m/s.
    pub fn rises(&self, into: &mut Vec<f32>) {
        into.clear();
        into.extend(self.air.iter().map(|cell| cell[super::UP]));
    }
    /// Optical depth of the clouds between the middle of each cell and a light far away
    /// `towards` the east, the north and up, of length one. `thick` is that of
    /// [`Self::thick`]. A light from all around above comes in over the sides, too, so
    /// for that one `spreads` over the neighbours on its way down.
    pub fn shade(&self, thick: &[f32], towards: [f64; 3], spreads: bool, into: &mut Vec<f32>) {
        let shape = &self.shape;
        let (n, wrap) = (shape.side, shape.side - 1);
        let area = n * n;
        into.resize(thick.len(), 0.);
        let up = towards[2].max(LOWEST);
        let level = towards[0].hypot(towards[1]);
        // As steep as `up` says, whatever the length was.
        let slope = if level > 1e-9 {
            (1. - up * up).max(0.).sqrt() / up / level
        } else {
            0.
        };
        let slant = (1. / up) as f32;
        let middles = shape.middles();
        let mut above = vec![0f32; area];
        let mut soft = vec![0f32; if spreads { area } else { 0 }];
        for k in (0..shape.levels).rev() {
            let (rest, over) = into.split_at_mut((k + 1) * area);
            let here = &thick[k * area..][..area];
            let to = &mut rest[k * area..];
            let half = 0.5 * slant * self.still[k].thick;
            if k + 1 == shape.levels {
                for (to, here) in to.iter_mut().zip(here) {
                    *to = half * here;
                }
                continue;
            }
            above.copy_from_slice(&over[..area]);
            if spreads {
                // As wide as the levels are far apart: a cone of 45 degrees.
                let far = ((middles[k + 1] - middles[k]) / shape.cell).min(1.) as f32;
                let share = 0.25 * far * far;
                soft.par_chunks_mut(n).enumerate().for_each(|(j, row)| {
                    let [south, north] = [(j + wrap) & wrap, (j + 1) & wrap].map(|j| j * n);
                    for (i, to) in row.iter_mut().enumerate() {
                        let [west, east] = [(i + wrap) & wrap, (i + 1) & wrap];
                        let mid = above[j * n + i];
                        let sides = above[j * n + west]
                            + above[j * n + east]
                            + above[south + i]
                            + above[north + i];
                        *to = mid + share * (sides - 4. * mid);
                    }
                });
                std::mem::swap(&mut above, &mut soft);
            }
            let next = &thick[(k + 1) * area..][..area];
            let gap = (middles[k + 1] - middles[k]) as f32;
            let shift = [0, 1].map(|c| towards[c] * slope * f64::from(gap) / shape.cell);
            // No cloud on the way is jumped over.
            let parts = shift[0].abs().max(shift[1].abs()).ceil().max(1.);
            let above = &above;
            to.par_chunks_mut(n).enumerate().for_each(|(j, row)| {
                for (i, to) in row.iter_mut().enumerate() {
                    let mut sum = 0.;
                    let mut at = [i as f64, j as f64];
                    let step = slant * gap / parts as f32;
                    for part in 0..parts as usize {
                        let share = ((part as f64 + 0.5) / parts) as f32;
                        let middle = [0, 1].map(|c| at[c] + 0.5 * shift[c] / parts);
                        sum += step
                            * ((1. - share) * flat(here, n, middle)
                                + share * flat(next, n, middle));
                        at = [0, 1].map(|c| at[c] + shift[c] / parts);
                    }
                    *to = sum + flat(above, n, at);
                }
            });
        }
    }
}

/// Between four numbers of a level that repeats itself.
fn flat(level: &[f32], n: usize, [x, y]: [f64; 2]) -> f32 {
    let wrap = n - 1;
    let (i, j) = (x.floor(), y.floor());
    let (s, t) = ((x - i) as f32, (y - j) as f32);
    let [i, j] = [i, j].map(|v| v as i64 as usize & wrap);
    let (east, north) = ((i + 1) & wrap, ((j + 1) & wrap) * n);
    let row = |j: usize| level[j + i] + (level[j + east] - level[j + i]) * s;
    let (low, high) = (row(j * n), row(north));
    low + (high - low) * t
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    /// Rain of 1 to 30 mm/h has 0.089 R^0.84 g of water in a m3 and takes 0.18 R^0.63 of
    /// the light on a km (Marshall and Palmer 1948).
    #[test]
    fn rain_dims_as_measured() {
        let shape = Shape::default();
        let order = Order::default();
        let mut air = Billows::new(shape, order.drive(&shape, &Default::default(), 0.));
        for rate in [1f32, 5., 30.] {
            let density = air.still[3].density;
            let area = shape.side * shape.side;
            air.air[3 * area][RAIN] = 0.089e-3 * rate.powf(0.84) / density;
            let mut takes = Vec::new();
            air.rains(&mut takes);
            let law = 1.823e-4 * rate.powf(0.63);
            assert!(
                (takes[3 * area] / law - 1.).abs() < 0.1,
                "{rate} mm/h: {}",
                takes[3 * area]
            );
        }
    }

    fn layer() -> (Billows, Vec<f32>) {
        let shape = Shape {
            side: 32,
            levels: 32,
            cell: 100.,
            first: 100.,
            grows: 1.,
        };
        let order = Order {
            base: 1000.,
            ..Order::default()
        };
        let air = Billows::new(shape, order.drive(&shape, &Habit::default(), 0.));
        // A ball of 400 m around the middle, 1600 m up.
        let thick = (0..shape.cells()).map(|i| {
            let at = [i % 32, i / 32 % 32, i / 1024].map(|v| v as f32 - 15.5);
            if at.iter().map(|a| a * a).sum::<f32>() < 16. {
                0.02
            } else {
                0.
            }
        });
        (air, thick.collect())
    }

    #[test]
    fn a_ball_throws_its_shadow_away_from_the_sun() {
        let (air, thick) = layer();
        let mut shade = Vec::new();
        for (up, east) in [(1f64, 0f64), (0.8, 0.6), (0.6, -0.8), (0.5, 0.866)] {
            air.shade(&thick, [east, 0., up], false, &mut shade);
            // On the ground, straight away from the light through the ball.
            let far = 15.5 * east / up;
            let ground = &shade[..1024];
            let there = flat(ground, 32, [15.5 - far, 15.5]);
            assert!(
                (there / 16. - 1.).abs() < 0.2,
                "{up}: {there} through 800 m of it"
            );
            // The shadow is as much longer as the light is low. Its edge is soft: each level
            // on the way blurs it a little.
            let beside = flat(ground, 32, [15.5 - far + 4. / up + 5., 15.5]);
            assert!(beside < 0.05 * there, "{up}: {beside} beside it");
        }
    }

    #[test]
    fn light_from_all_around_gets_under_a_small_cloud() {
        let (air, thick) = layer();
        let (mut hard, mut soft) = (Vec::new(), Vec::new());
        air.shade(&thick, [0., 0., 1.], false, &mut hard);
        air.shade(&thick, [0., 0., 1.], true, &mut soft);
        let below = 15 * 32 + 15;
        assert!(
            soft[below] < 0.7 * hard[below],
            "{} {}",
            soft[below],
            hard[below]
        );
        let [a, b] = [&hard, &soft].map(|s| s[..1024].iter().sum::<f32>());
        assert!((a / b - 1.).abs() < 0.02, "nothing gets lost: {a} {b}");
    }
}
