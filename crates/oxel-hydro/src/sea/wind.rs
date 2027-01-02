//! How wind makes waves. The source terms are those of the University of
//! Miami Wave Model (Donelan et al. 2012), written anew after its open code
//! (MIT, github.com/umwm/umwm, notice in `LICENSE-UMWM.txt`), with few bins and a
//! step of minutes: growth and breaking of a bin are solved together, exactly for
//! constant factors.
use crate::sea::airy;
use crate::sea::surf::G;
use std::f64::consts::{PI, TAU};

/// Air over water density.
const AIR: f64 = 1.22e-3;
/// Share of the wind's push that reaches a wave: slower than the wind, against
/// it, and faster than it. The last one is the friction of still air on swell.
const SHELTER: [f64; 3] = [0.06, 0.1, 0.001];
/// Of what a breaking wave loses, this much times its own share goes to longer
/// waves.
const DOWN: f64 = 3.5;
pub const BINS: [usize; 2] = [24, 16];

/// The laws of one depth: numbers and speeds of every bin.
pub struct Bins {
    pub omega: Vec<f64>,
    pub k: Vec<f64>,
    pub group: Vec<f64>,
    /// Weight of a bin in the variance: k dk dtheta.
    pub weight: Vec<f64>,
    pub way: Vec<f64>,
    depth: f64,
}
impl Bins {
    pub fn new(depth: f64, lowest: f64, highest: f64) -> Self {
        let ratio = (highest / lowest).powf(1. / (BINS[0] - 1) as f64);
        let omega: Vec<f64> = (0..BINS[0])
            .map(|i| TAU * lowest * ratio.powi(i as i32))
            .collect();
        let k: Vec<f64> = omega.iter().map(|&w| airy::number(w, depth)).collect();
        let group: Vec<f64> = omega
            .iter()
            .zip(&k)
            .map(|(&w, &k)| airy::group(w, k, depth))
            .collect();
        let turn = TAU / BINS[1] as f64;
        let weight = (0..BINS[0])
            .map(|i| k[i] * omega[i] * ratio.ln() / group[i] * turn)
            .collect();
        let way = (0..BINS[1]).map(|j| (j as f64 + 0.5) * turn).collect();
        Self {
            omega,
            k,
            group,
            weight,
            way,
            depth,
        }
    }
}
/// Variance over number and direction, bins of one direction together.
pub type Spectrum = Vec<f64>;
pub fn calm() -> Spectrum {
    // Ripples from which everything grows.
    vec![1e-12; BINS[0] * BINS[1]]
}

/// Longest step within which a young sea grows as in short ones, to 3 %, s.
const LONGEST: f64 = 300.;
/// Wind over a spectrum for so many seconds. `wind` is the speed 10 m up, along x.
pub fn blow(e: &mut Spectrum, b: &Bins, wind: f64, dt: f64) {
    let steps = (dt / LONGEST).ceil().max(1.);
    (0..steps as usize).for_each(|_| puff(e, b, wind, dt / steps));
}
fn puff(e: &mut Spectrum, b: &Bins, wind: f64, dt: f64) {
    let [nf, nd] = BINS;
    let rub = 0.037 * wind;
    // Slopes of all longer waves, with the part that has a direction.
    let mut longer = vec![[0f64; 3]; nf];
    for f in 1..nf {
        let mut s = longer[f - 1];
        for d in 0..nd {
            let m = 0.5 * e[f - 1 + d * nf] * b.k[f - 1].powi(2) * b.weight[f - 1];
            let (sin, cos) = (2. * b.way[d]).sin_cos();
            s = [s[0] + m, s[1] + m * cos, s[2] + m * sin];
        }
        longer[f] = s;
    }
    // What a breaking bin hands down goes this far in the logarithm of f.
    let apart = (b.omega[1] / b.omega[0]).ln();
    let shift = 0.1553463 / apart;
    let (whole, part) = (shift as usize, shift.fract());
    for d in 0..nd {
        let way = b.way[d];
        let (sin, cos) = (2. * way).sin_cos();
        for f in (0..nf).rev() {
            let i = f + d * nf;
            let (k, w) = (b.k[f], b.omega[f]);
            let above = wind + rub / 0.4 * (PI / k / 10.).ln();
            let over = above.max(0.) * way.cos() - w / k;
            let factor = if over > 0. {
                SHELTER[0]
            } else if way.cos() < 0. {
                SHELTER[1]
            } else {
                SHELTER[2]
            };
            let push = factor * over * over.abs() * w * k / G * AIR;
            let bed = if k * b.depth < 20. {
                0.003 * k / (2. * k * b.depth).sinh()
            } else {
                0.
            };
            let grow = push - bed - 0.002 * AIR.sqrt() * rub * k - 4e-6 * k * k;
            let steep = 1. + 360. * (longer[f][0] + cos * longer[f][1] + sin * longer[f][2]);
            let crash = 42. * w * steep * steep * k.powf(9.6);
            let plunge = 1. / (0.2 * k * b.depth).tanh();
            let lose = crash * (plunge + DOWN);
            let from = e[i].max(1e-30);
            // de/dt = grow e - lose e^3.4
            let y = lose * from.powf(2.4);
            let r = 2.4 * grow * dt;
            let tail = w > TAU * 0.53 * G / wind.max(0.1);
            let to = if tail {
                // Short waves live from hand to mouth: wind in, foam out.
                (grow.max(0.) / (crash * plunge)).powf(1. / 2.4)
            } else if r.abs() < 1e-6 {
                from / (1. + 2.4 * y * dt).powf(1. / 2.4)
            } else {
                let more = r.min(600.).exp_m1();
                from * ((1. + more) / (1. + y / grow * more)).powf(1. / 2.4)
            };
            let lost = if tail {
                DOWN * crash * to.powf(3.4) * dt * b.weight[f]
            } else {
                (from + grow * 0.5 * (from + to) * dt - to).max(0.) * b.weight[f] * DOWN
                    / (plunge + DOWN)
            };
            e[i] = to;
            for (step, share) in [(whole, 1. - part), (whole + 1, part)] {
                let low = f.saturating_sub(step);
                e[low + d * nf] += lost * share / b.weight[low];
            }
        }
    }
}
/// Significant height and peak period.
pub fn height(e: &Spectrum, b: &Bins) -> [f64; 2] {
    let nf = BINS[0];
    let of: Vec<f64> = (0..nf)
        .map(|f| (0..BINS[1]).map(|d| e[f + d * nf]).sum::<f64>() * b.weight[f])
        .collect();
    // Energy per frequency, whose bins widen with f.
    let per: Vec<f64> = (0..nf).map(|f| of[f] / b.omega[f]).collect();
    let top = (1..nf - 1)
        .max_by(|&a, &c| per[a].total_cmp(&per[c]))
        .expect("there are more than two frequencies");
    let (l, m, r) = (per[top - 1].ln(), per[top].ln(), per[top + 1].ln());
    let off = 0.5 * (l - r) / (l - 2. * m + r);
    let omega = b.omega[top] * (b.omega[1] / b.omega[0]).powf(off);
    [4. * of.iter().sum::<f64>().sqrt(), TAU / omega]
}
/// A sea on which steady wind blows from a straight coast.
pub fn fetch(wind: f64, length: f64, depth: f64) -> [f64; 2] {
    let b = Bins::new(depth, 0.35 * (G / wind) / TAU, 1.);
    let n = 20;
    let dx = length / n as f64;
    let mut cells = vec![calm(); n];
    let fastest = b.group.iter().copied().fold(0., f64::max);
    let dt = (0.8 * dx / fastest).min(600.);
    let nf = BINS[0];
    let mut time = 0.;
    while time < 4. * length / (0.25 * G / (TAU / 3.)).min(3.) {
        for x in (0..n).rev() {
            for i in 0..nf * BINS[1] {
                let c = b.group[i % nf] * b.way[i / nf].cos() * dt / dx;
                let from = if c > 0. {
                    if x > 0 { cells[x - 1][i] } else { 0. }
                } else {
                    cells[(x + 1).min(n - 1)][i]
                };
                // Waves against the wind change little, so order matters little.
                cells[x][i] += c.abs() * (from - cells[x][i]);
            }
        }
        for e in &mut cells {
            blow(e, &b, wind, dt)
        }
        time += dt;
    }
    height(&cells[n - 1], &b)
}
/// Wind on an endless calm sea.
pub fn duration(wind: f64, time: f64, dt: f64) -> [f64; 2] {
    let b = Bins::new(4000., 0.35 * (G / wind) / TAU, 1.);
    let mut e = calm();
    for _ in 0..(time / dt).round() as usize {
        blow(&mut e, &b, wind, dt)
    }
    height(&e, &b)
}
/// Way over which swell loses a third of its height, km.
pub fn swell(period: f64) -> f64 {
    let b = Bins::new(4000., 0.04, 1.);
    let f = (0..BINS[0])
        .min_by(|&a, &c| {
            (TAU / b.omega[a] - period)
                .abs()
                .total_cmp(&(TAU / b.omega[c] - period).abs())
        })
        .expect("there are frequencies");
    let mut e = vec![0.; BINS[0] * BINS[1]];
    e[f] = 0.5f64.powi(2) / 16. / b.weight[f];
    let from = height(&e, &b)[0];
    let day = 86400.;
    for _ in 0..240 {
        blow(&mut e, &b, 0., day / 24.)
    }
    let rate = (from / height(&e, &b)[0]).ln() / (10. * day);
    1.5f64.ln() / rate * b.group[f] / 1000.
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rigs step for ten minutes. Shorter steps must say the same.
    #[test]
    fn the_sea_grows_alike_at_every_step() {
        for hours in [1., 6., 24.] {
            let [fine, period] = duration(15., hours * 3600., 60.);
            for dt in [300., 600., 1200.] {
                let [high, long] = duration(15., hours * 3600., dt);
                eprintln!(
                    "{hours} h in steps of {dt} s: {high:.3} m, {long:.2} s, against {fine:.3} m, {period:.2} s"
                );
                assert!((high / fine - 1.).abs() < 0.05 && (long / period - 1.).abs() < 0.05);
            }
        }
    }
    /// Wind takes from waves that run against it a hundred times as fast as from
    /// those that only outrun it.
    #[test]
    fn a_wave_against_the_wind_dies_first() {
        let b = Bins::new(4000., 0.04, 1.);
        let left = |d: usize| {
            let mut e = vec![0.; BINS[0] * BINS[1]];
            e[4 + d * BINS[0]] = 1e-3;
            (0..144).for_each(|_| blow(&mut e, &b, 5., 600.));
            e[4 + d * BINS[0]] / 1e-3
        };
        let (with, against) = (left(0), left(BINS[1] / 2));
        eprintln!("after a day {with:.3} of it with the wind, {against:.3} against it");
        assert!(with > 0.9 && against < 0.1);
    }
}
