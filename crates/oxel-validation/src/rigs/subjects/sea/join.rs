//! Where tiles lie over the far sea: what the edge sends back, what it lets
//! through, and whether a player who moves changes the waves.
use super::{Rows, basin};
use oxel_hydro::sea::airy::{self, Wave};
use oxel_hydro::sea::far::{Places, Spot, Window};
use oxel_hydro::sea::rim::band;
use oxel_hydro::sea::surf::Surf;
use std::f64::consts::TAU;

/// Longest wave number times depth, and fewest cells per wave, that tiles
/// carry. Shorter waves are only drawn.
pub const SHORTEST: [f64; 2] = [2.9, 8.];
/// The storm of these tests: 4 m and 12 s, one sea for all.
pub fn storm(depth: f64, cell: f64, way: f64, spread: f64) -> Vec<Wave> {
    airy::sea(4., 12., 3.3, way, spread, 96, 11)
        .into_iter()
        .filter(|w| {
            let k = airy::number(w.omega, depth);
            k * depth < SHORTEST[0] && TAU / k > SHORTEST[1] * cell
        })
        .collect()
}
/// One step of a window that the far sea leads.
fn step(t: &mut Surf, sea: &Places) {
    let dt = t.longest();
    t.step_by(dt, sea.at(t.time + dt));
}
/// Fills tiles with the far sea of this moment.
pub fn flood(t: &mut Surf, window: &Window) {
    let time = t.time;
    t.fill(|x, z| window.spot(x, z, 0.).at(time));
}
#[derive(Clone, Default)]
struct Record {
    sum: Vec<[f64; 2]>,
    count: f64,
}
impl Record {
    fn see(&mut self, t: &Surf) {
        self.sum.resize(t.depth.len(), [0.; 2]);
        self.count += 1.;
        for (i, s) in self.sum.iter_mut().enumerate() {
            let z = t.level(i);
            *s = [s[0] + z, s[1] + z * z];
        }
    }
    fn height(&self, i: usize) -> f64 {
        let [a, b] = self.sum[i].map(|v| v / self.count);
        4. * (b - a * a).max(0.).sqrt()
    }
}

/// Waves of one period run into a band that knows nothing of them.
fn returned(period: f64, way: f64) -> f64 {
    let depth = 10.;
    let cell = 2.;
    let omega = TAU / period;
    let k = airy::number_in(omega, depth);
    let length = TAU / (k * way.cos());
    let [wide, most] = band(12., depth);
    // Between the two bands lie two wave lengths.
    let free = (2. * length).max(120.);
    let left = length.max(wide);
    let n = ((left + free + wide) / cell).ceil() as usize;
    let rows = if way == 0. {
        1
    } else {
        (TAU / (k * way.sin()) / cell).round() as usize
    };
    let mut t = Surf::new([n, rows], cell, |_, _| -depth);
    if way != 0. {
        t = t.endless();
    }
    let way = if way == 0. {
        0.
    } else {
        (TAU / k / (rows as f64 * cell)).asin()
    };
    let wave = basin::low(period, depth, 0.02, way);
    t.edges([[left, 1.5 * omega], [wide, most], [0.; 2], [0.; 2]]);
    let half = left + 0.5 * free;
    let sea = |x: f64, z: f64, time: f64| if x < half { wave(x, z, time) } else { [0.; 3] };
    t.fill(|_, _| [0.; 3]);
    let group = airy::group(omega, k, depth) * way.cos();
    let start = 3. * period + 2.5 * n as f64 * cell / group;
    let end = start + 6. * period;
    let kx = k * way.cos();
    let (from, to) = (
        ((left + 5.) / cell) as usize,
        ((left + free - 5.) / cell) as usize,
    );
    let mut parts = vec![[0f64; 2]; to - from];
    while t.time < start {
        t.step(t.longest(), sea);
    }
    let dt = period / (period / t.longest()).ceil();
    while t.time < end - 0.5 * dt {
        t.step(dt, sea);
        let (s, c) = (omega * t.time).sin_cos();
        for (i, p) in parts.iter_mut().enumerate() {
            let z = t.level(from + i);
            *p = [p[0] + z * c, p[1] + z * s];
        }
    }
    let [a, b] = basin::split(&parts, kx, cell);
    b.min(a) / a.max(b)
}
pub fn back_periods(periods: &[f64]) -> Rows {
    use rayon::prelude::*;
    let got: Vec<f64> = periods.par_iter().map(|&p| returned(p, 0.)).collect();
    vec![("join.back".into(), got.iter().copied().fold(0., f64::max))]
}
pub fn back_45_periods(periods: &[f64]) -> Rows {
    use rayon::prelude::*;
    let got: Vec<f64> = periods
        .par_iter()
        .map(|&p| returned(p, 45f64.to_radians()))
        .collect();
    vec![(
        "join.back.45".into(),
        (got.iter().map(|g| g * g).sum::<f64>() / got.len() as f64).sqrt(),
    )]
}

/// The storm crosses tiles on a flat bed, led on both sides.
pub fn through() -> Rows {
    let (depth, cell) = (10., 2.);
    let waves = storm(depth, cell, 0., 1e9);
    let window = Window::new([120, 1], [10., 10.], &waves, |_, _| -depth);
    let [wide, most] = band(12., depth);
    let long = 600. + 2. * wide;
    let mut t = Surf::new([(long / cell) as usize, 1], cell, |_, _| -depth);
    t.edge(wide, most, [true, true, false, false]);
    let sea = Places::new(&window, 0., t.band());
    flood(&mut t, &window);
    let all: Vec<Spot> = (0..t.depth.len())
        .map(|i| window.spot(t.at(i)[0], 0., 0.))
        .collect();
    let mut inside = Record::default();
    let mut outside = Record::default();
    let mut near = [0f64; 5];
    let mut next = 60.;
    while t.time < 1260. {
        step(&mut t, &sea);
        if t.time < next {
            continue;
        }
        next += 0.4;
        inside.see(&t);
        // The same sums for the drawn sea.
        let mut drawn = Surf::new(t.n, cell, |_, _| 0.);
        let turns = all[0].turns(t.time);
        for (d, s) in drawn.depth.iter_mut().zip(&all) {
            *d = s.when(&turns)[0]
        }
        outside.see(&drawn);
        for i in 0..t.depth.len() {
            if t.led(i) > 0.02 * most && t.led(i) < 0.5 * most {
                let (a, b) = (t.level(i), drawn.level(i));
                near = [
                    near[0] + 1.,
                    near[1] + a,
                    near[2] + b,
                    near[3] + a * b,
                    near[4] + a * a,
                ];
            }
        }
    }
    let n = t.depth.len();
    let ratio: Vec<f64> = (0..n)
        .map(|i| inside.height(i) / outside.height(i))
        .collect();
    let rms = |r: std::ops::Range<usize>, rec: &Record| {
        (r.clone().map(|i| rec.height(i).powi(2)).sum::<f64>() / r.len() as f64).sqrt()
    };
    let middle = n / 3..2 * n / 3;
    let edge = (wide / cell) as usize;
    let dip = ratio[..edge]
        .iter()
        .chain(&ratio[n - edge..])
        .copied()
        .fold(9., f64::min);
    // Likeness in the outgoing and incoming band.
    let like = {
        let (mut ab, mut aa, mut bb) = (0., 0., 0.);
        let turns_at: Vec<f64> = (0..200).map(|i| t.time + i as f64 * 0.7).collect();
        for time in turns_at {
            while t.time < time {
                step(&mut t, &sea)
            }
            let turns = all[0].turns(t.time);
            for i in (0..n).filter(|&i| t.led(i) > 0.) {
                let (a, b) = (t.level(i), all[i].when(&turns)[0]);
                ab += a * b;
                aa += a * a;
                bb += b * b;
            }
        }
        ab / (aa * bb).sqrt()
    };
    vec![
        (
            "join.through".into(),
            rms(middle.clone(), &inside) / rms(middle, &outside),
        ),
        ("join.dip".into(), dip),
        ("join.phase".into(), like),
    ]
}
/// The storm on one in fifty, tiles from a given depth on.
fn beach(waves: &[Wave], from: f64, cell: f64, end: f64) -> (Surf, Vec<f64>) {
    let bed = |x: f64, _: f64| -25. + x / 50.;
    let window = Window::new([1270, 1], [1., 10.], waves, bed);
    let foot = (25. - from) * 50.;
    let [wide, most] = band(12., from);
    let long = from * 50. + 200.;
    let mut t = Surf::new([(long / cell) as usize, 1], cell, |x, _| bed(x + foot, 0.));
    t.origin = [foot, 0.];
    t.rough = 0.02;
    t.edge(wide, most, [true, false, false, false]);
    let sea = Places::new(&window, 0., t.band());
    flood(&mut t, &window);
    let mut seen = Record::default();
    let mut next = 200.;
    while t.time < end {
        step(&mut t, &sea);
        if t.time > next {
            next += 0.4;
            seen.see(&t);
        }
    }
    let heights = (0..t.depth.len()).map(|i| seen.height(i)).collect();
    (t, heights)
}
pub fn near_depth() -> Rows {
    use rayon::prelude::*;
    let waves = storm(20., 2., 0., 1e9);
    let end = 2600.;
    let runs: Vec<_> = [(10., 2.), (20., 2.)]
        .par_iter()
        .map(|&(from, cell)| beach(&waves, from, cell, end))
        .collect();
    let at = |(t, heights): &(Surf, Vec<f64>), depth: f64| {
        heights[(((25. - depth) * 50. - t.origin[0]) / t.dx) as usize]
    };
    let depths: Vec<f64> = (0..17).map(|i| 1. + 0.25 * i as f64).collect();
    let ratio = depths
        .iter()
        .map(|&d| at(&runs[0], d) / at(&runs[1], d))
        .sum::<f64>()
        / depths.len() as f64;
    vec![("join.near".into(), ratio)]
}
pub fn near_cells() -> Rows {
    use rayon::prelude::*;
    let waves = storm(20., 2., 0., 1e9);
    let end = 2600.;
    let runs: Vec<_> = [(10., 2.), (10., 1.), (3., 1.), (3., 0.5)]
        .par_iter()
        .map(|&(from, cell)| beach(&waves, from, cell, end))
        .collect();
    let at = |(t, heights): &(Surf, Vec<f64>), depth: f64| {
        heights[(((25. - depth) * 50. - t.origin[0]) / t.dx) as usize]
    };
    let ratio = |a: usize, b: usize, depths: &[f64]| {
        depths
            .iter()
            .map(|&d| at(&runs[a], d) / at(&runs[b], d))
            .sum::<f64>()
            / depths.len() as f64
    };
    let outer: Vec<f64> = (0..15).map(|i| 1.5 + 0.25 * i as f64).collect();
    let inner: Vec<f64> = (0..8).map(|i| 0.5 + 0.25 * i as f64).collect();
    let coarse = [
        (ratio(0, 1, &outer) - 1.).abs(),
        (ratio(2, 3, &inner) - 1.).abs(),
    ];
    vec![("cells.surf".into(), coarse[0].max(coarse[1]))]
}
/// The storm with waves from many sides on one in fifty. The tiles follow a
/// body along the shore at `speed`. Heights in 1 to 5 m of water in the
/// middle, over those of the far sea at the same places and times.
pub fn follow(speed: f64, side: [f64; 2], high: f64, spread: f64) -> (Vec<f64>, Surf, f64) {
    let bed = |x: f64, _: f64| -10. + x / 50.;
    let cell = 2.;
    let waves: Vec<Wave> = storm(10., cell, 10f64.to_radians(), spread)
        .iter()
        .map(|w| Wave {
            height: w.height * high,
            ..*w
        })
        .collect();
    let window = Window::new([600, 1], [1., 10.], &waves, bed);
    let [wide, most] = band(12., 10.);
    let n = [290, 210];
    let mut t = Surf::new(n, cell, bed);
    t.rough = 0.02;
    let side = [side[0] * wide, side[1] * most];
    t.edges([[wide, most], [0.; 2], side, side]);
    let mut sea = Places::new(&window, 0., t.band());
    flood(&mut t, &window);
    let before = t.water() + t.outside.water;
    let bins = 14;
    let mut sums = vec![[0f64; 5]; bins];
    let (from, end) = (120., 420.);
    let mut next = from;
    while t.time < end {
        step(&mut t, &sea);
        let rows = ((speed * t.time - t.origin[1]) / cell) as usize;
        if rows > 0 {
            let time = t.time;
            t.slide(rows, |x, z| {
                let [l, u, w] = window.spot(x, z, 0.).at(time);
                [bed(x, z), l, u, w]
            });
            sea.follow(&window, 0., t.band());
        }
        if t.time < next {
            continue;
        }
        next += 1.;
        for z in (n[1] / 2 - 25..n[1] / 2 + 25).step_by(5) {
            for x in (60..240).step_by(2) {
                let i = x + z * n[0];
                let [px, pz] = t.at(i);
                let bin = ((-t.bed[i] - 1.) * 2.) as usize;
                let (a, b) = (t.level(i), window.spot(px, pz, 0.).at(t.time)[0]);
                if bin < bins && -t.bed[i] > 1. {
                    let s = &mut sums[bin];
                    *s = [s[0] + 1., s[1] + a, s[2] + a * a, s[3] + b, s[4] + b * b];
                }
            }
        }
    }
    let ratio = sums
        .iter()
        .map(|s| {
            ((s[2] / s[0] - (s[1] / s[0]).powi(2)) / (s[4] / s[0] - (s[3] / s[0]).powi(2))).sqrt()
        })
        .collect();
    let after = t.water() + t.outside.water;
    (ratio, t, (after - before) / before)
}
pub fn moves() -> Rows {
    use rayon::prelude::*;
    let runs: Vec<_> = [0., 10.]
        .par_iter()
        .map(|&v| follow(v, [1., 1.], 1., 20.))
        .collect();
    let ratio = runs[1]
        .0
        .iter()
        .zip(&runs[0].0)
        .take(8)
        .map(|(a, b)| a / b)
        .sum::<f64>()
        / 8.;
    vec![
        ("join.moves".into(), ratio),
        ("book.water".into(), runs[1].2.abs()),
    ]
}
