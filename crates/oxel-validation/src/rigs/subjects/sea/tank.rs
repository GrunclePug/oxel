//! Long narrow tanks: one row of cells.
use super::Rows;
use oxel_hydro::sea::airy::{self, Cnoidal, Wave};
use oxel_hydro::sea::surf::{G, Surf};
use std::f64::consts::TAU;

/// A tank whose first `band` metres are led by a given wave.
pub struct Tank<'a> {
    pub cell: f64,
    pub length: f64,
    pub bed: &'a (dyn Fn(f64) -> f64 + Sync),
    pub rough: f64,
    pub band: f64,
    /// Strength of the band, 1/s.
    pub most: f64,
}
impl Tank<'_> {
    pub fn surf(&self) -> Surf {
        let n = (self.length / self.cell).round() as usize;
        let mut t = Surf::new([n, 1], self.cell, |x, _| (self.bed)(x));
        t.rough = self.rough;
        t.fill(|_, _| [0.; 3]);
        if self.band > 0. {
            t.edge(self.band, self.most, [true, false, false, false]);
        }
        t
    }
    /// Runs to `end` and calls `see` about every `every` seconds from `from` on.
    pub fn run(
        &self,
        t: &mut Surf,
        wave: &dyn Fn(f64, f64) -> [f64; 2],
        from: f64,
        end: f64,
        every: f64,
        mut see: impl FnMut(&Surf),
    ) {
        let mut next = from;
        while t.time < end {
            // A step that divides the time between two looks.
            let dt = t.longest().min(every);
            let ramp = |time: f64| (time / 4.).min(1.);
            t.step(dt, |x, _, time| {
                let [level, u] = wave(x, time);
                [level * ramp(time), u * ramp(time), 0.]
            });
            if t.time >= next {
                see(t);
                next += every;
            }
        }
    }
}
/// Heights from trough to crest and mean level over a whole number of periods.
struct Heights {
    top: Vec<f64>,
    low: Vec<f64>,
    sum: Vec<f64>,
    count: f64,
}
impl Heights {
    fn new(n: usize) -> Self {
        Self {
            top: vec![f64::MIN; n],
            low: vec![f64::MAX; n],
            sum: vec![0.; n],
            count: 0.,
        }
    }
    fn see(&mut self, t: &Surf) {
        self.count += 1.;
        for i in 0..self.top.len() {
            let z = if t.depth[i] > 1e-4 {
                t.level(i)
            } else {
                t.bed[i]
            };
            self.top[i] = self.top[i].max(z);
            self.low[i] = self.low[i].min(z);
            self.sum[i] += z;
        }
    }
    fn height(&self, i: usize) -> f64 {
        self.top[i] - self.low[i]
    }
}

/// Regular waves of finite height on a plane beach. Gives height and mean level by
/// place, seen from the foot of the slope.
pub struct Beach {
    pub depth: f64,
    pub slope: f64,
    pub height: f64,
    pub period: f64,
    pub cell: f64,
}
impl Beach {
    pub fn run(&self, periods: f64) -> (impl Fn(f64) -> [f64; 2], [f64; 2]) {
        let w = Cnoidal::new(self.depth, self.height, self.period);
        let foot = 2.5 * w.length.min(6. * self.depth / self.slope);
        let (d, s) = (self.depth, self.slope);
        let bed = move |x: f64| -d + (x - foot).max(0.) * s;
        let f = Tank {
            cell: self.cell,
            length: foot + (d + 1.2 * self.height) / s,
            bed: &bed,
            rough: 0.01,
            band: w.length.min(0.8 * foot),
            most: 4. * TAU / self.period,
        };
        let mut t = f.surf();
        let mut seen = Heights::new(t.n[0]);
        let from = periods * self.period;
        f.run(
            &mut t,
            &|x, time| w.at(x, time),
            from,
            from + 5. * self.period,
            self.period / 50.,
            |t| seen.see(t),
        );
        let cell = self.cell;
        let best = (0..t.n[0])
            .filter(|&i| (i as f64) * cell > foot - 0.5 * d / s * 0.2)
            .max_by(|&a, &b| seen.height(a).total_cmp(&seen.height(b)))
            .expect("the tank reaches beyond the foot of the beach");
        let highest = [(best as f64 + 0.5) * cell - foot, seen.height(best)];
        (
            move |x: f64| {
                let i = ((x + foot) / cell) as usize;
                [seen.height(i), seen.sum[i] / seen.count]
            },
            highest,
        )
    }
}
pub fn ting_kirby(cell: f64) -> Rows {
    let mut out = vec![];
    // No height was read off for the plunging wave at 8 m.
    for (name, period, height, first) in [("spill", 2., 0.125, 8), ("plunge", 5., 0.128, 9)] {
        let b = Beach {
            depth: 0.4,
            slope: 1. / 35.,
            height,
            period,
            cell,
        };
        let (at, best) = b.run(if period < 3. { 20. } else { 10. });
        // Their x starts 0.7 m behind the foot.
        out.push((format!("{name}.place"), best[0] - 0.7));
        out.push((format!("{name}.height"), best[1]));
        for x in first..=11 {
            out.push((format!("{name}.{x}"), at(x as f64 + 0.7)[0]));
        }
        out.push((format!("{name}.level"), at(11.7)[1]));
    }
    out
}
pub fn hansen_svendsen(cell: f64) -> Rows {
    let mut out = vec![];
    for (name, period, height) in [("hs3", 3.333, 0.041), ("hs6", 1.667, 0.071)] {
        let b = Beach {
            depth: 0.36,
            slope: 1. / 34.26,
            height,
            period,
            cell,
        };
        let (_, best) = b.run(18.);
        out.push((format!("{name}.place"), best[0]));
        out.push((format!("{name}.height"), best[1]));
    }
    out
}
/// Solitary waves on the beach of Synolakis.
pub fn solitary(cell: f64) -> Rows {
    let mut out = vec![];
    for (name, high) in [("low", 0.0185), ("high", 0.3)] {
        let slope = 1. / 19.85;
        let shore = 60.;
        let bed = move |x: f64| (-1f64).max((x - shore) * slope);
        let f = Tank {
            cell,
            length: shore + 16.,
            bed: &bed,
            rough: 0.01 * 0.3f64.powf(-1. / 6.) / 0.3f64.powf(0.).max(1.),
            band: 0.,
            most: 0.,
        };
        let mut t = f.surf();
        // Depth is 1 m here and about 0.3 m in the tank: roughness grows with length^(1/6).
        t.rough = 0.01 * (1f64 / 0.25).powf(1. / 6.);
        let g = (0.75f64 * high).sqrt();
        let start = shore - 19.85 - 20f64.sqrt().acosh() / g;
        let c = (G * (1. + high)).sqrt();
        t.fill(|x, _| {
            let e = high / (g * (x - start)).cosh().powi(2);
            [e, c * e / (1. + e), 0.]
        });
        let mut top = 0f64;
        let unit = 1. / G.sqrt();
        let mut next = 0;
        let looks = [15., 20.];
        let end = if high < 0.1 { 80. } else { 60. };
        f.run(&mut t, &|_, _| [0.; 2], 0., end * unit, 0.02, |t| {
            for i in 0..t.n[0] {
                if t.depth[i] > 1e-3 {
                    top = top.max(t.level(i));
                }
            }
            if high > 0.1 && next < 2 && t.time >= looks[next] * unit {
                let best = (0..t.n[0])
                    .max_by(|&a, &b| {
                        t.level(a)
                            .min(t.depth[a] * 9.)
                            .total_cmp(&t.level(b).min(t.depth[b] * 9.))
                    })
                    .expect("the tank has cells");
                out.push((format!("solitary.crest.{}", looks[next]), t.level(best)));
                out.push((
                    format!("solitary.place.{}", looks[next]),
                    shore - t.at(best)[0],
                ));
                next += 1;
            }
        });
        out.push((format!("runup.{name}"), top));
    }
    out
}
/// Height kept and speed of low waves over a flat bed.
pub fn plain() -> Rows {
    let mut out = vec![];
    for kh in [1., 2.] {
        let (depth, k) = (1., kh);
        let length = TAU / k;
        let omega = (G * k * (k * depth).tanh()).sqrt();
        // A closed ring would be best; a long tank with the band does it.
        let cell = length / 16.;
        let own = airy::number_in(omega, depth);
        let a = 0.002;
        let bed = |_: f64| -1.;
        let f = Tank {
            cell,
            length: 34. * length,
            bed: &bed,
            rough: 0.,
            band: 2. * length,
            most: 2. * omega,
        };
        let mut t = f.surf();
        let end = 26. * TAU / omega * 2.2;
        let mut parts = vec![[0f64; 2]; t.n[0]];
        f.run(
            &mut t,
            &|x, time| {
                let e = a * (own * x - omega * time).cos();
                [e, omega / own * e / (depth + e)]
            },
            end - 6. * TAU / omega,
            end,
            0.02,
            |t| {
                let (s, c) = (omega * t.time).sin_cos();
                for (i, p) in parts.iter_mut().enumerate() {
                    let z = t.level(i);
                    *p = [p[0] + z * c, p[1] + z * s];
                }
            },
        );
        let (i, j) = (3 * 16, 13 * 16);
        let size = |i: usize| parts[i][0].hypot(parts[i][1]);
        let turn = |i: usize| parts[i][1].atan2(parts[i][0]);
        // Whole turns between the two places are known from Airy to a third.
        let cells = 8;
        let mut sum = 0.;
        for m in (i..j).step_by(cells) {
            let d = turn(m + cells) - turn(m);
            let guess = k * cells as f64 * cell;
            sum += guess + (d - guess + TAU / 2.).rem_euclid(TAU) - TAU / 2.;
        }
        let found = sum / ((j - i) as f64 * cell);
        out.push((format!("tile.speed.kh{kh}"), k / found));
        if kh == 1. {
            out.push(("tile.keep".into(), size(j) / size(i)));
        }
    }
    out
}
/// The gauges over the bar, from a table: error over wave height, with one
/// shift of time for all.
pub fn bar(cell: f64) -> Rows {
    let table = include_str!("../../../../../oxel-hydro/data/sea/bar.csv");
    let rows: Vec<Vec<f64>> = table
        .lines()
        .filter(|l| !l.starts_with(['#', 't']))
        .map(|l| {
            l.split(',')
                .map(|v| v.parse().expect("bar.csv holds numbers"))
                .collect()
        })
        .collect();
    let places = [3.04, 9.44, 20.04, 26.04, 30.44, 37.04];
    let bed = |x: f64| -> f64 {
        let up = |a: f64, b: f64, p: f64, q: f64| p + (q - p) * ((x - a) / (b - a)).clamp(0., 1.);
        if x < 25. {
            up(11.01, 23.04, -0.8, -0.2)
        } else if x < 35. {
            up(27.04, 33.07, -0.2, -0.8)
        } else {
            up(42., 62., -0.8, 0.1)
        }
    };
    let (height, period) = (0.04, 2.857);
    let w = Cnoidal::new(0.8, height, period);
    // The wave maker stood at the start. Here the band lies before it.
    let before = 12.;
    let moved = move |x: f64| bed(x - before);
    let f = Tank {
        cell,
        length: 72. + before,
        bed: &moved,
        rough: 0.01,
        band: 10.,
        most: 3. * TAU / period,
    };
    let mut t = f.surf();
    let mut seen: Vec<(f64, [f64; 6])> = vec![];
    f.run(
        &mut t,
        &|x, time| w.at(x, time),
        24. * period,
        34. * period,
        0.02,
        |t| {
            seen.push((
                t.time,
                places.map(|x| t.level(((x + before) / cell) as usize)),
            ));
        },
    );
    let model = |time: f64, k: usize| {
        let i = seen
            .partition_point(|s| s.0 < time)
            .clamp(1, seen.len() - 1);
        let (a, b) = (&seen[i - 1], &seen[i]);
        let s = (time - a.0) / (b.0 - a.0);
        a.1[k] + s * (b.1[k] - a.1[k])
    };
    // The last four periods of the record, all waves there.
    let from = 70. - 4. * period;
    let part: Vec<&Vec<f64>> = rows.iter().filter(|r| r[0] >= from).collect();
    let error = |shift: f64, k: usize| {
        let mean = part.iter().map(|r| r[k + 1]).sum::<f64>() / part.len() as f64;
        let own = part
            .iter()
            .map(|r| model(r[0] - from + shift, k))
            .sum::<f64>()
            / part.len() as f64;
        (part
            .iter()
            .map(|r| (model(r[0] - from + shift, k) - own - r[k + 1] + mean).powi(2))
            .sum::<f64>()
            / part.len() as f64)
            .sqrt()
            / height
    };
    let first = seen[0].0;
    let best = (0..200)
        .map(|i| first + period * i as f64 / 200.)
        .min_by(|a, b| {
            let sum = |s: f64| (0..6).map(|k| error(s, k)).sum::<f64>();
            sum(*a).total_cmp(&sum(*b))
        })
        .expect("there are 200 shifts");
    (2..6)
        .map(|k| (format!("bar.{}", places[k]), error(best, k)))
        .collect()
}
/// Goda's index: height over depth where waves break, for a subset of `(slope, steepness)` cases.
pub fn index_cases(cases: &[(f64, f64)]) -> Rows {
    use rayon::prelude::*;
    let errors: Vec<f64> = cases
        .par_iter()
        .map(|&(slope, wanted)| {
            // Offshore depth 1 m. The period follows from the depth where it breaks.
            let height = if slope > 0.03 { 0.2 } else { 0.25 };
            let mut period: f64 = (0.4 * TAU / (G * wanted)).sqrt();
            let mut got = [0.; 2];
            for _ in 0..2 {
                let b = Beach {
                    depth: 1.,
                    slope,
                    height,
                    period,
                    cell: 0.05,
                };
                let (_, best) = b.run(10.);
                let depth = 1. - best[0] * slope;
                got = [best[1] / depth, depth / (G * period * period / TAU)];
                period = (depth * TAU / (G * wanted)).sqrt();
            }
            let goda = 0.17 / got[1]
                * (1.
                    - (-1.5 * std::f64::consts::PI * got[1] * (1. + 11. * slope.powf(4. / 3.)))
                        .exp());
            got[0] / goda - 1.
        })
        .collect();
    vec![(
        "breaker.index".into(),
        (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt(),
    )]
}
/// Random waves of Mase and Kirby.
pub fn random(cell: f64) -> Rows {
    let (depth, slope, foot) = (0.47, 0.05, 6.);
    let waves: Vec<Wave> = airy::sea(0.0661, 1., 1., 0., 1e9, 80, 3);
    let bed = |x: f64| -depth + (x - foot).max(0.) * slope;
    let f = Tank {
        cell,
        length: foot + 10.5,
        bed: &bed,
        rough: 0.01,
        band: 3.,
        most: 8.,
    };
    let mut t = f.surf();
    let sums: Vec<[f64; 2]> = waves
        .iter()
        .map(|w| {
            let k = airy::number_in(w.omega, depth);
            [k, w.omega / k]
        })
        .collect();
    let mut seen: Vec<Vec<f64>> = vec![vec![]; 4];
    let still = [0.1, 0.075, 0.05, 0.025];
    f.run(
        &mut t,
        &|x, time| {
            let (mut e, mut q) = (0., 0.);
            for (w, [k, c]) in waves.iter().zip(&sums) {
                let a = 0.5 * w.height * (k * x - w.omega * time + w.phase).cos();
                e += a;
                q += a * c;
            }
            [e, q / (depth + e)]
        },
        30.,
        330.,
        0.05,
        |t| {
            for (s, h) in seen.iter_mut().zip(still) {
                s.push(t.level(((foot + (depth - h) / slope) / cell) as usize));
            }
        },
    );
    let mut out = vec![];
    for (s, h) in seen.iter_mut().zip(still) {
        let mean = s.iter().sum::<f64>() / s.len() as f64;
        s.iter_mut().for_each(|v| *v -= mean);
        let power = |p: i32, v: &[f64]| v.iter().map(|x| x.powi(p)).sum::<f64>() / v.len() as f64;
        let size = power(2, s).sqrt();
        out.push((format!("random.{}", h * 100.), 8f64.sqrt() * size));
        if h == 0.05 {
            out.push(("random.skew".into(), power(3, s) / size.powi(3)));
            out.push(("random.saw".into(), -power(3, &hilbert(s)) / size.powi(3)));
        }
    }
    out
}
/// The same signal, each part a quarter turn later.
fn hilbert(s: &[f64]) -> Vec<f64> {
    use num_complex::Complex64;
    let n = s.len();
    let mut plan = rustfft::FftPlanner::new();
    let mut v: Vec<Complex64> = s.iter().map(|&x| Complex64::new(x, 0.)).collect();
    plan.plan_fft_forward(n).process(&mut v);
    for (i, c) in v.iter_mut().enumerate() {
        let side = if i == 0 || 2 * i == n {
            0.
        } else if 2 * i < n {
            1.
        } else {
            -1.
        };
        *c *= Complex64::new(0., -side);
    }
    plan.plan_fft_inverse(n).process(&mut v);
    v.iter().map(|c| c.re / n as f64).collect()
}
