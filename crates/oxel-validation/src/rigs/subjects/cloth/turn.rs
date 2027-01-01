//! Cloth that is twisted.
use super::{Rows, all, crossings, step, wade};
use crate::{tick, ticks};
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Fabric, Sheet, Weave, place::MOST};
use std::f64::consts::PI;

/// The two short ends of a cloth, held.
fn ends(c: &mut Cloth) -> Vec<usize> {
    let [nu, nv] = c.weave.sheet.size;
    let ends: Vec<_> = (0..nv)
        .flat_map(|j| [c.weave.at(0, j), c.weave.at(nu - 1, j)])
        .collect();
    ends.iter().for_each(|k| c.weave.weigh(*k, 0.));
    ends
}

/// Degrees at which a stretched ribbon of rubber between two clamps leaves the
/// surface of a screw by 0.002 of its width, and at which it touches itself.
fn clamps(long: f64, thin: f64, young: f64, upto: f64) -> [f64; 2] {
    const WIDTH: f64 = 0.5;
    const STRETCH: f64 = 1.1;
    const NV: usize = 25;
    const SPEED: f64 = 20.;
    let thick = thin * WIDTH;
    let f = Fabric::rubber(965. * thick, thick, young, young * thick.powi(3) / 9.);
    let cell = WIDTH / (NV - 1) as f64;
    let nu = (long / cell).round() as usize + 1;
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([nu, NV], cell, &f), f), |p| {
        let off = (p.x * 31.).sin() + (p.x * 17. + p.y * 23.).cos() + (p.y * 41.).sin();
        DVec3::new(p.x * STRETCH, 1e-4 * off, p.y)
    });
    c.air.density = 0.;
    let ends = ends(&mut c);
    let flat: Vec<_> = (0..c.weave.len())
        .filter_map(|k| Some((k, c.weave.flat(k)?)))
        .collect();
    let mut seen = [f64::INFINITY; 2];
    for n in 1..=ticks(upto / SPEED) {
        let turned = f64::from(n) * tick() * SPEED;
        let twist = turned.to_radians() / long;
        let screw = |p: glam::DVec2| {
            let (s, c) = (twist * p.x).sin_cos();
            (
                DVec3::new(p.x * STRETCH, p.y * s, p.y * c),
                DVec3::new(-twist / STRETCH * p.y, c, -s).normalize(),
            )
        };
        let to = |k: usize| {
            screw(c.weave.flat(k).expect("a rectangle has all of its points")).0 - c.x[k]
        };
        c.held = ends.iter().map(|k| (*k, to(*k).as_vec3a())).collect();
        wade(&mut c, tick(), MOST, Vec3A::ZERO, 0.05, &mut []);
        let off = flat
            .iter()
            .filter(|(_, p)| p.x.abs() < 0.35 * long)
            .map(|(k, p)| {
                let (at, normal) = screw(*p);
                (c.x[*k] - at).dot(normal).powi(2)
            });
        let rms = (off.clone().sum::<f64>() / off.count() as f64).sqrt() / WIDTH;
        let touches = c.near.tally.touching > 0;
        for (seen, now) in seen.iter_mut().zip([rms > 2e-3, touches]) {
            *seen = if now { seen.min(turned) } else { *seen };
        }
        if seen.iter().all(|s| s.is_finite()) {
            break;
        }
    }
    seen
}
pub fn ribbon() -> Rows {
    let seen = all(
        [(0.5, 0.0028, 6.2e6, 240.), (1.5, 0.009, 1.2e6, 150.)],
        |(long, thin, young, upto)| clamps(long, thin, young, upto),
    );
    vec![
        ("twist.wide".into(), seen[0][0]),
        ("twist.touch".into(), seen[0][1]),
        ("twist.long".into(), seen[1][0]),
    ]
}

/// A bed sheet of 1 x 2 m, gathered at both ends, wrung by three turns and let go
/// to two thirds of its length, until it kinks.
pub fn wrung() -> Rows {
    const CELL: f64 = 1. / 16.;
    const HIGH: f64 = 0.8;
    let f = Fabric {
        stretch: [2e4, 1.5e4],
        ..Fabric::woven(0.15, 2e-3, [10e-6, 7e-6, 6e-6], 107.)
    };
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([33, 17], CELL, &f), f), |p| {
        DVec3::new(p.x, HIGH + 0.02 * (9. * PI * p.y).cos(), 0.93 * p.y)
    });
    let from: Vec<_> = ends(&mut c).into_iter().map(|k| (k, c.x[k])).collect();
    let mut most = 0f64;
    for n in 1..=ticks(6.) {
        let t = f64::from(n) * tick();
        let gather = 1. - 0.88 * t.min(1.);
        let turn = 3. * PI * ((t - 0.8) / 3.2).clamp(0., 1.);
        let half = 1. - 0.1 * (t / 4.).min(1.) - 0.25 * ((t - 4.) / 1.5).clamp(0., 1.);
        let to = |&(k, at): &(usize, DVec3)| {
            let side = at.x.signum();
            let ring = DVec3::new(0., (at.y - HIGH) * gather.max(0.3), at.z * gather);
            let to = DVec3::new(side * half, HIGH, 0.) + DQuat::from_rotation_x(side * turn) * ring;
            (k, (to - c.x[k]).as_vec3a())
        };
        c.held = from.iter().map(to).collect();
        step(&mut c, &mut []);
        if n % ticks(0.1) == 0 {
            most = most.max(crossings(&c));
        }
    }
    vec![("cross.rope".into(), most)]
}
