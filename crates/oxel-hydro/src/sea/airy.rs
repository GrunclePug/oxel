//! Waves that need no water: speeds, spectra, steady long waves and the sum
//! of many.
use crate::sea::surf::G;
use std::f64::consts::{PI, TAU};

/// Wave number of a period over a depth, as real waves have it.
pub fn number(omega: f64, depth: f64) -> f64 {
    let deep = omega * omega / G;
    let x = deep * depth;
    // Guo 2002, then Newton.
    let mut k = deep / (1. - (-x.powf(1.25)).exp()).powf(0.4);
    for _ in 0..4 {
        let t = (k * depth).tanh();
        k -= (G * k * t - omega * omega) / (G * t + G * k * depth * (1. - t * t));
    }
    k
}
/// The same as the cells near a body have it, where the pressure of vertical
/// motion is the parabolic one of Serre, Green and Naghdi with the better speeds
/// of Bonneton et al. 2011.
pub fn number_in(omega: f64, depth: f64) -> f64 {
    const ALPHA: f64 = 1.159;
    let w = omega * omega * depth / G;
    let (a, b) = ((ALPHA - 1.) / 3., 1. - ALPHA / 3. * w);
    (((b * b + 4. * a * w).sqrt() - b) / (2. * a)).sqrt() / depth
}
/// Speed of the energy.
pub fn group(omega: f64, k: f64, depth: f64) -> f64 {
    let x = 2. * k * depth;
    0.5 * omega / k * (1. + if x < 500. { x / x.sinh() } else { 0. })
}

/// One wave of a sea: direction in radians from x towards z.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    pub omega: f64,
    pub way: f64,
    /// From trough to crest, m.
    pub height: f64,
    pub phase: f64,
}
/// Even random numbers, the same on each run.
pub fn chance(seed: u64) -> f64 {
    let mut x = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}
/// Energy over frequency, shape only (JONSWAP; sharpness 1 is a full sea).
pub fn jonswap(omega: f64, peak: f64, sharp: f64) -> f64 {
    let s = if omega > peak { 0.09 } else { 0.07 };
    omega.powi(-5)
        * (-1.25 * (peak / omega).powi(4)).exp()
        * sharp.powf((-((omega / peak - 1.) / s).powi(2) / 2.).exp())
}
/// A sea of `count` waves of equal energy. Their directions spread as
/// cos^2s(half the angle); the draws are spaced evenly, then moved a little,
/// so that few waves already fill the spectrum and none is a multiple of another.
pub fn sea(
    significant: f64,
    period: f64,
    sharp: f64,
    way: f64,
    spread: f64,
    count: usize,
    seed: u64,
) -> Vec<Wave> {
    let peak = TAU / period;
    let steps = 4000;
    let at = |i: usize| peak * (0.5 + 3. * i as f64 / steps as f64);
    let part: Vec<f64> = (0..steps).map(|i| jonswap(at(i), peak, sharp)).collect();
    let all: f64 = part.iter().sum();
    let mut across: Vec<f64> = (0..2000)
        .map(|i| {
            (PI * ((i as f64 + 0.5) / 2000. - 0.5))
                .cos()
                .powf(2. * spread)
        })
        .collect();
    let whole: f64 = across.iter().sum();
    across.iter_mut().for_each(|a| *a /= whole);
    let pick = |list: &[f64], sum: f64, share: f64| {
        let mut left = share * sum;
        list.iter()
            .position(|p| {
                left -= p;
                left <= 0.
            })
            .unwrap_or(list.len() - 1)
    };
    let height = significant / (2. * count as f64).sqrt();
    (0..count)
        .map(|i| {
            let draw = |k: u64| chance(seed * 1_000_003 + 7 * i as u64 + k);
            let f = pick(&part, all, (i as f64 + draw(0)) / count as f64);
            // Golden steps give neighbours in frequency different directions.
            let d = (i as f64 * 0.618_033_988_75 + 0.5 * draw(1) / (count as f64).sqrt()).fract();
            let d = pick(&across, 1., d);
            let angle = if spread > 500. {
                0.
            } else {
                TAU * ((d as f64 + 0.5) / 2000. - 0.5)
            };
            Wave {
                omega: at(f),
                way: way + angle,
                height,
                phase: TAU * draw(2),
            }
        })
        .collect()
}

/// A steady wave of finite height over a flat bed, exact for the pressure of
/// Serre, Green and Naghdi: peaked crests, long troughs.
pub struct Cnoidal {
    pub depth: f64,
    pub speed: f64,
    pub length: f64,
    m: f64,
    roots: [f64; 3],
    quarter: f64,
}
/// Complete elliptic integrals K and E, from 1 - m.
fn elliptic(rest: f64) -> [f64; 2] {
    let (mut a, mut b, mut sum, mut two) = (1., rest.sqrt(), 0.5 * (1. - rest), 0.5);
    for _ in 0..30 {
        let c = 0.5 * (a - b);
        (a, b) = (0.5 * (a + b), (a * b).sqrt());
        two *= 2.;
        sum += two * c * c;
    }
    let k = PI / (2. * a);
    [k, k * (1. - sum)]
}
/// Jacobi's cn.
fn cn(u: f64, rest: f64) -> f64 {
    let mut a = [0.; 24];
    let mut c = [0.; 24];
    (a[0], c[0]) = (1., (1. - rest).sqrt());
    let mut b = rest.sqrt();
    let mut n = 0;
    while c[n].abs() > 1e-13 && n < 22 {
        a[n + 1] = 0.5 * (a[n] + b);
        c[n + 1] = 0.5 * (a[n] - b);
        b = (a[n] * b).sqrt();
        n += 1;
    }
    let mut phi = (1u64 << n) as f64 * a[n] * u;
    for k in (1..=n).rev() {
        phi = 0.5 * (phi + (c[k] / a[k] * phi.sin()).clamp(-1., 1.).asin());
    }
    phi.cos()
}
impl Cnoidal {
    pub fn new(depth: f64, height: f64, period: f64) -> Self {
        let make = |t: f64| {
            let rest = (-t).exp();
            let m = 1. - rest;
            let [k, e] = elliptic(rest);
            let low = depth - height / m * e / k;
            let high = low + height / m;
            let roots = [low, high - height, high];
            let product = roots[0] * roots[1] * roots[2];
            let length = 4. * k / (3. * (height / m) / product).sqrt();
            let speed = (G * product).sqrt() / depth;
            Self {
                depth,
                speed,
                length,
                m: rest,
                roots,
                quarter: k,
            }
        };
        let (mut a, mut b) = (1e-6, 34.);
        for _ in 0..80 {
            let t = 0.5 * (a + b);
            let w = make(t);
            if w.roots[0] <= 0. || w.length / w.speed < period {
                a = t
            } else {
                b = t
            }
        }
        make(0.5 * (a + b))
    }
    /// Level over the mean, and velocity without a mean transport.
    pub fn at(&self, x: f64, t: f64) -> [f64; 2] {
        let turn = ((x - self.speed * t) / self.length).rem_euclid(1.);
        let c = cn(2. * self.quarter * turn, self.m);
        let h = self.roots[1] + (self.roots[2] - self.roots[1]) * c * c;
        [h - self.depth, self.speed * (1. - self.depth / h)]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_steady_wave_has_its_height_mean_and_period() {
        for (d, h, t) in [(0.4, 0.125, 2.), (0.4, 0.128, 5.), (0.36, 0.041, 3.333)] {
            let w = Cnoidal::new(d, h, t);
            let v: Vec<f64> = (0..4000)
                .map(|i| w.at(w.length * i as f64 / 4000., 0.)[0])
                .collect();
            let (a, b) = v
                .iter()
                .fold((f64::MAX, f64::MIN), |s, &x| (s.0.min(x), s.1.max(x)));
            assert!((b - a - h).abs() < 1e-5 && (w.length / w.speed - t).abs() < 1e-6);
            assert!(
                v.iter().sum::<f64>().abs() / 4000. < 1e-6,
                "mean {}",
                v.iter().sum::<f64>() / 4000.
            );
        }
    }
    #[test]
    fn numbers_solve_their_laws() {
        for h in [0.1, 2., 50., 4000.] {
            for t in [1., 5., 15.] {
                let w = TAU / t;
                let k = number(w, h);
                assert!((G * k * (k * h).tanh() / (w * w) - 1.).abs() < 1e-9);
            }
        }
    }
}
