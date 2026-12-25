//! Turns a year of the weather into the numbers of `expected.json`, with the
//! definitions used on the measured data: means on a grid of 2.5 degrees, and
//! pressure four times a day with periods of 2 to 8 days kept. The example
//! `climate` of `terrain-sky` uses it too.
use rayon::prelude::*;
use std::f64::consts::TAU;
use std::ops::RangeInclusive;
use terrain_sky::{
    Weather,
    weather::{Aloft, LAYERS},
};

const ROWS: usize = 73;
const COLUMNS: usize = 144;
const DAYS: usize = 365;
/// Samples in a day and in a year.
const DAY: usize = 4;
const SAMPLES: usize = DAYS * DAY;
/// Rows from 40 to 60 degrees in each half.
const STORMS: [RangeInclusive<usize>; 2] = [12..=20, 52..=60];

const YEAR: [usize; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
pub const WINTER: [usize; 3] = [11, 0, 1];

/// What is averaged around each latitude: air at 2 m, K, wind to the east at
/// 200 hPa and at 10 m, m/s, rain and snow, mm/day, cloud cover, air at 850 and
/// at 500 hPa, K, light kept and heat sent out, W/m2, then wind to
/// the east, temperature, relative humidity and cover of each layer.
const SEEN: usize = 9 + 4 * LAYERS;

pub struct Year {
    /// Sums per month and latitude.
    sums: Vec<[[f64; SEEN]; ROWS]>,
    counts: [f64; 12],
    /// Pressure at sea level in the storm rows of the south, then the north.
    pressure: Vec<Vec<f64>>,
}

pub fn latitude(row: usize) -> f64 {
    -90. + 2.5 * row as f64
}
fn row(latitude: f64) -> usize {
    ((latitude + 90.) / 2.5).round() as usize
}
fn weight(row: usize) -> f64 {
    latitude(row).to_radians().cos()
}
fn mean(v: &[f64], rows: RangeInclusive<usize>) -> f64 {
    rows.clone().map(|r| v[r] * weight(r)).sum::<f64>() / rows.map(weight).sum::<f64>()
}
fn lowest(range: std::ops::Range<usize>, f: impl Fn(usize) -> f64) -> usize {
    let order = |a: &usize, b: &usize| f(*a).total_cmp(&f(*b));
    range.min_by(order).expect("a row")
}

/// Eastward wind and temperature at a pressure, between two layers.
fn at(sky: &Aloft, pressure: f64) -> [f64; 2] {
    let over = |i: usize| (sky.layers[i].pressure / pressure).ln();
    let above = (1..LAYERS).find(|&i| over(i) < 0.).unwrap_or(LAYERS - 1);
    let share = (over(above - 1) / (over(above - 1) - over(above))).clamp(0., 1.);
    let [low, high] =
        [above - 1, above].map(|i| [sky.layers[i].wind[0], sky.layers[i].temperature]);
    [0, 1].map(|i| low[i] + (high[i] - low[i]) * share)
}

fn seen(sky: &Aloft) -> [f64; SEEN] {
    let mut out = [0.; SEEN];
    out[..9].copy_from_slice(&[
        sky.temperature,
        at(sky, 2e4)[0],
        sky.wind[0],
        (sky.rain + sky.snow) * 86_400.,
        sky.cover,
        at(sky, 85e3)[1],
        at(sky, 50e3)[1],
        sky.kept,
        sky.sent,
    ]);
    for (i, l) in sky.layers.iter().enumerate() {
        // The weather knows no ice in the air, so neither does this.
        let full = 379.9 / l.pressure * (5417. * (1. / 273.15 - 1. / l.temperature)).exp();
        out[9 + 4 * i..][..4].copy_from_slice(&[
            l.wind[0],
            l.temperature,
            l.humidity / full,
            l.cover,
        ]);
    }
    out
}

impl Year {
    /// Watches some days in steps of `dt` seconds, 365 for all numbers. `each` is
    /// called once a day.
    pub fn watch(
        weather: &mut Weather,
        days: usize,
        dt: f64,
        mut each: impl FnMut(&mut Weather),
    ) -> Self {
        let mut year = Self {
            sums: vec![[[0.; SEEN]; ROWS]; 12],
            counts: [0.; 12],
            pressure: Vec::new(),
        };
        let steps = (86_400. / dt) as usize / DAY;
        for sample in 0..days * DAY {
            (0..steps).for_each(|_| weather.step(dt));
            year.sample(weather);
            if sample % DAY == DAY - 1 {
                each(weather);
            }
        }
        year
    }

    fn sample(&mut self, weather: &Weather) {
        let month = ((weather.time() / 86_400. / DAYS as f64).fract() * 12.) as usize;
        let row = |r: usize| {
            let mut sum = [0.; SEEN];
            let mut pressure = Vec::new();
            for c in 0..COLUMNS {
                let sky = weather.over(latitude(r), 2.5 * c as f64);
                let of = seen(&sky);
                sum.iter_mut()
                    .zip(of)
                    .for_each(|(s, x)| *s += x / COLUMNS as f64);
                if STORMS.iter().any(|s| s.contains(&r)) {
                    pressure.push(sky.sea_level);
                }
            }
            (sum, pressure)
        };
        let rows: Vec<_> = (0..ROWS).into_par_iter().map(row).collect();
        self.counts[month] += 1.;
        for (to, (from, _)) in self.sums[month].iter_mut().zip(&rows) {
            to.iter_mut().zip(from).for_each(|(to, from)| *to += from);
        }
        self.pressure
            .push(rows.into_iter().flat_map(|r| r.1).collect());
    }

    /// Mean of one thing seen around each latitude over some months.
    pub fn mean(&self, months: &[usize], what: usize) -> Vec<f64> {
        let count: f64 = months.iter().map(|&m| self.counts[m]).sum();
        let sum = |r: usize| months.iter().map(|&m| self.sums[m][r][what]).sum::<f64>();
        (0..ROWS).map(|r| sum(r) / count).collect()
    }

    /// Mean of one thing over the planet and everything watched.
    pub fn planet(&self, what: usize) -> f64 {
        let watched: Vec<usize> = YEAR.into_iter().filter(|&m| self.counts[m] > 0.).collect();
        mean(&self.mean(&watched, what), 0..=ROWS - 1)
    }

    /// All numbers with their ids.
    pub fn numbers(&self) -> Vec<(&'static str, f64)> {
        let [near, wind, rain] = [0, 2, 3].map(|what| self.mean(&YEAR, what));
        let jet = self.mean(&WINTER, 1);
        let fastest = lowest(row(10.) + 1..ROWS, |r| -jet[r]);
        let season = self.mean(&[6], 0)[row(45.)] - self.mean(&[0], 0)[row(45.)];
        // Fall of the temperature from 850 to 500 hPa, K/km.
        let lapse = |month: usize, lat: f64| {
            let [low, high] = [5, 6].map(|what| self.mean(&[month], what)[row(lat)]);
            let thick = 287.05 / 9.80665 * (low + high) / 2. * (850f64 / 500.).ln();
            (low - high) / thick * 1000.
        };
        // The dry belt is the driest latitude from 5 to 45 degrees, the second
        // wet belt the wettest one on its polar side. On the measured rain
        // this gives the numbers of `expected.json`.
        let belts = |south: bool| {
            let at = |r: usize| if south { rain[ROWS - 1 - r] } else { rain[r] };
            let dry = lowest(row(5.)..row(45.) + 1, at);
            [dry, lowest(dry..ROWS, |r| -at(r))].map(latitude)
        };
        let ([dry_n, wet_n], [dry_s, wet_s]) = (belts(false), belts(true));
        let [(storms_s, _), (storms_n, speed)] = self.storms();
        vec![
            ("w-t-mean", self.planet(0)),
            ("w-t-0", near[row(0.)]),
            ("w-t-30n", near[row(30.)]),
            ("w-t-30s", near[row(-30.)]),
            ("w-t-60n", near[row(60.)]),
            ("w-t-60s", near[row(-60.)]),
            ("w-t-80n", near[row(80.)]),
            ("w-season", season),
            ("w-jet", jet[fastest]),
            ("w-jet-lat", latitude(fastest)),
            ("w-trades-n", mean(&wind, row(7.5)..=row(20.))),
            ("w-trades-s", mean(&wind, row(-20.)..=row(-7.5))),
            ("w-west-n", mean(&wind, row(40.)..=row(55.))),
            ("w-west-s", mean(&wind, row(-55.)..=row(-40.))),
            ("w-rain", mean(&rain, 0..=ROWS - 1)),
            ("w-rain-peak", latitude(lowest(0..ROWS, |r| -rain[r]))),
            ("w-rain-dry-n", dry_n),
            ("w-rain-dry-s", dry_s),
            ("w-rain-storms-n", wet_n),
            ("w-rain-storms-s", wet_s),
            ("c-lapse-0", lapse(0, 0.)),
            ("c-lapse-30n-jul", lapse(6, 30.)),
            ("c-lapse-60n-jan", lapse(0, 60.)),
            ("w-storms-n", storms_n),
            ("w-storms-s", storms_s),
            ("w-storms-speed", speed),
        ]
    }

    /// Swing of the pressure with periods of 2 to 8 days in the winter of each
    /// half, hPa, and its speed eastwards, m/s: the shift that fits best after a day.
    fn storms(&self) -> [(f64, f64); 2] {
        assert_eq!(self.pressure.len(), SAMPLES, "a year of samples");
        let places = self.pressure[0].len();
        let wave = |i: usize| <[f64; 2]>::from((TAU * i as f64 / SAMPLES as f64).sin_cos());
        let wave: Vec<[f64; 2]> = (0..SAMPLES).map(wave).collect();
        let filter = |place: usize| {
            let mut out = vec![0.; SAMPLES];
            // Waves per year with periods from 8 down to 2 days.
            for f in 46..=182 {
                let turn = |t: usize| wave[f * t % SAMPLES];
                let part = |i: usize| {
                    let each = (0..SAMPLES).map(|t| self.pressure[t][place] * turn(t)[i]);
                    each.sum::<f64>() * 2. / SAMPLES as f64
                };
                let [s, c] = [0, 1].map(part);
                for (t, o) in out.iter_mut().enumerate() {
                    *o += s * turn(t)[0] + c * turn(t)[1];
                }
            }
            out
        };
        let swing: Vec<Vec<f64>> = (0..places).into_par_iter().map(filter).collect();
        let half = places / 2;
        let north: Vec<usize> = (0..59 * DAY).chain(334 * DAY..SAMPLES).collect();
        let south: Vec<usize> = (151 * DAY..243 * DAY).collect();
        [(0, south), (half, north)].map(|(from, times)| {
            let square = |p: usize| times.iter().map(|&t| swing[p][t].powi(2)).sum::<f64>();
            let square: f64 = (from..from + half).map(square).sum();
            let match_at = |shift: usize| -> f64 {
                let pair = |p: usize| {
                    let q = p - p % COLUMNS + (p % COLUMNS + COLUMNS - shift) % COLUMNS;
                    let times = times[..times.len() - DAY].iter();
                    times.map(|&t| swing[q][t] * swing[p][t + DAY]).sum::<f64>()
                };
                (from..from + half).map(pair).sum()
            };
            // Shifts of -20 to 20 columns of 2.5 degrees.
            let shift = lowest(0..41, |s| -match_at((s + COLUMNS - 20) % COLUMNS)) as f64 - 20.;
            let speed = shift * 2.5 * 111_195. * 50_f64.to_radians().cos() / 86_400.;
            ((square / (half * times.len()) as f64).sqrt() / 100., speed)
        })
    }
}
