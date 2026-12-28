//! Clouds and showers inside one coarse cell of the weather: noise that drifts
//! with the wind. Leaving out its small waves leaves the expected value of what
//! they would have shown, so a far view and a near one agree on how much cloud
//! and rain there is. Rain falls only out of clouds, because one noise makes both.
use oxel_systems::keep;
use std::sync::{Arc, LazyLock};

/// Waves from 64 km down to 250 m. Each holds 0.63 of the variance of the next
/// larger one, as in air stirred by large eddies: size^(2/3).
pub const OCTAVES: usize = 9;
const LARGEST: f64 = 64e3;
const FADE: f64 = 0.63;
/// Speed at which the largest wave turns over, m/s. Smaller ones are slower
/// with the cube root of their size.
const TURNOVER: f64 = 4.;
/// Share of the ground under rain while a cell has steady rain. Fitted to the
/// wet hours of the rainy days at Bodega.
const WET: f64 = 0.23;
/// Nothing rains out of less cloud than this. The rain of the cell would have
/// to fall on too small a spot.
pub(crate) const LEAST: f64 = 0.01;
/// The largest wave of [`Pattern::fair`], of 2 km. As many larger ones are left out.
const FAIR: usize = 5;
/// So many waves are 16 km long and more, and make the fields that somebody sees from above.
const FIELDS: usize = 3;
/// So many waves are a km long and more.
const BROAD: usize = 7;

/// The pattern around someone, moved by the wind over them. It needs no state
/// but how far it has come and how old it is.
#[derive(Clone, Debug)]
pub struct Pattern {
    /// 1024 normal numbers.
    normal: Arc<[f64]>,
    /// m
    moved: [f64; 2],
    /// s
    age: f64,
    /// Its largest wave: 0 for one of 64 km, each next half as long.
    largest: usize,
}
keep!(Pattern { moved, age });

/// Evenly spread shares, so that the table has mean 0 and variance 1.
static NORMAL: LazyLock<Arc<[f64]>> = LazyLock::new(|| {
    let normal = (0..1024).map(|i| quantile((f64::from(i) + 0.5) / 1024.));
    let normal: Vec<f64> = normal.collect();
    let size = (normal.iter().map(|x| x * x).sum::<f64>() / 1024.).sqrt();
    normal.iter().map(|x| x / size).collect()
});

impl Default for Pattern {
    fn default() -> Self {
        Self {
            normal: NORMAL.clone(),
            moved: [0.; 2],
            age: 0.,
            largest: 0,
        }
    }
}

impl Pattern {
    /// Heaps of fair weather, 2 km apart at most, that have come `moved` metres to the
    /// east and north. No front and no large gap passes in them, so every place soon
    /// sees both sun and shade.
    pub fn fair(moved: [f64; 2], age: f64) -> Self {
        Self {
            moved,
            age,
            largest: FAIR,
            ..Self::default()
        }
    }
    /// Moves it on for `dt` seconds in a wind of m/s, that of about 2 km up. A
    /// wind that changes bends its way and never makes it jump.
    pub fn drift(&mut self, wind: [f64; 2], dt: f64) {
        for (way, wind) in self.moved.iter_mut().zip(wind) {
            *way += wind * dt;
        }
        self.age += dt;
    }
    /// Moves it at once.
    pub(crate) fn shift(&mut self, far: [f64; 2]) {
        self.moved = [0, 1].map(|k| self.moved[k] + far[k]);
    }
    /// Part of the way to a later one.
    pub(crate) fn part(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        Self {
            normal: self.normal.clone(),
            moved: [0, 1].map(|k| mix(self.moved[k], to.moved[k])),
            age: mix(self.age, to.age),
            largest: to.largest,
        }
    }

    /// Share of the sky covered over a place, m along the two axes of the wind,
    /// where `cover` is that of the cell. With all octaves it is 0 or 1, with
    /// none it is `cover`.
    pub fn cloud(&self, place: [f64; 2], octaves: usize, cover: f64) -> f64 {
        let (n, left) = self.read(place, octaves);
        let over = n - quantile(1. - cover.clamp(0., 1.));
        if left > 0. {
            below(over / left)
        } else {
            f64::from(over > 0.)
        }
    }

    /// How far it has come, m to the east and north.
    pub(crate) fn moved(&self) -> [f64; 2] {
        self.moved
    }
    /// The number of its largest wave: 0 for 64 km, and each next one is half as long.
    /// Two patterns of the same age are the same if they have the same one.
    pub fn largest(&self) -> usize {
        self.largest
    }
    /// How old it is, s. Its waves turn over with time.
    pub fn age(&self) -> f64 {
        self.age
    }
    /// A place as somebody has it who drifts along.
    pub(crate) fn within(&self, place: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|k| place[k] - self.moved[k])
    }
    /// The same as [`Self::cloud`] at such a place, and how thick the cloud is there:
    /// rain falls where that comes near 1.
    pub(crate) fn thick(&self, within: [f64; 2], octaves: usize, cover: f64) -> [f64; 2] {
        let place = [0, 1].map(|k| within[k] + self.moved[k]);
        let (n, _) = self.read(place, octaves);
        [self.cloud(place, octaves, cover), below(n)]
    }

    /// How much more cloud than usual there is around such a place, in deviations from
    /// what just makes one, or with `showers` from what just makes rain. Only waves of a
    /// km and more count.
    pub(crate) fn favours(&self, within: [f64; 2], cover: f64, showers: f64) -> f64 {
        let place = [0, 1].map(|k| within[k] + self.moved[k]);
        let (n, _) = self.read(place, BROAD);
        let edge = |cover: f64| quantile(1. - cover.clamp(LEAST, 1. - LEAST));
        n - (1. - showers) * edge(cover) - showers * edge(cover.min(WET))
    }

    /// Patches of thermals about 8 km across, with rolls roughly 3 km
    /// apart between them. Average along the wind instead of turning the
    /// noise around the chart origin when the wind changes.
    pub(crate) fn rolls(&self, [x, y]: [f64; 2], [u, v]: [f64; 2]) -> f64 {
        let group = self.lattice([x / 8000., y / 8000., self.age / 4000.], 3);
        let speed = u.hypot(v);
        if speed == 0. {
            return 0.65 * group + 0.8 * self.lattice([x / 3000., y / 3000., self.age / 2000.], 4);
        }
        let step = 2150. / speed.max(4.);
        let lines = (-2..=2)
            .map(|i| {
                let d = f64::from(i) * step;
                self.lattice(
                    [(x + d * u) / 3000., (y + d * v) / 3000., self.age / 2000.],
                    4,
                )
            })
            .sum::<f64>();
        0.65 * group + (0.16 + 0.15 * (speed / 4.).min(1.)) * lines
    }

    /// Share of the sky covered over the land around such a place, by the waves of 16 km and
    /// more. They count by `swing`, 0 to 1. A pattern of fair weather has none of them for
    /// anybody else.
    pub(crate) fn fields(&self, within: [f64; 2], cover: f64, swing: f64) -> f64 {
        let (n, left) = self.waves(within, 0, FIELDS);
        let rest = (1. - swing * swing * (1. - left * left)).sqrt();
        below((swing * n - quantile(1. - cover.clamp(0., 1.))) / rest)
    }

    /// What falls on a place over the mean of the cell, 0 or more, where so much of it
    /// comes in showers. The rest falls evenly out of all of the clouds, and nothing
    /// falls beside them.
    pub fn falls(&self, place: [f64; 2], octaves: usize, cover: f64, showers: f64) -> f64 {
        let mut falls = 0.;
        if showers > 0. {
            falls += showers * self.rain(place, octaves, cover);
        }
        if showers < 1. {
            let cover = cover.max(LEAST);
            falls += (1. - showers) * self.cloud(place, octaves, cover) / cover;
        }
        falls
    }
    /// Showers on a place over the mean of the cell, 0 or more. They fall out of the
    /// thickest of the clouds. Divide by [`Self::mean`] where the cell has to
    /// get exactly its share.
    pub fn rain(&self, place: [f64; 2], octaves: usize, cover: f64) -> f64 {
        let edge = quantile(1. - cover.clamp(LEAST, WET));
        self.heavy(place, octaves, edge) / expected(0., edge, 1.)
    }

    /// Mean of [`Self::rain`] over a square cell of `size` metres, from its
    /// lowest corner on: 1 on average, and up to a half off at one time. From
    /// 32 x 32 places in half a millisecond, so once per step of the weather.
    pub fn mean(&self, corner: [f64; 2], size: f64, cover: f64) -> f64 {
        let edge = quantile(1. - cover.clamp(LEAST, WET));
        let along = |i: usize| (i as f64 + 0.5) / 32. * size;
        let at = |i: usize| [corner[0] + along(i % 32), corner[1] + along(i / 32)];
        let sum: f64 = (0..1024).map(|i| self.heavy(at(i), 4, edge)).sum();
        sum / 1024. / expected(0., edge, 1.)
    }

    fn heavy(&self, place: [f64; 2], octaves: usize, edge: f64) -> f64 {
        let (n, left) = self.read(place, octaves);
        if left > 0. {
            expected(n, edge, left)
        } else {
            (n.exp() - edge.exp()).max(0.)
        }
    }

    /// Normal noise from the largest `octaves`, and the spread they leave out.
    fn read(&self, place: [f64; 2], octaves: usize) -> (f64, f64) {
        self.waves(self.within(place), self.largest, octaves)
    }
    /// The same at a place that drifts along, with waves from the `largest` one on.
    fn waves(&self, [x, y]: [f64; 2], largest: usize, octaves: usize) -> (f64, f64) {
        let power = |octave: usize| FADE.powi(octave as i32);
        let all = (power(largest) - power(OCTAVES)) / (1. - FADE);
        let (mut size, mut variance, mut sum, mut left) = (LARGEST, 1. / all, 0., 1.);
        for octave in 0..octaves.min(OCTAVES) {
            if octave >= largest {
                let life = size / (TURNOVER * (size / LARGEST).cbrt());
                let at = [x / size, y / size, self.age / life];
                sum += variance.sqrt() * self.lattice(at, octave as u64);
                left -= variance;
            }
            (size, variance) = (size / 2., variance * FADE);
        }
        // What rounding leaves of nothing is not a spread.
        (sum, if left > 1e-9 { left.sqrt() } else { 0. })
    }

    /// Smooth normal noise: corners of a lattice, brought back to variance 1.
    fn lattice(&self, at: [f64; 3], octave: u64) -> f64 {
        // `floor`, without the call that old processors need for it.
        let low = at.map(|a| a as i64 - i64::from(a < 0.));
        let t: [f64; 3] = std::array::from_fn(|i| at[i] - low[i] as f64);
        let s = t.map(|t| t * t * (3. - 2. * t));
        let (mut sum, mut squares) = (0., 0.);
        for corner in 0..8u64 {
            let mut hash = octave.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut weight = 1.;
            for i in 0..3 {
                let up = corner >> i & 1;
                weight *= if up == 1 { s[i] } else { 1. - s[i] };
                hash =
                    (hash ^ (low[i] as u64).wrapping_add(up)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
                hash ^= hash >> 32;
            }
            sum += weight * self.normal[hash as usize & 1023];
            squares += weight * weight;
        }
        sum / squares.sqrt()
    }
}

/// Mean of `max(0, e^x - e^edge)` over a normal `x` around `n` with a `spread`.
fn expected(n: f64, edge: f64, spread: f64) -> f64 {
    let over = (n - edge) / spread;
    (n + spread * spread / 2.).exp() * below(over + spread) - edge.exp() * below(over)
}

/// Share of a normal distribution below `x` (Abramowitz and Stegun 7.1.26).
pub(crate) fn below(x: f64) -> f64 {
    let t = 1. / (1. + 0.327_591_1 * x.abs() / 2f64.sqrt());
    let sum = [
        1.061_405_429,
        -1.453_152_027,
        1.421_413_741,
        -0.284_496_736,
        0.254_829_592,
    ]
    .iter()
    .fold(0., |sum, c| t * (sum + c));
    let tail = 0.5 * sum * (-x * x / 2.).exp();
    if x > 0. { 1. - tail } else { tail }
}

/// The value with a share `p` of a normal distribution below it (Abramowitz and
/// Stegun 26.2.23). Shares come back within 2e-4.
pub(crate) fn quantile(p: f64) -> f64 {
    let t = (-2. * p.min(1. - p).ln()).sqrt();
    if t.is_infinite() {
        return if p < 0.5 { -t } else { t };
    }
    let x = t
        - (2.515517 + t * (0.802853 + t * 0.010328))
            / (1. + t * (1.432788 + t * (0.189269 + t * 0.001308)));
    if p < 0.5 { -x } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_thermals_line_up_along_the_wind() {
        let pattern = Pattern::default();
        for wind in [[8., 0.], [0., 8.]] {
            let mut along = 0.;
            let mut across = 0.;
            for k in 0..1024 {
                let x = f64::from(k % 32) * 5777.;
                let y = f64::from(k / 32) * 5167.;
                let sample = |x, y| pattern.rolls([x, y], wind);
                let here = sample(x, y);
                let [u, v] = wind.map(|s| s * 300.);
                along += (sample(x + u, y + v) - here).powi(2);
                across += (sample(x - v, y + u) - here).powi(2);
            }
            assert!(
                across > 2. * along,
                "{wind:?}: {along} along, {across} across"
            );
        }
    }

    #[test]
    fn shares_come_back() {
        for i in 1..1000 {
            let p = f64::from(i) / 1000.;
            assert!((below(quantile(p)) - p).abs() < 2e-4, "{p}");
        }
    }

    #[test]
    fn an_empty_and_a_full_sky_are_even() {
        let mut p = Pattern::default();
        p.drift([-7., 3.], 5e4);
        for octaves in [0, 3, OCTAVES] {
            for i in 0..100 {
                let at = [f64::from(i) * 977., f64::from(i) * -1613.];
                assert_eq!(p.cloud(at, octaves, 0.), 0.);
                assert_eq!(p.cloud(at, octaves, 1.), 1.);
                assert!(p.rain(at, octaves, 0.).is_finite());
            }
        }
        assert!((p.cloud([0.; 2], 0, 0.3) - 0.3).abs() < 2e-4);
        assert!((p.rain([0.; 2], 0, 0.3) - 1.).abs() < 1e-9);
    }

    /// However many of its waves somebody sees, as much of the land is under clouds.
    #[test]
    fn fair_weather_has_its_share_of_clouds() {
        let p = Pattern::fair([3e3, -8e3], 500.);
        for octaves in [FAIR, FAIR + 2, OCTAVES] {
            let at = |i: usize| [(i % 200) as f64 * 710., (i / 200) as f64 * 710.];
            let sum: f64 = (0..40_000).map(|i| p.cloud(at(i), octaves, 0.25)).sum();
            assert!(
                (sum / 40_000. - 0.25).abs() < 0.03,
                "{octaves}: {}",
                sum / 40_000.
            );
        }
        // None of its waves is a large one.
        assert_eq!(p.read([0.; 2], FAIR), (0., 1.));
    }

    #[test]
    fn rain_falls_out_of_clouds() {
        let p = Pattern::default();
        for i in 0..20_000 {
            let at = [f64::from(i) * 1237., f64::from(i) * 311.];
            for cover in [0.05, 0.5] {
                assert!(p.rain(at, OCTAVES, cover) == 0. || p.cloud(at, OCTAVES, cover) == 1.);
            }
        }
    }

    /// However little cloud there is and however the rain falls: as much of it as the
    /// cell has, and all of it out of the clouds.
    #[test]
    fn nothing_falls_beside_the_clouds() {
        let p = Pattern::default();
        let at = |i: usize| [(i % 200) as f64 * 71e3, (i / 200) as f64 * 71e3];
        for cover in [0.02, 0.2, 0.5, 1.] {
            for showers in [0., 0.4, 1.] {
                let mut sum = 0.;
                for i in 0..40_000 {
                    let falls = p.falls(at(i), OCTAVES, cover, showers);
                    assert!(falls == 0. || p.cloud(at(i), OCTAVES, cover) == 1.);
                    sum += falls / 40_000.;
                }
                assert!((sum - 1.).abs() < 0.12, "{cover} {showers}: {sum}");
            }
        }
        // Rain out of a whole sky is even.
        assert_eq!(p.falls([3e3, 4e3], OCTAVES, 1., 0.), 1.);
    }

    #[test]
    fn a_change_of_the_wind_moves_nothing() {
        let mut p = Pattern::default();
        p.drift([20., 0.], 1e6);
        let read = |p: &Pattern| p.cloud([5e3, 9e3], 3, 0.4);
        let before = read(&p);
        p.drift([-20., 15.], 1.);
        assert!((read(&p) - before).abs() < 0.01);
    }

    /// Fields and gaps from place to place, and as much cloud on the whole.
    #[test]
    fn the_land_at_large_has_fields_and_gaps() {
        let p = Pattern::fair([3e3, -8e3], 500.);
        for cover in [0.1, 0.25, 0.6, 0.95] {
            let at = |i: usize| [(i % 200) as f64 * 7100., (i / 200) as f64 * 7100.];
            let all: Vec<f64> = (0..40_000).map(|i| p.fields(at(i), cover, 0.75)).collect();
            let mean = all.iter().sum::<f64>() / 40_000.;
            assert!((mean - cover).abs() < 0.03, "{cover}: {mean}");
            let swing = all.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / 40_000.;
            assert!(swing.sqrt() > 0.35 * cover * (1. - cover).sqrt(), "{swing}");
            assert!((p.fields(at(7), cover, 0.) - cover).abs() < 1e-3);
        }
        assert_eq!(p.fields([5e3; 2], 1., 0.75), 1.);
    }
}
