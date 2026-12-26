//! What shows when a tree has fallen: the plate of roots and soil it tore
//! out, and the torn end of a stem that broke.
use super::array::*;
use super::{
    foliage::UP,
    mesh::{Detail, Part, Skin},
    pictures::BARK,
    stand::{dice, unit},
    surface::{self, Surface},
};
use crate::math::PI;

/// Even bumps from 0 to 1 over a plane, one a unit.
fn noise(seed: u32, x: f64, z: f64) -> f64 {
    let (i, k) = (x.floor(), z.floor());
    let ease = |t: f64| t * t * (3. - 2. * t);
    let (u, v) = (ease(x - i), ease(z - k));
    let at = |di: i32, dk: i32| {
        let cell = (i as i32 + di).wrapping_mul(7919) ^ (k as i32 + dk).wrapping_mul(104_729);
        dice(seed ^ 0x51ed, cell as u32)
    };
    let row = |dk| at(0, dk) + u * (at(1, dk) - at(0, dk));
    row(0) + v * (row(1) - row(0))
}

/// A tree's plate in the frame of the tree, foot of the stem at the origin
/// and Y along the stem: a ragged disk of soil, `radius` wide at the surface
/// and `depth` deep at the middle, with thick roots that stick out.
pub fn plate(radius: f64, depth: f64, seed: u32, detail: Detail) -> Vec<Part> {
    let mut soil = Skin::new(surface::bare(Surface::Soil, "soil"));
    let mut root = Skin::new(surface::bare(Surface::Bark, "root"));
    let (sectors, rows, roots, sides, pieces) = match detail {
        Detail::Near => (56, 14, 64, 5, 7),
        Detail::Middle => (22, 5, 22, 3, 3),
        Detail::Far => (9, 2, 7, 3, 1),
    };
    // Torn, not cut: long bays and short jags.
    let phase = |i: u32| 2. * PI * dice(seed, i);
    let rim = |a: f64| {
        let waves = 0.09 * (3. * a + phase(1)).sin()
            + 0.07 * (5. * a + phase(2)).sin()
            + 0.05 * (11. * a + phase(3)).sin()
            + 0.04 * (19. * a + phase(4)).sin();
        radius * (0.88 + waves)
    };
    // Clods of a quarter and of a tenth of the plate.
    let lump = |x: f64, z: f64| {
        let clods = |size: f64, i: u32| noise(seed + i, x / (size * radius), z / (size * radius));
        depth * (0.34 * clods(0.28, 0) + 0.18 * clods(0.11, 1) - 0.26)
    };
    // Jags fade towards the middle.
    let at = |a: f64, s: f64| s * (0.88 * radius + (rim(a) - 0.88 * radius) * s * s);
    let under = |a: f64, s: f64| {
        let r = at(a, s);
        let (x, z) = (r * a.cos(), r * a.sin());
        let y = -depth * (1. - s * s) - lump(x, z) * (1. - 0.6 * s);
        [x, y.min(-0.05 * depth), z]
    };
    let above = |a: f64, s: f64| {
        let r = at(a, s);
        let (x, z) = (r * a.cos(), r * a.sin());
        [x, 0.02 * radius * (1. - s) + 0.15 * lump(x, z), z]
    };
    // The forest floor on top, bare soil below.
    for (over, side) in [(true, 1.), (false, -1.)] {
        let at = |i: usize, k: usize| {
            let a = 2. * PI * (k % sectors) as f64 / sectors as f64;
            let s = i as f64 / rows as f64;
            if over { above(a, s) } else { under(a, s) }
        };
        let first = soil.part.vertices.len() as u32;
        for i in 0..=rows {
            for k in 0..sectors {
                let (out, round) = (
                    sub(at((i + 1).min(rows), k), at(i.max(1) - 1, k)),
                    sub(at(i.max(1), k + 1), at(i.max(1), k + sectors - 1)),
                );
                let n = scale(unit(cross(round, out)), side);
                let speck = dice(seed, 400 + (i * sectors + k) as u32);
                let speck = if over {
                    0.3 * speck
                } else {
                    0.25 + 0.75 * speck
                };
                let [x, _, z] = at(i, k);
                soil.tone = speck.clamp(0., 1.);
                soil.vertex(at(i, k), n, [x, z], 0., 0, 0.);
            }
        }
        for i in 0..rows as u32 {
            for k in 0..sectors as u32 {
                let row = |i: u32, k: u32| first + i * sectors as u32 + k % sectors as u32;
                let (a, b, c, d) = (row(i, k), row(i, k + 1), row(i + 1, k), row(i + 1, k + 1));
                if i > 0 {
                    soil.face(a, b, c)
                }
                soil.face(b, d, c);
            }
        }
    }
    // Wide roots run out along the underside and past the rim, half in the
    // soil. The rest are thin and leave it anywhere. The thickest come first,
    // so every detail has them.
    let wide = if detail == Detail::Near { 18 } else { 7 };
    for i in 0..roots {
        let roll = |k: u32| dice(seed, 1000 + 16 * i as u32 + k);
        let a = i as f64 * 2.399_963 + 0.3 * roll(0);
        let level = i < wide;
        let (from, to, thick) = if level {
            let end = rim(a) * (1.1 + 0.45 * roll(1));
            let y = under(a, 0.85)[1] - 0.1 * depth * roll(2);
            (
                under(a, 0.1),
                [end * a.cos(), y, end * a.sin()],
                radius * (0.075 - 0.045 * i as f64 / wide as f64),
            )
        } else {
            let s = 0.2 + 0.78 * roll(1).sqrt();
            let foot = under(a, s);
            let out = unit([
                s * a.cos() + 0.7 * (roll(6) - 0.5),
                -1.1 + s,
                s * a.sin() + 0.7 * (roll(7) - 0.5),
            ]);
            let long = radius * (0.1 + 0.3 * roll(2) * roll(3));
            (
                sub(foot, scale(out, 0.1 * depth)),
                add(foot, scale(out, long)),
                radius * (0.006 + 0.014 * roll(3)),
            )
        };
        let way = unit(sub(to, from));
        let side = unit(cross(way, if level { UP } else { [0.3, 0.1, 0.9] }));
        let other = cross(side, way);
        let long = norm(sub(to, from));
        let rings: Vec<_> = (0..=pieces)
            .map(|k| {
                let t = k as f64 / pieces as f64;
                // It winds, and more towards its end.
                let wind = 0.09 * long * t * (7. * t + 6. * roll(4)).sin();
                let sag = 0.06 * long * t * (5. * t + 6. * roll(5)).sin();
                let mut p = add(add(from, scale(way, long * t)), scale(side, wind));
                let out = p[0].hypot(p[2]) / rim(p[2].atan2(p[0]));
                if level && out < 0.9 {
                    // Half out of the soil that it held.
                    p[1] = p[1].min(under(p[2].atan2(p[0]), out)[1] - 0.3 * thick)
                }
                (
                    add(p, scale(other, sag)),
                    thick * (1. - 0.72 * t),
                    long * t,
                    0.,
                    0.,
                )
            })
            .collect();
        root.rings(&rings, [side, other], sides, 0);
        // A broken root ends in a point.
        let &(end, r, along, ..) = rings.last().expect("rings");
        let last = root.part.vertices.len() as u32 - sides as u32 - 1;
        let tip = root.vertex(add(end, scale(way, 2.5 * r)), way, [0., along], 0., 0, 0.);
        for k in 0..sides as u32 {
            root.face(last + k, last + k + 1, tip)
        }
    }
    vec![soil.part, root.part]
}

/// The end of a stem that a saw left, `diameter` thick, looking up Y from the
/// origin.
pub fn sawn(diameter: f64) -> Part {
    let mut wood = Skin::new(surface::bare(Surface::Rings, "sawn"));
    const ROUND: u32 = 14;
    // The picture has one end that fills it.
    let wide = wood
        .part
        .material
        .pages
        .map_or(1., |p| f64::from(BARK[usize::from(p[0])].metres));
    let middle = wood.vertex([0.; 3], UP, [0.5 * wide; 2], 0., 0, 0.);
    for k in 0..ROUND {
        let (s, c) = (2. * PI * f64::from(k) / f64::from(ROUND)).sin_cos();
        let r = 0.5 * diameter;
        let on = [c, s].map(|v| 0.5 * wide * (1. + 0.98 * v));
        wood.vertex([r * c, 0., r * s], UP, on, 0., 0, 0.);
    }
    for k in 0..ROUND {
        wood.face(middle, middle + 1 + (k + 1) % ROUND, middle + 1 + k);
    }
    wood.part
}
/// The torn end of a stem that is `diameter` thick there: splinters on a
/// rough face that looks up Y, its rim at the height of the origin.
pub fn wound(diameter: f64, seed: u32) -> Part {
    let mut wood = Skin::new(surface::bare(Surface::Wood, "torn"));
    let r = 0.5 * diameter;
    let spot = |rho: f64, a: f64, y: f64| [rho * a.cos(), y, rho * a.sin()];
    let mut put = |p: [V3; 3], index: u32| {
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        wood.tone = dice(seed, index);
        let v = p.map(|p| wood.vertex(p, n, [p[0] + 0.7 * p[2], p[1]], 0., 0, 0.));
        wood.face(v[0], v[1], v[2]);
    };
    // The face, higher on the side that tore last.
    let tore = 2. * PI * dice(seed, 0);
    let high = |rho: f64, a: f64, i: u32| {
        r * (0.35 * (a - tore).cos() * rho / r + 0.35 * dice(seed, 20 + i))
    };
    const ROUND: u32 = 14;
    let at = |ring: u32, k: u32| {
        let a = 2. * PI * (k % ROUND) as f64 / ROUND as f64;
        match ring {
            0 => [0., high(0., a, 0), 0.],
            1 => spot(0.55 * r, a, high(0.55 * r, a, 1 + k % ROUND)),
            _ => spot(r, a, 0.),
        }
    };
    for k in 0..ROUND {
        put([at(0, 0), at(1, k + 1), at(1, k)], 100 + k);
        put([at(1, k), at(1, k + 1), at(2, k)], 120 + k);
        put([at(1, k + 1), at(2, k + 1), at(2, k)], 140 + k);
    }
    // Splinters stand along the grain, three sides each.
    for i in 0..26 {
        let roll = |k: u32| dice(seed, 200 + 8 * i + k);
        let a = i as f64 * 2.399_963;
        let rho = r * (0.93 * ((i as f64 + 0.5) / 26.).sqrt());
        let last = 0.5 + 0.5 * (a - tore).cos();
        let long = diameter * (0.12 + 0.3 * roll(0) + 0.7 * last * roll(1).powi(2));
        let wide = r * (0.1 + 0.1 * roll(2));
        let foot = high(rho, a, 1 + i % ROUND) - 0.25 * r;
        let tip = add(
            spot(rho, a, foot + long),
            scale([roll(3) - 0.5, 0., roll(4) - 0.5], 0.3 * long),
        );
        let corner = |k: u32| {
            let b = a + 2. * PI * k as f64 / 3.;
            // Broad along the rings, thin across them.
            let (across, along) = (0.6 * wide * (b - a).cos(), 1.9 * wide * (b - a).sin());
            let p = spot(rho + across, a, foot);
            [p[0] - along * a.sin(), p[1], p[2] + along * a.cos()]
        };
        for k in 0..3 {
            put([corner(k + 1), corner(k), tip], 500 + 3 * i + k)
        }
    }
    wood.part
}
