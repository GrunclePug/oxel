//! A low Gaussian packet runs 100 m over a flat bed. Measure the
//! component at the original wavelength, relative to the incoming
//! height before sharing, including projection onto the drawing grid.
use super::Bench;
use oxel_hydro::sea::swell::{
    Swell,
    transfer::{Handoff, Sample},
};
use oxel_systems::{CELL, GRAVITY as G, Location};
use std::f64::consts::TAU;

const DEPTH: f64 = 4.;
const LENGTH: f64 = 3.;
const K: f64 = TAU / LENGTH;
const WIDTH: f64 = 10.;
const AMPLITUDE: f64 = 0.05;

fn packet(level: usize) -> Swell {
    let dx = CELL * (1 << level) as f64;
    let speed = (G / K * (K * DEPTH).tanh()).sqrt();
    let mut gifts = Handoff::default();
    let n = (3. * WIDTH / dx).ceil() as i32;
    for j in -n..n {
        let z = (f64::from(j) + 0.5) * dx;
        for i in -n..n {
            let x = (f64::from(i) + 0.5) * dx;
            gifts.visit(
                Location::default().translated([x, 0., z]),
                level,
                0,
                G,
                |a| {
                    let p = x + f64::from(a) * dx;
                    let level =
                        AMPLITUDE * (K * p).cos() * (-0.5 * (p * p + z * z) / WIDTH.powi(2)).exp();
                    Some(Sample {
                        level,
                        depth: DEPTH + level,
                        flux: [level * speed, 0.],
                    })
                },
            );
        }
    }
    let mut swell = Swell::default();
    gifts.give(&mut swell, |_, _| {});
    swell
}

// Fourier component of the drawn surface in the moving envelope.
fn look(swell: &Swell, at: f64, k: f64) -> [f64; 2] {
    let mut sum = [0.; 3];
    for j in -30..=30 {
        let z = f64::from(j);
        for i in -80..=80 {
            let x = f64::from(i) * LENGTH / 8.;
            let (s, c) = (k * x).sin_cos();
            let w = (-0.5 * (x * x + z * z) / WIDTH.powi(2)).exp();
            let h = swell
                .at(Location::default().translated([at + x, 0., z]))
                .height;
            sum[0] += c * h * w;
            sum[1] += s * h * w;
            sum[2] += c * c * w * w;
        }
    }
    [
        sum[0].hypot(sum[1]) / (sum[2] * AMPLITUDE),
        sum[1].atan2(sum[0]),
    ]
}

pub(super) fn drawn(bench: &mut Bench) {
    let omega = (G * K * (K * DEPTH).tanh()).sqrt();
    let group = oxel_hydro::sea::airy::group(omega, K, DEPTH);
    let steps = (100. / group * 15.).round() as usize;
    for level in 1..=3 {
        let mut swell = packet(level);
        if level == 3 {
            // At 1.125 m spacing, a stepwise reconstruction also
            // launches a spurious 1.8 m wave on the finer lattice.
            let alias = TAU / (8. * CELL) - K;
            bench
                .within(
                    "spurious 1.8 m wave over incoming 3 m wave",
                    "1",
                    look(&swell, 0., alias)[0],
                    0. ..=0.05,
                )
                .assumed();
        }
        let mut curve = vec![];
        let mut phase_error: f64 = 0.;
        for i in 0..=steps {
            if i > 0 {
                swell.follow(1. / 15., &|_| DEPTH);
            }
            if i == 0 || 10 * i / steps > 10 * (i - 1) / steps {
                let t = i as f64 / 15.;
                let [height, phase] = look(&swell, t * group, K);
                let offset = phase - (omega - K * group) * t;
                phase_error = phase_error.max(offset.sin().atan2(offset.cos()).abs());
                curve.push([t * group, height]);
            }
        }
        let name = format!(
            "drawn 3 m wave from cells of {:.3} m",
            CELL * (1 << level) as f64
        );
        bench
            .within(
                &format!("height left after 100 m, {name}"),
                "1",
                curve.last().expect("end of run")[1],
                0.7..=1.01,
            )
            .must();
        // One eighth of a wavelength at each of the ten stations.
        bench
            .within(
                &format!("greatest phase error, {name}"),
                "turns",
                phase_error / TAU,
                0. ..=0.125,
            )
            .assumed();
        bench.curve(&name, ["way m", "height left"], curve);
    }
}
