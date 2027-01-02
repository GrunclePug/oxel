//! The far sea against theory and tanks.
use super::Rows;
use oxel_hydro::sea::airy::{self, Wave};
use oxel_hydro::sea::far::Window;
use oxel_hydro::sea::surf::G;
use std::f64::consts::TAU;

fn one(period: f64, way: f64) -> Wave {
    Wave {
        omega: TAU / period,
        way,
        height: 1e-3,
        phase: 0.,
    }
}
/// How high the wave stands in each cell, over its height in deep water, and
/// which way it runs.
fn gauge(c: &Window, x: f64, z: f64) -> [f64; 2] {
    // Level and flow over one period give height and direction.
    let spot = c.spot(x, z, 0.);
    let omega = c.waves[0].wave.omega;
    let (mut e, mut m) = (0., [0f64; 3]);
    for i in 0..64 {
        let [l, u, v] = spot.at(TAU / omega * i as f64 / 64.);
        e += l * l;
        m = [m[0] + l * u, m[1] + l * v, 0.];
    }
    [
        (8. * e / 64f64).sqrt() / c.waves[0].wave.height,
        m[1].atan2(m[0]).to_degrees(),
    ]
}
pub fn bend() -> Rows {
    // Straight contours, 45 degrees, from deep water to 5 m, bed 1:50.
    let c = Window::new(
        [400, 100],
        [20., 20.],
        &[one(10., 45f64.to_radians())],
        |x, _| -160. + x / 50.,
    );
    let [height, way] = gauge(&c, 155. * 50., 1000.);
    vec![("far.angle".into(), way), ("far.height".into(), height)]
}
/// A thin wall that reaches from one side to the middle.
pub fn lee() -> Rows {
    let (depth, period) = (12., 8.);
    let k = airy::number(TAU / period, depth);
    let length = TAU / k;
    let cell = length / 10.;
    let n = [60, 400];
    let wall = 200. * cell;
    let c = Window::new(n, [cell; 2], &[one(period, 0.)], |x, z| {
        if (10.5..11.5).contains(&(x / cell + 0.5)) && z < wall {
            1.
        } else {
            -depth
        }
    });
    let still = gauge(&c, 5. * cell, wall)[0];
    [0f64, 15., 30., 45.]
        .iter()
        .map(|a| {
            let at = |r: f64| {
                let (s, co) = a.to_radians().sin_cos();
                gauge(
                    &c,
                    11. * cell + r * length * co,
                    wall - 0.5 * cell - r * length * s,
                )[0] / still
            };
            (format!("far.lee.{a:.0}"), (at(2.) + at(3.)) / 2.)
        })
        .collect()
}
/// Boers' beach with two bars, m from the first gauge and depth at rest.
const BARS: [[f64; 2]; 19] = [
    [0., 0.75],
    [0.5, 0.717],
    [3.5, 0.581],
    [5.9, 0.468],
    [8., 0.415],
    [9.5, 0.406],
    [11.8, 0.37],
    [14.2, 0.325],
    [15.5, 0.315],
    [18., 0.277],
    [19.4, 0.242],
    [20.1, 0.213],
    [20.8, 0.162],
    [21.1, 0.166],
    [21.7, 0.197],
    [23.5, 0.19],
    [24.3, 0.159],
    [25.1, 0.11],
    [28., 0.071],
];
pub fn surf() -> Rows {
    let bed = |x: f64, _: f64| {
        let i = BARS
            .iter()
            .rposition(|p| p[0] <= x)
            .expect("no cell lies before the first gauge")
            .min(BARS.len() - 2);
        let ([a, h], [b, g]) = (BARS[i], BARS[i + 1]);
        -(h + (g - h) * (x - a) / (b - a))
    };
    let mut out = vec![];
    for (name, height, period, places) in [
        ("1B", 0.2055, 2.03, &[12., 21.6, 24., 27.75][..]),
        ("1C", 0.103, 3.33, &[21.6, 24., 27.75]),
    ] {
        // The gauge stands in 0.75 m, so go back to deep water first.
        let peak = TAU / period;
        let k = airy::number(peak, 0.75);
        let grown = (0.5 * G / peak / airy::group(peak, k, 0.75)).sqrt();
        let waves = airy::sea(height / grown, period, 3.3, 0., 1e9, 64, 1);
        let c = Window::new([281, 1], [0.1, 1.], &waves, bed);
        let scale = height / (4. * c.state(0., 0.).size);
        let waves: Vec<Wave> = waves
            .iter()
            .map(|w| Wave {
                height: w.height * scale,
                ..*w
            })
            .collect();
        let c = Window::new([281, 1], [0.1, 1.], &waves, bed);
        for &x in places {
            out.push((format!("far.surf.{name}.{x}"), 4. * c.state(x, 0.).size));
        }
    }
    out
}
/// How much the drawn sea resembles itself some way off.
pub fn repeat() -> Rows {
    let waves = airy::sea(3., 9., 3.3, 0.3, 8., 96, 5);
    // The likeness over a wide area is the sum of the cosines of what each
    // wave turns between the two places.
    let mut most = 0f64;
    let count = waves.len() as f64;
    for r in (0..19500).map(|i| 500. + i as f64) {
        for a in 0..180 {
            let (s, c) = (a as f64).to_radians().sin_cos();
            let like = waves
                .iter()
                .map(|w| (w.omega * w.omega / G * r * (c * w.way.cos() + s * w.way.sin())).cos())
                .sum::<f64>()
                / count;
            most = most.max(like);
        }
    }
    vec![("far.repeat".into(), most)]
}
