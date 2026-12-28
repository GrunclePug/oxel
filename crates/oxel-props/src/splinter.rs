//! Jagged fracture profiles for broken rods, shared by props and marker poles.
use oxel_bodies::{Rod, Stuff};
use std::f64::consts::TAU;

/// Sides of a round break profile, or four for each side of a square one.
pub const ROUND: usize = 24;

/// Bare material colour where a rod broke.
pub fn inside(stuff: &Stuff) -> [f32; 3] {
    if stuff.density < 1000. {
        [0.62, 0.42, 0.22]
    } else if stuff.density < 3000. {
        [0.38, 0.37, 0.35]
    } else {
        [0.3, 0.3, 0.3]
    }
}

/// How far the break at `y` lies above or below it at one place, m. Both parts get the same,
/// so they would fit together again. Wood tears along its fibres.
pub fn jag(rod: &Rod, y: f64, ring: usize, k: usize) -> f64 {
    let noise = |k: usize, salt: u64| {
        let mut h = y.to_bits() ^ u64::from(rod.seed) ^ (k as u64) << 40 ^ salt << 50;
        for _ in 0..3 {
            h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        }
        (h >> 11) as f64 / (1_u64 << 52) as f64 - 1.
    };
    let thick = rod.section.half[0];
    let k = k % ROUND;
    let fine = noise(k, 1 + ring as u64);
    if rod.stuff.density < 1000. {
        // A long tongue on one side, and single splinters.
        let way = TAU * (k as f64 / ROUND as f64 + 0.5 * noise(0, 9));
        let splinter = fine.powi(3).abs() * fine.signum();
        thick * (1.1 * way.cos() * [1., 0.55, 0.][ring] + 3.4 * splinter)
    } else if rod.stuff.density < 3000. {
        0.35 * thick * fine
    } else {
        0.
    }
}
