//! Smooth random land for maps that are written as functions.
use std::array::from_fn;

pub fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
/// 0 below `low`, 1 above `high`, without a corner at either.
pub fn smooth(low: f64, high: f64, v: f64) -> f64 {
    let t = ((v - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn post(x: i64, z: i64, salt: u64) -> f64 {
    // The finalizer of SplitMix64, so that neighbours share nothing.
    let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (z as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ salt;
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (h ^ (h >> 31)) as f64 / u64::MAX as f64 * 2. - 1.
}
/// From -1 to 1, with bumps about `size` metres wide.
pub fn bumps([x, z]: [f64; 2], size: f64, salt: u64) -> f64 {
    let [(i, u), (j, v)] = [x, z].map(|p| {
        let (p, whole) = (p / size, (p / size).floor());
        (whole as i64, smooth(0., 1., p - whole))
    });
    let row = |j| {
        let [a, b] = from_fn(|k| post(i + k as i64, j, salt));
        mix(a, b, u)
    };
    mix(row(j), row(j + 1), v)
}
/// Four sizes of bumps on top of each other, turned so that no grid shows.
pub fn hills(at: [f64; 2], size: f64, salt: u64) -> f64 {
    let (mut p, mut sum, mut share) = (at, 0., 0.5);
    for octave in 0..4 {
        sum += share * bumps(p, size, salt + octave);
        p = [1.6 * p[0] + 1.2 * p[1], 1.6 * p[1] - 1.2 * p[0]];
        share *= 0.45;
    }
    sum
}
