//! The shape that cloth takes when it hangs still.
use super::{DOWN, Rows, all, places, wade};
use crate::tick;
use glam::{DVec2, DVec3};
use oxel_bodies::cloth::{Cloth, Fabric, Form, Sheet, Solid, Weave, place::MOST};
use std::f64::consts::PI;

/// Lets it settle for `time` seconds, or until nothing moves by 2 mm/s.
fn settle(c: &mut Cloth, dt: f64, most: f32, time: f64, slow: f64, solids: &mut [Solid]) {
    let (mut t, mut quiet) = (0., 0.);
    while t < time && quiet < 0.15 {
        let before = c.x.clone();
        wade(c, dt, most, DOWN, slow, solids);
        t += dt;
        let went: f64 =
            c.x.iter()
                .zip(&before)
                .map(|(a, b)| a.distance_squared(*b))
                .sum();
        let rms = (went / c.weave.sheet.count() as f64).sqrt();
        quiet = if rms < 2e-3 * dt { quiet + dt } else { 0. };
    }
}

/// Angle of the chord of a strip that is clamped level, by its overhang over
/// (B/w)^(1/3). It is as long as things in a game are.
fn chord(over: f64) -> f64 {
    const CELLS: usize = 10;
    let (long, weight) = (1., 0.2);
    // The first bend stands for half a cell on each side of it, so the clamp ends
    // half a cell before it.
    let cell = long / (CELLS as f64 + 0.5);
    let bend = weight * 9.81 * (long / over).powi(3);
    let f = Fabric {
        dry: [0., 1.],
        crimp: 0.,
        stretch: [1e5; 2],
        ..Fabric::woven(weight, 1e-3, [bend; 3], 1e3)
    };
    let sheet = Sheet::rectangle([CELLS + 2, 2], cell, &f);
    let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, 0., p.y));
    for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let k = c.weave.at(i, j);
        c.weave.weigh(k, 0.);
    }
    settle(&mut c, tick(), MOST, 6., 0.05, &mut []);
    let a = 0.5 * (c.x[c.weave.at(0, 0)] + c.x[c.weave.at(1, 0)]);
    let b = c.x[c.weave.at(CELLS + 1, 0)];
    (a.y - b.y).atan2(b.x - a.x).to_degrees()
}
pub fn strip() -> Rows {
    all([1., 1.5, 2.5, 3., 4.], |o| {
        (format!("bend.chord.{o}"), chord(o))
    })
}

/// How far the shadow of a cloth reaches in each of 720 directions, and its
/// area.
fn shadow(c: &Cloth) -> (Vec<f64>, f64) {
    const N: usize = 600;
    let x: Vec<DVec2> = places(c).iter().map(|x| DVec2::new(x.x, x.z)).collect();
    let sides = c.weave.sheet.triangles();
    let far = sides
        .iter()
        .flatten()
        .map(|k| x[*k].length())
        .fold(0., f64::max);
    let (cell, mid) = (2.06 * far / N as f64, N as f64 / 2.);
    let mut dark = vec![false; N * N];
    for t in &sides {
        let p = t.map(|k| x[k] / cell + mid);
        let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        let area = (p[1] - p[0]).perp_dot(p[2] - p[0]);
        for j in lo.y.floor() as usize..=(hi.y.ceil() as usize).min(N - 1) {
            for i in lo.x.floor() as usize..=(hi.x.ceil() as usize).min(N - 1) {
                let q = DVec2::new(i as f64 + 0.5, j as f64 + 0.5);
                let side = |a: usize, b: usize| (p[b] - p[a]).perp_dot(q - p[a]) * area.signum();
                dark[j * N + i] |= side(0, 1) >= 0. && side(1, 2) >= 0. && side(2, 0) >= 0.;
            }
        }
    }
    let area = dark.iter().filter(|d| **d).count() as f64 * cell * cell;
    let reach = |k: usize| {
        let way = DVec2::from_angle(k as f64 * PI / 360.);
        let seen = |r: &f64| {
            let q = way * *r / cell + mid;
            dark[q.y as usize * N + q.x as usize]
        };
        let steps = (2.02 * far / cell) as usize;
        (0..=steps)
            .rev()
            .map(|n| 0.5 * cell * n as f64)
            .find(seen)
            .unwrap_or(0.)
    };
    ((0..720).map(reach).collect(), area)
}
/// Maxima of an outline that stand out by more than `least` on both sides.
fn folds(edge: &[f64], least: f64) -> usize {
    let start = (0..edge.len())
        .min_by(|&a, &b| edge[a].total_cmp(&edge[b]))
        .expect("the outline has points");
    let (mut count, mut low, mut high, mut up) = (0, edge[start], edge[start], true);
    for k in 0..=edge.len() {
        let r = edge[(start + k) % edge.len()];
        (low, high) = if up {
            (low, high.max(r))
        } else {
            (low.min(r), high)
        };
        if up && r < high - least {
            count += usize::from(high - low > least);
            (up, low) = (false, r);
        } else if !up && r > low + least {
            (up, high) = (true, r);
        }
    }
    count
}
/// A round cloth of 30 cm on a round table of 18 cm: how much of what hangs over
/// lies in its shadow, in %, and how many folds it throws.
fn drape(f: &Fabric, cell: f64, most: f32) -> (f64, usize) {
    const TABLE: f64 = 0.09;
    const ROUND: f64 = 0.15;
    const WAVES: [(f64, f64); 5] = [(3., 1.), (5., 2.), (7., 0.), (8., 4.), (11., 0.)];
    let table = Form::Cylinder(TABLE as f32, 0.01);
    let mut solids = [Solid {
        grip: 1.,
        ..Solid::fixed(table, DVec3::Y * -0.01)
    }];
    let mut c = Cloth::new(Weave::new(Sheet::disc(ROUND, cell, f), *f), |p| {
        // Nothing is ever quite flat.
        let a = p.y.atan2(p.x);
        let wave: f64 = WAVES.iter().map(|&(n, b)| (n * a + b).sin()).sum();
        DVec3::new(p.x, f.thick + 2e-4 * p.length() / ROUND * wave, p.y)
    });
    settle(&mut c, tick(), most, 4., 0.1, &mut solids);
    let (edge, area) = shadow(&c);
    let of = |r: f64| PI * r * r;
    (
        100. * (area - of(TABLE)) / (of(ROUND) - of(TABLE)),
        folds(&edge, 0.02 * ROUND),
    )
}
/// Weight, thickness, bending in warp, weft and on the bias, shear, and what the
/// tester read. For those of Petrak the bias was not measured: the mean of both.
#[rustfmt::skip]
const FABRICS: [(&str, f64, f64, [f64; 3], f64); 11] = [
    ("W1", 0.152, 0.33e-3, [8.0e-6, 5.7e-6, 2.9e-6], 29.8),
    ("W2", 0.108, 0.25e-3, [6.7e-6, 3.6e-6, 1.9e-6], 32.8),
    ("W4", 0.105, 0.24e-3, [14.3e-6, 2.9e-6, 3.7e-6], 33.4),
    ("K1", 0.260, 0.64e-3, [2.2e-6, 0.9e-6, 2.0e-6], 15.9),
    ("K2", 0.197, 0.63e-3, [4.6e-6, 2.9e-6, 1.6e-6], 53.6),
    ("twill", 0.135, 0.41e-3, [4.5e-6, 1.9e-6, 3.2e-6], 23.),
    ("plain", 0.084, 0.36e-3, [2.1e-6, 1.1e-6, 1.6e-6], 16.),
    ("wool", 0.162, 0.44e-3, [7.6e-6, 3.9e-6, 5.75e-6], 33.),
    ("elastane", 0.178, 0.51e-3, [11.9e-6, 9.8e-6, 10.85e-6], 38.),
    ("cotton", 0.253, 0.98e-3, [32.1e-6, 10.3e-6, 21.2e-6], 60.),
    ("heavy", 0.367, 2.4e-3, [94.3e-6, 23.4e-6, 58.85e-6], 67.),
];
/// A yarn is not 10 mm thick: cells as fine as folds of this size need.
const CELL: f64 = 0.01;

fn fabric(name: &str) -> Fabric {
    let (_, weight, thick, bend, shear) = *FABRICS
        .iter()
        .find(|f| f.0 == name)
        .expect("the fabric is in the table");
    Fabric::woven(weight, thick, bend, shear)
}
pub fn fabrics() -> Rows {
    let seen = all(FABRICS.map(|f| f.0), |name| {
        (name, drape(&fabric(name), CELL, MOST))
    });
    let target = |name: &str| super::TARGETS.get(&format!("drape.{name}"));
    let off = |(name, (got, _)): &(&str, (f64, usize))| {
        let range = &target(name).range;
        got - 0.5 * (range.start() + range.end())
    };
    let mean = seen.iter().map(off).sum::<f64>() / seen.len() as f64;
    let mut rows = vec![];
    for (name, (got, folds)) in seen {
        rows.push((format!("drape.{name}"), got));
        // Petrak did not count.
        if name.len() == 2 {
            rows.push((format!("nodes.{name}"), folds as f64));
        }
    }
    rows.push(("drape.mean".into(), mean));
    rows
}
pub fn steps() -> Rows {
    let w1 = fabric("W1");
    let runs = [
        (CELL, MOST),
        (CELL, 0.5 * MOST),
        (CELL, 2. * MOST),
        (0.015, MOST),
        (0.0075, MOST),
    ];
    let got = all(runs, |(cell, most)| drape(&w1, cell, most).0);
    vec![
        ("drape.step".into(), (got[2] - got[1]).abs()),
        ("drape.mesh".into(), (got[3] - got[4]).abs()),
    ]
}
