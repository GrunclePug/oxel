//! Water that ends between two vertices of a level: how far a dry one lies above the
//! water of the wet ones beside it, and how that water would slope there.
//!
//! - A vertex with water, however thin, stays as it is.
//! - A dry one beside a wet one gets `water = (level - bed).min(0)` in metres and a smooth
//!   normal of the water, both from the connected wet vertices around it.
//! - Every other dry one keeps exactly `+0` and its own normal.
use super::{
    Level, MAX_STRIDE, WET_EPS,
    asks::{Bits, Row},
};

/// Depth scale (m) over which a wet neighbour counts for more and more, from nothing at
/// `WET_EPS` on, so that nothing jumps when a shallow fringe falls dry beside deeper water.
const DEPTH_REF: f64 = 0.005;

/// The steepest slope of water that is followed (~76°). All lakes, rivers and waves stay
/// exact.
const MAX_SLOPE: f64 = 4.0;

/// Elevation band (m) over which separate waters beside a vertex mix their normals.
const COMP_NORMAL_BLEND_M: f64 = 1e-3;

/// The vertices that share a triangle with one, in turn, so that each shares one with the
/// next as well.
const RING: [[i32; 2]; 6] = [[1, 0], [1, 1], [0, 1], [-1, 0], [-1, -1], [0, -1]];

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
/// normal at that vertex times those.
#[derive(Clone, Copy, Default)]
struct Pool {
    weight: f64,
    level: f64,
    normal: [f64; 3],
}

impl Pool {
    #[inline]
    fn add(&mut self, other: &Self) {
        self.weight += other.weight;
        self.level += other.level;
        (0..3).for_each(|k| self.normal[k] += other.normal[k]);
    }
}

impl Level {
    /// Take down where there is water now, and what has to show something else.
    pub(super) fn settle_water(&mut self) {
        let stride = self.stride();
        // What has changed in each row, and where there was or is water.
        let (mut news, mut water) = ([Bits::default(); MAX_STRIDE], [Bits::default(); MAX_STRIDE]);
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
            water[tz] = wet;
            self.rows[tz].due = news[tz];
            if !news[tz].any() {
                continue;
            }
            any = true;
            let [mut is_wet, mut is_dry] = [Bits::default(); 2];
            for tx in news[tz] {
                let depth = self.depth(tz * stride + tx) as f32;
                if depth > WET_EPS {
                    is_wet.add(tx);
                } else if depth <= 0. {
                    is_dry.add(tx);
                }
            }
            let row = &mut self.rows[tz];
            row.wet = wet.without(news[tz]).or(is_wet);
            row.dry = dry.without(news[tz]).or(is_dry);
            water[tz] = wet.or(is_wet);
        }
        if !any {
            return;
        }
        // Dry ones beside something new that have or had water beside them.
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
        for (tz, row) in self.rows.iter_mut().enumerate().take(stride) {
            let due = beside(&news, tz).and(beside(&water, tz)).and(row.dry);
            row.due = row.due.or(due);
        }
    }

    /// How deep the water is that shows in a place [m].
    #[inline]
    pub(super) fn depth(&self, i: usize) -> f64 {
        self.squares[i].seen(super::finite_or_zero(self.waters[i].raw))
    }

    /// How high the water beside a dry vertex would stand on it (never above it) and how it
    /// would slope. The vertex is that in a row and a column of the tables.
    pub(super) fn bank(&self, tx: usize, tz: usize) -> Option<(f32, [f32; 3])> {
        let (grid, stride) = (self.grid(), self.stride());
        let step = super::unit(self.finer) * (1_u64 << self.level) as f64;
        // Of the places beside it only those count that are in the grid and known.
        let beside = RING.map(|[dx, dz]| {
            let along = |axis: usize, t: usize, d: i32| {
                let k = grid.along(axis, t) as i32 + d;
                (0..stride as i32)
                    .contains(&k)
                    .then(|| grid.column(axis, k as usize))
            };
            let (tx, tz) = along(0, tx, dx).zip(along(1, tz, dz))?;
            let row = &self.rows[tz];
            row.wet
                .and(row.known)
                .has(tx)
                .then(|| self.pull(tz * stride + tx, [dx, dz].map(|d| -f64::from(d) * step)))
        });
        if beside.iter().all(Option::is_none) {
            return None;
        }
        let bed = self.samples[tz * stride + tx].height;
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

    /// What a wet vertex says of the water at a dry one, which is so far from it.
    fn pull(&self, i: usize, [dx, dz]: [f64; 2]) -> Pool {
        let (depth, bed) = (self.depth(i), self.samples[i].height);
        let normal = upright(self.waters[i].normal.map(f64::from), 1e-12);
        let [gx, gz] = tangent_slope(normal);
        let level = bed + depth + gx * dx + gz * dz;
        let excess = (depth - f64::from(WET_EPS)).max(0.0);
        let weight = excess / (excess + DEPTH_REF) / (dx * dx + dz * dz);
        if !(weight > 0.0 && level.is_finite()) {
            return Pool::default();
        }
        Pool {
            weight,
            level: weight * level,
            normal: normal.map(|n| weight * n),
        }
    }
}

fn settle(bed: f64, pools: &[Pool]) -> Option<(f32, [f32; 3])> {
    let pools = || {
        pools
            .iter()
            .filter(|p| p.weight > 0.0)
            .map(|p| (p.level / p.weight, p.normal))
    };
    // The lowest one counts, so that no higher basin pulls it up across a ridge.
    let lowest = pools().map(|(level, _)| level).reduce(f64::min)?;
    let mut sum = [0.0; 3];
    for (level, normal) in pools() {
        // Their slopes mix only if they stand at the same level.
        let blend = (1.0 - (level - lowest) / COMP_NORMAL_BLEND_M).max(0.0);
        let normal = upright(normal, 1e-24);
        (0..3).for_each(|k| sum[k] += blend * normal[k]);
    }
    let margin = (lowest - bed).min(0.0) as f32;
    // No minus before a zero.
    Some((margin + 0.0, upright(sum, 1e-24).map(|v| v as f32 + 0.0)))
}
