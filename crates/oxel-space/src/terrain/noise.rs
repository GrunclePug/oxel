//! Hashes and gradient noise from integers and plain arithmetic.
use crate::terrain::sphere::{Id, RADIUS, V3};

pub fn hash(a: u64, b: u64) -> u64 {
    let mut h = a ^ b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}
/// The largest whole number below, for numbers that fit in an `i64`. Without
/// SSE 4.1 the one of the standard library is a call.
#[inline]
pub fn floor(x: f64) -> f64 {
    let i = x as i64 as f64;
    if i > x { i - 1. } else { i }
}
/// The same for numbers that fit in an `i32`.
#[inline]
pub fn floor32(x: f32) -> f32 {
    let i = x as i32 as f32;
    if i > x { i - 1. } else { i }
}
/// Uniform in 0..1.
pub fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}
pub fn of(seed: u64, id: Id) -> u64 {
    hash(
        hash(seed, (id.level as u64) << 8 | id.face as u64),
        (id.i as u32 as u64) << 32 | id.j as u32 as u64,
    )
}

/// Gradient noise about -1..1 at a point of the sphere, `wave` metres long.
pub fn at(seed: u64, p: V3, wave: f64) -> f64 {
    raw(seed, p.map(|v| v * (RADIUS / wave)))
}

/// The usual size of `at`: the root of its mean square.
pub const USUAL: f64 = 0.305;

pub fn raw(seed: u64, p: V3) -> f64 {
    let b = p.map(floor);
    let f = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
    let w = f.map(|t| t * t * t * (t * (6. * t - 15.) + 10.));
    let b = b.map(|v| v as i64 as u64);
    let mut sum = 0.;
    for z in 0..2u64 {
        let hz = hash(seed, b[2].wrapping_add(z));
        for y in 0..2u64 {
            let hy = hash(hz, b[1].wrapping_add(y));
            for x in 0..2u64 {
                let h = hash(hy, b[0].wrapping_add(x));
                let g = [
                    (h & 0x1f_ffff) as f64,
                    (h >> 21 & 0x1f_ffff) as f64,
                    (h >> 42 & 0x1f_ffff) as f64,
                ]
                .map(|v| v / 1_048_575.5 - 1.);
                let d = [f[0] - x as f64, f[1] - y as f64, f[2] - z as f64];
                let k = |a: f64, o: u64| if o == 0 { 1. - a } else { a };
                sum += (g[0] * d[0] + g[1] * d[1] + g[2] * d[2])
                    * k(w[0], x)
                    * k(w[1], y)
                    * k(w[2], z);
            }
        }
    }
    1.6 * sum
}

/// Octaves from `wave` down, each half as long and `gain` as strong. The sum
/// is scaled to a spread near that of one octave.
pub fn fbm(seed: u64, p: V3, wave: f64, octaves: u32, gain: f64) -> f64 {
    let (mut sum, mut a, mut l, mut norm) = (0., 1., wave, 0.);
    for k in 0..octaves {
        sum += a * at(seed.wrapping_add(k as u64), p, l);
        norm += a * a;
        a *= gain;
        l *= 0.5;
    }
    sum / f64::sqrt(norm)
}

/// The octaves of `fbm` whose waves lie in `from..to`, with the same weights,
/// so that parts made at different places add up to the whole.
pub fn part(
    seed: u64,
    p: V3,
    wave: f64,
    octaves: u32,
    gain: f64,
    waves: std::ops::Range<f64>,
) -> f64 {
    let (mut sum, mut a, mut l, mut norm) = (0., 1., wave, 0.);
    for k in 0..octaves {
        if waves.contains(&l) {
            sum += a * at(seed.wrapping_add(k as u64), p, l);
        }
        norm += a * a;
        a *= gain;
        l *= 0.5;
    }
    sum / f64::sqrt(norm)
}

/// Three independent noises, to bend a place before asking for others.
pub fn warp(seed: u64, p: V3, wave: f64, octaves: u32, metres: f64) -> V3 {
    let d: V3 = std::array::from_fn(|k| fbm(seed ^ (0x51 + k as u64) << 40, p, wave, octaves, 0.5));
    crate::terrain::sphere::unit(crate::terrain::sphere::add(p, d, metres / RADIUS))
}

pub fn ramp(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
