//! The waves a hull makes, against tanks, theory and gauges on a river.
use super::{Rows, all, rms};
use crate::tick;
use glam::DVec3;
use oxel_boat::body::Sea;
use oxel_boat::foil::{G, RHO};
use oxel_boat::shapes::wigley as shape;
use oxel_boat::tow::*;
use oxel_boat::waves::Patch;
use std::f64::consts::PI;

const LENGTH: f64 = 4.;
fn tank(cells: usize) -> Tank {
    let (beam, draught) = (LENGTH / 10., LENGTH / 16.);
    Tank {
        hull: shape(LENGTH, beam, draught, 28),
        mass: 4. / 9. * LENGTH * beam * draught * RHO,
        centre: DVec3::new(0., 0., 0.5 * LENGTH),
        gyration: [0.25 * LENGTH, 0.35 * beam],
        sea: Sea::default(),
        patch: Some(cells),
        step: tick() / 4.,
    }
}
/// Resistance without friction, over speed squared and wetted surface.
fn coefficient(froude: f64, free: bool) -> f64 {
    let mut tank = tank(128);
    let mut start = tank.rest();
    if !free {
        start.free = [0.; 6];
    }
    let speed = froude * (G * LENGTH).sqrt();
    let got = tank.run(speed, 14. * LENGTH / speed, &start, |_, _, _, _| {});
    let wet = 0.661 * LENGTH * (2. * LENGTH / 16. + LENGTH / 10.);
    (got.drag - got.friction) / (0.5 * RHO * speed * speed * wet)
}
/// Michell's integral for the same hull and coefficient.
fn michell(froude: f64) -> f64 {
    let speed = froude * (G * LENGTH).sqrt();
    let k = G / (speed * speed);
    let (beam, draught) = (LENGTH / 10., LENGTH / 16.);
    let (n, m) = (400, 60);
    let part = |lambda: f64| {
        let (mut re, mut im) = (0., 0.);
        let deep: f64 = (0..m)
            .map(|j| {
                let z = (j as f64 + 0.5) / m as f64;
                (1. - z * z) * (-lambda * lambda * k * z * draught).exp() * draught / m as f64
            })
            .sum();
        for i in 0..n {
            let x = LENGTH * ((i as f64 + 0.5) / n as f64 - 0.5);
            let slope = -4. * beam * x / (LENGTH * LENGTH);
            let (s, c) = (lambda * k * x).sin_cos();
            re += slope * c * LENGTH / n as f64;
            im += slope * s * LENGTH / n as f64;
        }
        (re * re + im * im) * deep * deep
    };
    // lambda = cosh u takes the root out of the integral.
    let du = 0.004;
    let sum: f64 = (0..1200)
        .map(|i| (i as f64 + 0.5) * du)
        .map(|u| part(u.cosh()) * u.cosh().powi(2) * du)
        .sum();
    let force = 4. * RHO * G * G / (PI * speed * speed) * sum;
    let wet = 0.661 * LENGTH * (2. * draught + beam);
    force / (0.5 * RHO * speed * speed * wet)
}
pub fn wigley() -> Rows {
    let run = |froude: f64, free: bool| {
        Box::new(move || coefficient(froude, free)) as Box<dyn FnOnce() -> f64 + Send>
    };
    let free = [("25", 0.25), ("30", 0.3), ("35", 0.35), ("40", 0.4)];
    let got = all(free.iter().map(|f| run(f.1, true)).collect());
    let mut out: Rows = free
        .iter()
        .zip(got)
        .map(|(f, c)| (format!("wave.wigley.{}", f.0), 1e3 * c))
        .collect();
    let froudes = [0.25, 0.28, 0.31, 0.34, 0.37, 0.4, 0.45];
    let got = all(froudes.iter().map(|&f| run(f, false)).collect());
    let errors = froudes.iter().zip(&got).map(|(&f, c)| {
        let m = michell(f);
        c / m - 1.
    });
    out.push(("wave.michell".into(), rms(errors)));
    out
}

/// Angle between the track and the line of the highest waves.
pub fn angle() -> Rows {
    let mut tank = tank(512);
    let start = tank.rest();
    let speed = 0.3 * (G * LENGTH).sqrt();
    let time = 24. * LENGTH / speed;
    let wave = 2. * PI * speed * speed / G;
    let mut line: Vec<[f64; 2]> = vec![];
    tank.run(speed, time, &start, |t, body, _, patch| {
        if t < time - 0.01 || !line.is_empty() {
            return;
        }
        let patch = patch.expect("this tank has a patch");
        // At each distance behind the hull, the place beside the track where
        // the waves of one length hold the most energy.
        for i in 0..24 {
            let back = LENGTH * (2. + 0.15 * i as f64);
            let power = |x: f64| {
                let at = |k: usize| {
                    patch.surface(
                        body.at.x + x,
                        body.at.z - back - wave * (k as f64 / 16. - 0.5),
                    )
                };
                (0..16).map(|k| at(k).powi(2)).sum::<f64>()
            };
            let places = (0..200).map(|k| 0.01 * LENGTH * k as f64);
            let best = places
                .filter(|x| *x > 0.15 * back)
                .max_by(|a, b| power(*a).total_cmp(&power(*b)));
            line.push([back, best.expect("some places lie far enough out")]);
        }
    });
    let mean = |f: &dyn Fn(&[f64; 2]) -> f64| line.iter().map(f).sum::<f64>() / line.len() as f64;
    let (mx, my) = (mean(&|p| p[0]), mean(&|p| p[1]));
    let slope = mean(&|p| (p[0] - mx) * (p[1] - my)) / mean(&|p| (p[0] - mx).powi(2));
    vec![("wave.angle".into(), slope.atan().to_degrees())]
}

/// Gauges beside the track of the 6.1 m boat: largest height from trough to
/// crest, and the period of that wave.
fn passing(mass: f64, power: f64, speed: f64, places: &[f64]) -> Vec<[f64; 2]> {
    let boat = oxel_boat::designs::predator(mass, power);
    let mut tank = Tank {
        hull: boat.hull.clone(),
        mass,
        centre: boat.centre,
        gyration: [0.25 * 6.1, 0.7],
        sea: Sea::default(),
        patch: Some(128),
        step: tick() / 2.,
    };
    // What the hull presses on the water once it runs steadily.
    let mut loads = vec![];
    let (mut runs, mut sunk) = (0., 0.);
    let start = tank.rest();
    tank.run(speed, 12., &start, |t, body, wet, _| {
        if t < 10. {
            return;
        }
        runs += 1.;
        sunk = wet.sunk;
        if loads.is_empty() {
            loads = wet
                .loads
                .iter()
                .map(|(at, half, _)| (*at - body.at, *half, [0.; 2]))
                .collect();
        }
        for (sum, load) in loads.iter_mut().zip(&wet.loads) {
            sum.2[0] += load.2[0];
        }
    });
    // The same loads cross a still window with the gauges in its middle.
    let cell = 6.1 / 28.;
    let n = 1024;
    let mut water = Patch::new(n, cell, DVec3::ZERO);
    water.sunk = sunk;
    // Nothing reads these waves back, so their steps may be longer.
    let dt = 2. * tick();
    let from = -0.36 * n as f64 * cell;
    let mut series = vec![vec![]; places.len()];
    for i in 0..(from.abs() / speed / dt + 34. / dt) as usize {
        let z = from + speed * i as f64 * dt;
        for (at, half, load) in &loads {
            let grow = ((z - from) / 10.).min(1.);
            water.press(*at + DVec3::Z * z, *half, load.map(|l| l / runs * grow));
        }
        water.follow(DVec3::ZERO, DVec3::ZERO, dt, 1e3);
        for (s, x) in series.iter_mut().zip(places) {
            s.push(water.surface(*x, 0.));
        }
    }
    series
        .iter()
        .map(|s| {
            let ups: Vec<usize> = (1..s.len())
                .filter(|&i| s[i - 1] < 0. && s[i] >= 0.)
                .collect();
            let mut most = [0.; 2];
            for w in ups.windows(2) {
                let part = &s[w[0]..w[1]];
                let height = part.iter().fold(f64::MIN, |a, &b| a.max(b))
                    - part.iter().fold(f64::MAX, |a, &b| a.min(b));
                if height > most[0] {
                    most = [height, (w[1] - w[0]) as f64 * dt];
                }
            }
            most
        })
        .collect()
}
pub fn wake() -> Rows {
    let got = all(vec![
        Box::new(|| passing(1438., 50., 11.2, &[9.14, 24.08]))
            as Box<dyn FnOnce() -> Vec<[f64; 2]> + Send>,
        Box::new(|| passing(1438., 35., 6.5, &[9.14, 24.08])),
    ]);
    vec![
        ("wake.near".into(), got[0][0][0]),
        ("wake.far".into(), got[0][1][0]),
        ("wake.period".into(), got[0][0][1]),
        ("wake.slow".into(), got[1][0][0]),
    ]
}
