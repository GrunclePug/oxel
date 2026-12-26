//! Patches of a known mean at any detail.
use super::smooth;
use oxel_ground::{CELL, Location};
use std::sync::OnceLock;

/// The variance of [`bumps`]: a third for its posts, less what mixing them takes.
const SPREAD: f64 = 0.184;

fn post(x: i64, z: i64, salt: u64) -> f64 {
    // The finalizer of SplitMix64, so that neighbours share nothing.
    let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (z as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ salt.wrapping_mul(0xd6e8_feb8_6659_fd93);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (h ^ (h >> 31)) as f64 / u64::MAX as f64 * 2. - 1.
}
/// From -1 to 1, in bumps about `size` metres wide.
fn bumps([x, z]: [f64; 2], size: f64, salt: u64) -> f64 {
    let [(i, u), (j, v)] = [x, z].map(|p| {
        let (p, whole) = (p / size, (p / size).floor());
        (whole as i64, smooth(0., 1., p - whole))
    });
    let row = |j| {
        let [a, b] = [0, 1].map(|k| post(i + k, j, salt));
        a + (b - a) * u
    };
    row(j) + (row(j + 1) - row(j)) * v
}

/// Shares of both sizes of bumps, and how much smaller the second one is.
const SHARES: [f64; 2] = [0.8, 0.6];
const FINER: f64 = 0.42;
/// How much of each somebody sees whose detail is so many times the larger size.
fn seen(detail: f64) -> [f64; 2] {
    [detail, detail / FINER].map(|d| 1. - smooth(0.4, 1.2, d))
}

/// How steep the edges of patches are.
const SHARP: f64 = 3.2;
/// Steps of detail from 0 to where nothing shows any more, and of the wanted share from
/// `-ODDS` to `ODDS` in its odds.
const DETAILS: usize = 13;
const COARSE: f64 = 1.2;
const STEPS: usize = 41;
const ODDS: f64 = 10.;
type Levels = [[f64; STEPS]; DETAILS];

fn odds(share: f64) -> f64 {
    (share / (1. - share)).ln()
}
fn logistic(v: f64) -> f64 {
    1. / (1. + (-v).exp())
}
/// Where the edge has to be for a share. These bumps have thinner tails than a normal
/// distribution, so small shares would come out several times too small by its formula. This
/// counts them instead.
fn levels() -> &'static Levels {
    static COUNTED: OnceLock<Box<Levels>> = OnceLock::new();
    COUNTED.get_or_init(|| {
        const DRAWS: usize = 40_000;
        /// The noise goes from about -4 to 4.
        const BINS: usize = 256;
        // Even over the plane (Roberts 2018).
        let draws: Vec<[f64; 2]> = (0..DRAWS)
            .map(|i| {
                let at = [0.754_877_666, 0.569_840_291].map(|k| i as f64 * k * 7.);
                [0, 1].map(|k| {
                    let moved = at.map(|v| v + 0.37 * k as f64);
                    SHARES[k] * bumps(moved, 1., 77 + k as u64) / SPREAD.sqrt()
                })
            })
            .collect();
        let mut all = Box::new([[0.; STEPS]; DETAILS]);
        for (d, row) in all.iter_mut().enumerate() {
            let [a, b] = seen(d as f64 / (DETAILS - 1) as f64 * COARSE);
            let mut found = [0.; BINS];
            for v in &draws {
                let place = (a * v[0] + b * v[1] + 4.) / 8. * BINS as f64;
                found[(place.round() as usize).min(BINS - 1)] += 1. / DRAWS as f64;
            }
            let mean = |level: f64| {
                let value = |bin: usize| bin as f64 / BINS as f64 * 8. - 4.;
                let one = |(bin, share)| share * logistic(level + SHARP * value(bin));
                found.iter().enumerate().map(one).sum::<f64>()
            };
            let mut low = -20.;
            for (i, level) in row.iter_mut().enumerate() {
                let wanted = logistic((i as f64 / (STEPS - 1) as f64 * 2. - 1.) * ODDS);
                // More takes a higher one.
                let mut high = 20.;
                for _ in 0..14 {
                    let middle = 0.5 * (low + high);
                    if mean(middle) < wanted {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                *level = 0.5 * (low + high);
            }
        }
        all
    })
}

/// Noise with a mean of 0, and a variance of 1 as far as `detail` shows it.
#[derive(Clone, Copy)]
pub(super) struct Field {
    value: f64,
    /// Detail over the size of its larger bumps.
    detail: f64,
}
impl Field {
    pub(super) fn new(at: Location, size: f64, salt: u64, detail: f64) -> Self {
        let mut p = [0, 1].map(|k| at.cell[k] as f64 * CELL + at.local[2 * k]);
        let detail = detail / size;
        let (mut value, mut size) = (0., size);
        // Two sizes on top of each other, turned so that no grid shows.
        for (k, seen) in seen(detail).into_iter().enumerate() {
            if seen > 0. {
                let own = salt * 16 + k as u64;
                value += seen * SHARES[k] * bumps(p, size, own) / SPREAD.sqrt();
            }
            p = [0.8 * p[0] + 0.6 * p[1], 0.8 * p[1] - 0.6 * p[0]];
            size *= FINER;
        }
        Self { value, detail }
    }
    pub(super) fn value(&self) -> f64 {
        self.value
    }
    /// Where a share of the area lies: nearly all in some places and none in others. Its mean
    /// is that share at every detail.
    pub(super) fn share(&self, share: f64) -> f64 {
        if share <= 1e-4 || share >= 1. - 1e-4 {
            return share.clamp(0., 1.);
        }
        let levels = levels();
        let step = |v: f64, count: usize| {
            let v = v.clamp(0., 1.) * (count - 1) as f64;
            let low = (v as usize).min(count - 2);
            (low, v - low as f64)
        };
        let (d, more) = step(self.detail / COARSE, DETAILS);
        let (i, along) = step(0.5 * (odds(share) / ODDS + 1.), STEPS);
        let of = |row: &[f64; STEPS]| row[i] + (row[i + 1] - row[i]) * along;
        let level = of(&levels[d]) * (1. - more) + of(&levels[d + 1]) * more;
        logistic(level + SHARP * self.value)
    }
}
