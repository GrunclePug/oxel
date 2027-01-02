//! A body without air or water: craters of every size over old highlands, and
//! plains of lava that hold only the younger ones. Each place is computed
//! alone, so there is no globe to prepare, no order and no seam.
use crate::terrain::noise::{self, fbm, hash, ramp, unit};
use crate::terrain::sphere::*;

/// Radius of the Moon in m.
pub const MOON: f64 = 1_737_400.;
/// Craters wider than 1 km on 1 km² after 3.95 billion years, from the
/// chronology of Neukum, Ivanov and Hartmann 2001. Counts fall with the square
/// of the width, as on ground that is full of craters.
const MANY: f64 = 0.045;
/// Share of them that fell after the lava, 3.5 billion years ago.
const YOUNG: f64 = 0.11;

/// Cells of each size in widths of their smallest crater, so that ejecta reach
/// one cell at most.
const WIDE: f64 = 4.5;

/// Height against distance from the middle in radii, fresh, in m. Depth and
/// rim after Pike 1977, ejecta after McGetchin 1973.
fn profile(x: f64, wide: f64) -> f64 {
    let km = wide * 1e-3;
    let simple = km < 18.;
    let (deep, rim) = if simple {
        (196. * km.powf(1.01), 36. * km.powf(1.014))
    } else {
        (1044. * km.powf(0.301), 236. * km.powf(0.399))
    };
    if x >= 1. {
        return rim * x.powi(-3) * ramp(3., 1.6, x);
    }
    if simple {
        return rim - deep * (1. - x * x);
    }
    // Slumped walls, a flat floor and a peak in the middle.
    rim - deep * ramp(1., 0.62, x) + 0.35 * deep * ramp(0.22, 0., x)
}

/// Height in m and share of lava, without craters below `finest` metres.
pub fn moon(seed: u64, s: &Sphere, p: V3, finest: f64) -> (f64, f64) {
    let lava = |q: V3| ramp(0.32, 0.4, fbm(hash(seed, 200), q, 6e6, 6, 0.5));
    let here = lava(p);
    let (mut old, mut young) = (2200. * fbm(hash(seed, 201), p, 9e6, 9, 0.55), 0.);
    // Craters from `least` to twice that in each cell: the same at all sizes.
    let count = MANY * 0.75 * WIDE * WIDE;
    let none = (-count).exp();
    for level in 2..24u8 {
        let cell = pitch(level) * MOON / RADIUS;
        let least = cell / WIDE;
        if least < finest {
            break;
        }
        let at = s.cell(p, level);
        for k in 0..9 {
            let Some((id, _)) = s.resolve(Id {
                i: at.i + k % 3 - 1,
                j: at.j + k / 3 - 1,
                ..at
            }) else {
                continue;
            };
            let mut h = noise::of(hash(seed, 202), id);
            let mut left = unit(h) - none;
            let (mut term, mut n) = (none, 0.);
            while left > 0. {
                (n, h) = (n + 1., hash(h, 1));
                term *= count / n;
                left -= term;
                let c = s.at(
                    level,
                    id.face,
                    id.i as f64 + unit(hash(h, 2)),
                    id.j as f64 + unit(hash(h, 3)),
                );
                let wide = least / (1. - 0.75 * unit(hash(h, 4))).sqrt();
                let d = add(p, c, -1.);
                let x = dot(d, d).sqrt() * MOON / (0.5 * wide);
                if x >= 3. {
                    continue;
                }
                // Dust from small impacts wears craters down, small ones first.
                let age = unit(hash(h, 5));
                let worn = age.powf(0.7) * ramp(3e4, 100., wide).max(0.35);
                let z = profile(x, wide) * (1. - 0.93 * worn);
                if age < YOUNG { young += z } else { old += z }
            }
        }
    }
    (
        old * (1. - here) + (-2000. + 150. * fbm(hash(seed, 203), p, 1.2e6, 5, 0.5)) * here + young,
        here,
    )
}

/// A dry place where lava meets the highlands.
pub fn shore(seed: u64, s: &Sphere) -> V3 {
    let score = |k: u64| {
        let (z, a) = (
            unit(hash(seed, 2 * k)) - 0.5,
            std::f64::consts::TAU * unit(hash(seed, 2 * k + 1)),
        );
        let r = (1. - z * z).sqrt();
        let p = [r * a.cos(), r * a.sin(), z];
        ((moon(seed, s, p, 1e6).1 - 0.5).abs(), p)
    };
    (0..4000)
        .map(score)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("there are 4000 tries")
        .1
}
