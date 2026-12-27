//! The ground under wide cells. A cell that is only partly under water holds a
//! volume per total area, and its level follows from filling the fine beds that
//! lie under it, not from laying the volume on their mean. Heights are over the
//! mean bed of the wide cell, so the datum does not matter.

/// Fine cells along a side of the square that one relief covers.
pub const SPAN: usize = 16;
const N: usize = SPAN * SPAN;

/// The fine beds under `n` x `n` wide cells. A changed bed of a wide cell shifts
/// all the fine ones under it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Relief {
    /// Fine cells along a side of a wide one.
    side: usize,
    /// Row by row over the whole square, and sorted within each wide cell.
    #[serde(with = "crate::flow::snapshot::array")]
    floor: [f64; N],
    #[serde(with = "crate::flow::snapshot::array")]
    ranked: [f64; N],
    #[serde(with = "crate::flow::snapshot::array")]
    mean: [f64; N / 4],
    /// Lowest and highest of them.
    #[serde(with = "crate::flow::snapshot::array")]
    low: [f64; N / 4],
    #[serde(with = "crate::flow::snapshot::array")]
    high: [f64; N / 4],
}

impl Relief {
    /// Join four cells to one, with `child` and `parent` the beds before and
    /// after. `previous` holds what lies under the children.
    pub fn reduce(
        n: usize,
        child: impl Fn(usize) -> f64,
        parent: impl Fn(usize) -> f64,
        previous: Option<&Self>,
    ) -> Self {
        let mut s = Self {
            side: SPAN / n,
            floor: [0.; N],
            ranked: [0.; N],
            mean: [0.; N / 4],
            low: [0.; N / 4],
            high: [0.; N / 4],
        };
        for i in 0..n * n {
            s.update(i, &child, parent(i), previous);
        }
        s
    }
    /// Wide cells along a side of the square.
    pub fn wide(&self) -> usize {
        SPAN / self.side
    }
    fn beds(&self, i: usize) -> &[f64] {
        let count = self.side * self.side;
        &self.ranked[i * count..(i + 1) * count]
    }
    /// Work out one wide cell again after a bed under it changed.
    pub fn update(
        &mut self,
        i: usize,
        child: impl Fn(usize) -> f64,
        parent: f64,
        previous: Option<&Self>,
    ) {
        let (side, n) = (self.side, self.wide());
        let count = side * side;
        let start = side * (i % n) + SPAN * side * (i / n);
        let ranks = &mut self.ranked[i * count..(i + 1) * count];
        let mut sum = 0.;
        for (j, value) in ranks.iter_mut().enumerate() {
            let f = start + j % side + SPAN * (j / side);
            let k = (f % SPAN) / (side / 2) + (f / SPAN) / (side / 2) * (2 * n);
            let height = child(k) - parent + previous.map_or(0., |v| v.floor[f]);
            self.floor[f] = height;
            *value = height;
            sum += height;
        }
        self.mean[i] = sum / count as f64;
        ranks.sort_unstable_by(f64::total_cmp);
        (self.low[i], self.high[i]) = (ranks[0], ranks[count - 1]);
    }

    /// Height of the fine cell `f`, row by row over the square.
    #[inline]
    pub fn floor(&self, f: usize) -> f64 {
        self.floor[f]
    }
    /// Lowest and highest of them under wide cell `i`.
    #[inline]
    pub fn range(&self, i: usize) -> [f64; 2] {
        [self.low[i], self.high[i]]
    }
    /// Depth above which no part of the cell is dry.
    #[inline]
    pub fn top(&self, i: usize) -> f64 {
        self.high[i] - self.mean[i]
    }
    /// How much more water stands over the lowest of them than on average, once it
    /// covers them all.
    #[inline]
    pub fn sag(&self, i: usize) -> f64 {
        (self.mean[i] - self.low[i]).max(0.)
    }

    /// How often per second the fastest wave crosses the wet part of a cell that
    /// is `dx` metres wide.
    ///
    /// A cut cell stores dV/dη = wet plan area. Dividing its longest possible
    /// wetted edge by that area gives a rate per metre. The edge has at most
    /// min(wet, along a side) open lanes. The deepest lane bounds the wave, also in
    /// a single gutter.
    #[inline]
    pub fn wave_rate(&self, i: usize, depth: f64, speed: f64, dx: f64) -> f64 {
        let (side, beds) = (self.side, self.beds(i));
        let eta = self.level(i, depth);
        let wet = if eta > beds[beds.len() - 1] {
            beds.len()
        } else {
            beds.partition_point(|z| *z < eta).max(1)
        };
        let ratio = (side.min(wet) * side) as f64 / wet as f64;
        let deepest = (eta - beds[0]).max(depth);
        ratio * (speed + 2. * (crate::face::G * deepest).sqrt()) / dx
    }

    /// Share the water of a cell out to its four quarters, at one level. A quarter
    /// with a high mean bed can still hold most of it in a deep narrow channel.
    pub fn split(&self, i: usize, depth: f64) -> [f64; 4] {
        if depth == 0. {
            return [0.; 4];
        }
        let (side, n) = (self.side, self.wide());
        let half = side / 2;
        let eta = self.level(i, depth);
        let start = side * (i % n) + SPAN * side * (i / n);
        let cells = || (0..side * side).map(|k| (k % side, k / side));
        let mut sums = [0.; 4];
        for (x, z) in cells() {
            sums[x / half + 2 * (z / half)] += (eta - self.floor[start + x + SPAN * z]).max(0.);
        }
        if sums.iter().sum::<f64>() == 0. {
            // An increment below one ulp of the local relief belongs to the
            // lowest lane, never to a dry high bank.
            let low = self.beds(i)[0];
            for (x, z) in cells().filter(|(x, z)| self.floor[start + x + SPAN * z] == low) {
                sums[x / half + 2 * (z / half)] += 1.;
            }
        }
        let total = sums.iter().sum::<f64>();
        sums.map(|x| (x / total) * (4. * depth))
    }

    #[inline]
    pub fn partially_wet(&self, i: usize, depth: f64) -> bool {
        depth > 0. && depth + self.mean[i] <= self.high[i]
    }

    /// Height of the water over the mean bed. This inverts sum(max(η - z, 0)) =
    /// count · depth. Each terrace that goes under adds its area to dV/dη. A cell
    /// that is under water everywhere is affine.
    #[inline]
    pub fn level(&self, i: usize, depth: f64) -> f64 {
        let full = depth + self.mean[i];
        if full >= self.high[i] {
            return full;
        }
        let beds = self.beds(i);
        let mut left = depth * beds.len() as f64;
        let mut z = beds[0];
        for (n, &next) in beds.iter().enumerate().skip(1) {
            let dv = (next - z) * n as f64;
            if left <= dv {
                return z + left / n as f64;
            }
            left -= dv;
            z = next;
        }
        full
    }
}
