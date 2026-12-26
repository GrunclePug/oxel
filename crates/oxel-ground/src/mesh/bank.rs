//! Water that ends between two vertices of a level: how far a dry one lies above the
//! water of the wet ones beside it, and how that water would slope there.
//!
//! - Less water than anybody sees counts as none.
//! - A vertex with water stays as it is, but for one at a front. That has
//!   filled as far as its water goes compared with the deeper and higher water behind it,
//!   and shows as much less. So a front moves on evenly and does not jump from vertex to vertex.
//! - A dry one beside a wet one gets `water = level - bed` in metres where its bed is
//!   higher, and a smooth normal of the water, both from the connected wet vertices around
//!   it.
//! - Where its bed is lower the water is still on its way. It gets as much less than
//!   nothing as the water beside it would lie over it, at most as deep as that is. So a
//!   front ends half way between the two, and cuts corners instead of following them.
//! - Every other dry one keeps exactly `+0` and its own normal.
//! - One with a mere film, at the top of a wall that stands in deeper water, shows the water
//!   below like a dry one. Else the surface would climb from there to the film.
use super::{
    Level, MAX_STRIDE, WET_EPS,
    asks::{Bits, Row},
};
use crate::surface::{FILM, tops_a_wall};

/// Depth scale (m) over which a wet neighbour counts for more and more, from nothing at
/// `WET_EPS` on, so that nothing jumps when a shallow fringe falls dry beside deeper water.
const DEPTH_REF: f64 = 0.005;

/// The steepest slope of water that is followed (~76°). All lakes, rivers and waves stay
/// exact.
const MAX_SLOPE: f64 = 4.0;

/// Elevation band (m) over which separate waters beside a vertex mix their normals.
const COMP_NORMAL_BLEND_M: f64 = 1e-3;

/// The share of its depth from which on a place counts as filled by the water beside it. A
/// wave that runs over water at least so deep has no edge.
const FILLED: f64 = 0.25;

/// By what share of its depth water may lean more than its ground from a vertex to the next.
/// Up to there the one says less and less about the level at the other.
const STEEP: f64 = 0.25;

/// The vertices that share a triangle with one, in turn, so that each shares one with the
/// next as well.
pub(super) const RING: [[i32; 2]; 6] = [[1, 0], [1, 1], [0, 1], [-1, 0], [-1, -1], [0, -1]];

/// Unit vector along `v`, or straight up if that points nowhere or down.
#[inline]
fn upright(v: [f64; 3], least: f64) -> [f64; 3] {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if len_sq.is_finite() && len_sq > least && v[1] > 0.0 {
        let inv = len_sq.sqrt().recip();
        v.map(|v| v * inv)
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// How much water rises along both axes.
#[inline]
fn tangent_slope(n: [f64; 3]) -> [f64; 2] {
    let ny = n[1].max(0.05);
    let (gx, gz) = (-n[0] / ny, -n[2] / ny);
    let scale = MAX_SLOPE / gx.hypot(gz).max(MAX_SLOPE);
    [gx * scale, gz * scale]
}

/// Connected water beside a dry vertex: the sums of all weights, and of the level and the
/// normal at that vertex and of the depth beside it times those.
#[derive(Clone, Copy, Default)]
struct Pool {
    weight: f64,
    level: f64,
    depth: f64,
    normal: [f64; 3],
}

impl Pool {
    #[inline]
    fn add(&mut self, other: &Self) {
        self.weight += other.weight;
        self.level += other.level;
        self.depth += other.depth;
        (0..3).for_each(|k| self.normal[k] += other.normal[k]);
    }
}

impl Level {
    /// Take down where there is water now, and what has to show something else.
    pub(super) fn settle_water(&mut self) {
        let stride = self.stride();
        // What has changed in each row, and where there was or is water.
        let (mut news, mut water) = ([Bits::default(); MAX_STRIDE], [Bits::default(); MAX_STRIDE]);
        let mut land = [Bits::default(); MAX_STRIDE];
        let mut any = false;
        for tz in 0..stride {
            let Row {
                moved,
                changed,
                wet,
                dry,
                ..
            } = self.rows[tz];
            news[tz] = moved.or(changed);
            (water[tz], land[tz]) = (wet, dry);
            self.rows[tz].due = news[tz];
            if !news[tz].any() {
                continue;
            }
            any = true;
            let [mut is_wet, mut is_dry, mut is_thin] = [Bits::default(); 3];
            for tx in news[tz] {
                let depth = self.depth(tz * stride + tx) as f32;
                if depth > WET_EPS {
                    is_wet.add(tx);
                    if f64::from(depth) < FILM[1] {
                        is_thin.add(tx);
                    }
                } else {
                    is_dry.add(tx);
                }
            }
            let row = &mut self.rows[tz];
            row.wet = wet.without(news[tz]).or(is_wet);
            row.dry = dry.without(news[tz]).or(is_dry);
            row.thin = row.thin.without(news[tz]).or(is_thin);
            (water[tz], land[tz]) = (wet.or(is_wet), dry.or(is_dry));
        }
        if !any {
            return;
        }
        // Dry ones beside something new that have or had water beside them, and the other
        // way around.
        let beside = |of: &[Bits; MAX_STRIDE], tz: usize| {
            let last = of[(tz + stride - 1) % stride];
            let next = of[(tz + 1) % stride];
            let along = of[tz].before(stride).or(of[tz].after(stride));
            along
                .or(last)
                .or(next)
                .or(last.after(stride))
                .or(next.before(stride))
        };
        let near: [Bits; MAX_STRIDE] = std::array::from_fn(|tz| {
            if tz < stride {
                beside(&news, tz)
            } else {
                Bits::default()
            }
        });
        for (tz, row) in self.rows.iter_mut().enumerate().take(stride) {
            let edge = beside(&water, tz).and(row.dry).or(row.wet);
            // A film may lie over a wall whose foot is two steps away.
            let over = near[tz].or(beside(&near, tz)).and(row.thin);
            row.due = row.due.or(near[tz].and(edge)).or(over);
        }
    }

    /// How deep the water is that shows in a place [m].
    #[inline]
    pub(super) fn depth(&self, i: usize) -> f64 {
        self.squares[i].seen(super::finite_or_zero(self.waters[i].raw))
    }

    /// The vertices so many steps away from one, as far as they are in the grid and known.
    fn ring(&self, tx: usize, tz: usize, steps: i32) -> [Option<[usize; 2]>; 6] {
        let (grid, stride) = (self.grid(), self.stride());
        RING.map(|d| {
            let [dx, dz] = d.map(|d| steps * d);
            let along = |axis: usize, t: usize, d: i32| {
                let k = grid.along(axis, t) as i32 + d;
                (0..stride as i32)
                    .contains(&k)
                    .then(|| grid.column(axis, k as usize))
            };
            let (tx, tz) = along(0, tx, dx).zip(along(1, tz, dz))?;
            self.rows[tz].known.has(tx).then_some([tx, tz])
        })
    }

    /// How deep the water shows at a wet vertex. A front has filled its last cell only in
    /// part, and shows as much less there as the water behind it is higher, so that it goes
    /// on from where it was while that vertex was dry.
    fn front(&self, tx: usize, tz: usize) -> f64 {
        let i = tz * self.stride() + tx;
        let (depth, bed) = (self.depth(i), self.samples[i].height);
        let ring = self.ring(tx, tz, 1).map(|there| {
            let [x, z] = there?;
            let there = z * self.stride() + x;
            Some((self.depth(there), self.samples[there].height - bed))
        });
        // It has to be both deeper and higher. A lake is deeper farther out, and a sheet
        // that runs down a slope comes from higher up, and neither is a front. Nor is a
        // wave on a shore that leans less than the shore does.
        let (mut sum, mut squares) = (0., 0.);
        for (deep, rises) in ring.into_iter().flatten() {
            let higher = deep + rises - depth;
            let share = if rises < 0. {
                (higher / -rises - 1.).clamp(0., 1.)
            } else {
                1.
            };
            let more = share * (deep - depth).min(higher).max(0.);
            (sum, squares) = (sum + more, squares + more * more);
        }
        if sum == 0. {
            return depth;
        }
        let more = squares / sum;
        // By what share it still has its edge here: not where water stands before it.
        let edge = ring.into_iter().flatten().map(|(deep, rises)| {
            let ahead = (deep - f64::from(WET_EPS)).max(0.);
            let dry = |full: f64| (1. - ahead / (FILLED * full)).max(0.);
            let over = depth - rises.max(0.);
            let open = (over / depth).max(0.);
            let runs = if over > 0. { open * dry(over) } else { 0. };
            // Before a bank it has nowhere to go, and fills up.
            runs + (1. - open) * (1. - depth / more).max(0.) * dry(depth)
        });
        depth - more * edge.fold(0., f64::max)
    }

    /// What a wet vertex shows of its water, and how that slopes.
    pub(super) fn shows(&self, tx: usize, tz: usize) -> (f32, [f32; 3]) {
        let i = tz * self.stride() + tx;
        let (depth, own) = (self.front(tx, tz), self.waters[i].normal);
        let bed = self.samples[i].height;
        let step = self.step();
        if !self.rows[tz].thin.has(tx) {
            return (depth as f32, own);
        }
        // By what share water near it lies at the foot of a wall under this film. The wall
        // may have a vertex half way up, which the next level leaves out.
        let film = self.depth(i);
        let foot = [1, 2].into_iter().find_map(|steps| {
            let way = f64::from(steps) * step;
            let mut share = 0_f64;
            let foot = self.water_beside(tx, tz, steps, |pull| {
                let [level, depth] = [pull.level, pull.depth].map(|v| v / pull.weight);
                let below = pull.weight > 0.;
                let new = if below {
                    tops_a_wall(film, depth, bed - level, way)
                } else {
                    0.
                };
                share = share.max(new);
                new > 0.
            })?;
            Some((foot, share))
        });
        let Some(((margin, normal), share)) = foot else {
            return (depth as f32, own);
        };
        let mix = |a: f64, b: f64| a + share * (b - a);
        let normal = std::array::from_fn(|k| mix(f64::from(own[k]), f64::from(normal[k])));
        (
            mix(depth, f64::from(margin)) as f32,
            upright(normal, 1e-24).map(|v| v as f32),
        )
    }

    /// Metres from one vertex to the next.
    #[inline]
    fn step(&self) -> f64 {
        super::unit(self.finer) * (1_u64 << self.level) as f64
    }

    /// How high the water beside a dry vertex would stand on it (never above it) and how it
    /// would slope. The vertex is that in a row and a column of the tables.
    pub(super) fn bank(&self, tx: usize, tz: usize) -> Option<(f32, [f32; 3])> {
        self.water_beside(tx, tz, 1, |_| true)
    }

    /// The same for any vertex, from those wet ones so many steps away that `counts` lets
    /// through.
    fn water_beside(
        &self,
        tx: usize,
        tz: usize,
        steps: i32,
        mut counts: impl FnMut(&Pool) -> bool,
    ) -> Option<(f32, [f32; 3])> {
        let stride = self.stride();
        let way = f64::from(steps) * self.step();
        let bed = self.samples[tz * stride + tx].height;
        // Of the places beside it only those count that are in the grid and known.
        let beside = self.ring(tx, tz, steps);
        let beside: [_; 6] = std::array::from_fn(|k| {
            let [tx, tz] = beside[k]?;
            let there = self.rows[tz].wet.has(tx);
            there
                .then(|| self.pull(tz * stride + tx, RING[k].map(|d| -f64::from(d) * way), bed))
                .filter(&mut counts)
        });
        if beside.iter().all(Option::is_none) {
            return None;
        }
        // Those that follow each other are one water. The ring closes, so start behind a gap.
        let start = beside.iter().position(Option::is_none).map_or(0, |k| k + 1);
        let (mut pools, mut count, mut joined) = ([Pool::default(); 6], 0, false);
        for k in 0..6 {
            let Some(pull) = &beside[(start + k) % 6] else {
                joined = false;
                continue;
            };
            count += usize::from(!joined);
            joined = true;
            pools[count - 1].add(pull);
        }
        settle(bed, &pools[..count])
    }

    /// What a wet vertex says of the water at a dry one, which is so far from it and whose
    /// ground lies at `there`.
    fn pull(&self, i: usize, [dx, dz]: [f64; 2], there: f64) -> Pool {
        let (depth, bed) = (self.depth(i), self.samples[i].height);
        let normal = upright(self.waters[i].normal.map(f64::from), 1e-12);
        let [gx, gz] = tangent_slope(normal);
        // Water that leans no more than its ground goes on like that. The steep end of a
        // front says nothing about the ground before it.
        let rises = gx * dx + gz * dz;
        let steeper = (rises.abs() - (there - bed).abs()).max(0.);
        let level = if steeper < STEEP * depth {
            bed + depth + rises * (1. - steeper / (STEEP * depth))
        } else {
            bed + depth
        };
        let excess = (depth - f64::from(WET_EPS)).max(0.0);
        let weight = excess / (excess + DEPTH_REF) / (dx * dx + dz * dz);
        if !(weight > 0.0 && level.is_finite()) {
            return Pool::default();
        }
        Pool {
            weight,
            level: weight * level,
            depth: weight * depth,
            normal: normal.map(|n| weight * n),
        }
    }
}

fn settle(bed: f64, pools: &[Pool]) -> Option<(f32, [f32; 3])> {
    let pools = || {
        pools
            .iter()
            .filter(|p| p.weight > 0.0)
            .map(|p| (p.level / p.weight, p.depth / p.weight, p.normal))
    };
    // The lowest one counts, so that no higher basin pulls it up across a ridge.
    let (lowest, depth, _) = pools().reduce(|a, b| if b.0 < a.0 { b } else { a })?;
    let mut sum = [0.0; 3];
    for (level, _, normal) in pools() {
        // Their slopes mix only if they stand at the same level.
        let blend = (1.0 - (level - lowest) / COMP_NORMAL_BLEND_M).max(0.0);
        let normal = upright(normal, 1e-24);
        (0..3).for_each(|k| sum[k] += blend * normal[k]);
    }
    let over = lowest - bed;
    let margin = if over > 0. { -over.min(depth) } else { over } as f32;
    // No minus before a zero.
    Some((margin + 0.0, upright(sum, 1e-24).map(|v| v as f32 + 0.0)))
}
