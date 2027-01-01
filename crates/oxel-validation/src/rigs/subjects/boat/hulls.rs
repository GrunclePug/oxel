//! Hulls against towing-tank, drop, roll and drift tests.
use super::{Rows, all, rms};
use crate::tick;
use glam::{DQuat, DVec3};
use oxel_boat::body::*;
use oxel_boat::data::rows;
use oxel_boat::foil::{G, RHO};
use oxel_boat::hull::{Hull, Section};
use oxel_boat::shapes::*;
use oxel_boat::tow::*;
use oxel_boat::vessel::Well;
use std::f64::consts::PI;

const CELLS: Option<usize> = Some(128);

/// A model of Fridsma: 9 in wide, centre of mass in per cent from the stem.
pub fn fridsma_tank(deadrise: f64, slender: f64, load: f64, from_stem: f64) -> Tank {
    let b = 0.2286;
    let length = slender * b;
    Tank {
        hull: fridsma(b, slender, deadrise, 28),
        mass: load * RHO * b.powi(3),
        centre: DVec3::new(0., 0.294 * b, length * (1. - from_stem / 100.)),
        gyration: [0.25 * length, 0.4 * b],
        sea: Sea::default(),
        patch: CELLS,
        step: tick() / 8.,
    }
}
/// Errors of drag over weight and of trim for one figure of the report.
fn figure(name: &str) -> [f64; 2] {
    let table = rows(include_str!(
        "../../../../../oxel-boat/data/fridsma_calm.csv"
    ));
    let number = |r: &[&str], i: usize| r[i].parse::<f64>().unwrap_or(f64::NAN);
    let mut runs: Vec<(String, i64)> = table
        .iter()
        .filter(|r| r[0] == name)
        .map(|r| (r[4].to_string(), (number(r, 7) * 10.).round() as i64))
        .filter(|(_, v)| (10..=40).contains(v))
        .collect();
    runs.sort();
    runs.dedup();
    let jobs = runs.iter().map(|(place, v)| {
        let set: Vec<_> = table
            .iter()
            .filter(|r| r[0] == name && r[4] == place && (number(r, 7) * 10.).round() as i64 == *v)
            .collect();
        Box::new(move || {
            let r = set[0];
            let mut tank = fridsma_tank(number(r, 2), number(r, 3), number(r, 1), number(r, 4));
            let start = tank.rest();
            let speed = number(r, 9);
            let got = tank.run(speed, (13. / speed).max(5.), &start, |_, _, _, _| {});
            let of = |key: &str| {
                set.iter()
                    .find(|r| r[5].contains(key))
                    .map(|r| number(r, 10))
            };
            [
                of("R_over_Delta").map(|m| got.drag / (tank.mass * G) - m),
                of("trim").map(|m| got.trim - m),
            ]
        }) as Box<dyn FnOnce() -> [Option<f64>; 2] + Send>
    });
    let errors = all(jobs.collect());
    [0, 1].map(|k| rms(errors.iter().filter_map(|e| e[k])))
}
pub fn planing_fit() -> Rows {
    let [r, t] = figure("11");
    vec![("plane.fit.r".into(), r), ("plane.fit.trim".into(), t)]
}
pub fn planing() -> Rows {
    let each: Vec<_> = ["6", "16", "13", "9", "12", "10"]
        .iter()
        .map(|f| (f, figure(f)))
        .collect();
    let worst = |k: usize| each.iter().map(|e| e.1[k]).fold(0., f64::max);
    vec![
        ("plane.r".into(), worst(0)),
        ("plane.trim".into(), worst(1)),
    ]
}

/// Model 5628 of the 47-foot lifeboat series, wide and with a hard chine.
pub fn wide() -> Rows {
    let (length, beam) = (3.048, 0.939);
    let shape = Workboat {
        length,
        beam,
        stern: 0.9,
        shoulder: 0.55,
        full: 0.05,
        deadrise: [16.6, 18., 45.],
        forefoot: 0.6,
        stem: 0.22,
        depth: 0.5,
        flare: 0.04,
    };
    let jobs = [("56", 0.56), ("94", 0.94), ("141", 1.41)].map(|(id, froude)| {
        Box::new(move || {
            let mut tank = Tank {
                hull: shape.hull(28),
                mass: 219.1,
                centre: DVec3::new(0., 0.28, 0.38 * length),
                gyration: [0.25 * length, 0.35 * beam],
                sea: Sea::default(),
                patch: CELLS,
                step: tick() / 4.,
            };
            let start = tank.rest();
            let speed = froude * (G * length).sqrt();
            let got = tank.run(
                speed,
                (14. * length / speed).max(8.),
                &start,
                |_, _, _, _| {},
            );
            (id, got.drag / (tank.mass * G), got.trim)
        }) as Box<dyn FnOnce() -> (&'static str, f64, f64) + Send>
    });
    let got = all(jobs.into());
    let mut out: Rows = got
        .iter()
        .map(|g| (format!("wide.r.{}", g.0), g.1))
        .collect();
    out.push(("wide.trim.94".into(), got[1].2));
    out
}

/// Configuration A of Fridsma in regular head waves twice its length.
pub fn waves() -> Rows {
    let mut tank = fridsma_tank(20., 5., 0.608, 59.);
    let b = 0.2286;
    let (length, height) = (5. * b, 0.111 * b);
    tank.gyration[0] = 0.251 * length;
    let start = tank.rest();
    tank.sea = Sea {
        amplitude: 0.5 * height,
        number: PI / length,
        heading: PI,
        time: 0.,
    };
    tank.step = 1. / 960.;
    let speed = 4. * 0.514444 * (length / 0.3048).sqrt();
    let bow = DVec3::new(0., 0., 0.9 * length) - tank.centre;
    let time = 12.;
    let step = tank.step;
    let (mut rise, mut turn) = ([f64::MAX, f64::MIN], [f64::MAX, f64::MIN]);
    let mut lift = 0.;
    let (mut last, mut peaks, mut most, mut before) = (0., vec![], 0f64, 0.);
    tank.run(speed, time, &start, |t, body, _, _| {
        let v = body.point(body.turn * bow).y;
        // Smoothed over a sixtieth of a second of a boat of 9 m.
        lift += ((v - last) / step - lift) * (step / 0.0059);
        last = v;
        if t < 0.5 * time {
            return;
        }
        let pitch = (body.turn * DVec3::Z).y.asin();
        rise = [rise[0].min(body.at.y), rise[1].max(body.at.y)];
        turn = [turn[0].min(pitch), turn[1].max(pitch)];
        // One peak for each time the bow comes up.
        most = most.max(lift);
        if before <= 0. && v > 0. {
            peaks.push(most);
            most = 0.;
        }
        before = v;
    });
    let slope = 2. * PI * height / (2. * length);
    let count = peaks.len().saturating_sub(1).max(1) as f64;
    vec![
        ("plane.heave".into(), (rise[1] - rise[0]) / height),
        ("plane.pitch".into(), (turn[1] - turn[0]) / slope),
        (
            "plane.bow".into(),
            peaks.iter().skip(1).sum::<f64>() / count / G,
        ),
    ]
}

/// The trim at which a prism begins to porpoise: what Celano fitted to his tests and to those
/// of Day and Haag, degrees. `load` is mass / (density beam³) and `fast` speed / √(g beam).
fn begins(deadrise: f64, load: f64, fast: f64) -> f64 {
    let lift = 2. * load / (fast * fast);
    let steep = 15.7132 * (0.5 * lift).sqrt() * deadrise.powf(-0.2629);
    0.1197 * deadrise.powf(0.7651) * steep.exp()
}
/// Pitch from end to end of a swing, degrees, from which on Day and Haag, and Celano after
/// them, say that a hull porpoises.
const SWINGS: f64 = 2.;
/// Mean trim, and how far the pitch still swings at the end. The centre of mass lies `ahead`
/// beams before the transom.
fn planes(deadrise: f64, load: f64, fast: f64, ahead: f64) -> [f64; 2] {
    let (b, slender) = (0.2286, 5.);
    let mut tank = fridsma_tank(deadrise, slender, load, 100. * (1. - ahead / slender));
    // As on his models: 10.4 in over the keel and 24 in of gyration for 17.5 in of beam.
    tank.centre.y = 0.59 * b;
    tank.gyration[0] = 1.37 * b;
    let time = 8.;
    let mut swing = [f64::MAX, f64::MIN];
    let start = tank.rest();
    let got = tank.run(fast * (G * b).sqrt(), time, &start, |t, body, _, _| {
        if t > 0.75 * time {
            let pitch = (body.turn * DVec3::Z).y.asin().to_degrees();
            swing = [swing[0].min(pitch), swing[1].max(pitch)];
        }
    });
    [got.trim, swing[1] - swing[0]]
}
/// Weight goes aft until the hull no longer calms down by itself.
pub fn porpoises() -> Rows {
    let mut jobs: Vec<Box<dyn FnOnce() -> f64 + Send>> = vec![];
    for deadrise in [15., 20.] {
        for load in [0.395, 0.523] {
            for fast in [2.5, 3.5] {
                jobs.push(Box::new(move || {
                    let ([mut swings, mut calm], mut trim) = ([0.6, 2.4], f64::NAN);
                    for _ in 0..6 {
                        let ahead = 0.5 * (swings + calm);
                        let [mean, swing] = planes(deadrise, load, fast, ahead);
                        if swing > SWINGS {
                            swings = ahead;
                        } else {
                            (calm, trim) = (ahead, mean);
                        }
                    }
                    let real = begins(deadrise, load, fast);
                    println!(
                        "{deadrise} degrees, load {load}, Cv {fast}: calm down to {calm:.2} beams at a trim of {trim:.1}, real {real:.1}"
                    );
                    trim - real
                }));
            }
        }
    }
    let errors = all(jobs);
    vec![
        ("plane.porpoise".into(), rms(errors.iter().copied())),
        (
            "plane.porpoise.mean".into(),
            errors.iter().sum::<f64>() / errors.len() as f64,
        ),
    ]
}

/// A straight hull with one section, dropped level on still water.
pub fn slam() -> Rows {
    let (length, beam) = (2.44, 0.61);
    let rise = 20f64.to_radians().tan();
    let hull = Hull::new(length, 12, true, |_| Section {
        side: vec![[0., 0.], [0.5 * beam, 0.5 * beam * rise], [0.5 * beam, 0.4]],
        chine: 1,
    });
    let cases = [
        ("122.3", 122., 3.46),
        ("122.5", 122., 5.99),
        ("457.3", 457., 3.46),
        ("457.5", 457., 5.99),
    ];
    cases
        .iter()
        .map(|&(id, mass, speed)| {
            let mut hull = hull.clone();
            let mut body = Body::new(mass, DVec3::ONE * mass);
            body.free = [0., 1., 0., 0., 0., 0.];
            body.velocity.y = -speed;
            let (h, mut most) = (1. / 1920., 0f64);
            // The gauge was filtered at 290 Hz.
            let mut felt = 0.;
            for _ in 0..200 {
                let free = [0., -G * h, 0., 0., 0., 0.];
                let wet = hull.step(
                    &body,
                    DVec3::new(0., 0., 0.5 * length),
                    &free,
                    &Sea::default(),
                    h,
                );
                let push = wet.impulse[1] / (mass * h);
                felt += (push - felt) * (1. - (-2. * PI * 290. * h).exp());
                most = most.max(felt);
                body.velocity.y += (push - G) * h;
                body.drift(h);
            }
            (format!("slam.{id}"), most / G)
        })
        .collect()
}

/// Added inertia and damping in roll at speed, and a box at rest.
pub fn roll() -> Rows {
    let b = 0.2286;
    let speed = 3. * (G * b).sqrt();
    // Moment against a forced roll, split into the parts that follow the
    // angle and the speed of turning.
    let forced = |rate: f64| {
        let mut hull = fridsma(b, 5., 20., 28);
        let centre = DVec3::new(0., 0.306 * b, 2. * b);
        let mut body = Body::new(0.4375 * RHO * b.powi(3), DVec3::ONE);
        body.free = [0., 1., 0., 0., 0., 0.];
        body.velocity.z = speed;
        body.at.y = 0.2 * b;
        let (h, size) = (1. / 960., 5f64.to_radians());
        let period = 2. * PI / rate;
        let count = (10. * period / h) as usize;
        let (mut with, mut against, mut n) = (0., 0., 0.);
        for i in 0..count {
            let t = i as f64 * h;
            let (s, c) = (rate * t).sin_cos();
            body.turn =
                DQuat::from_rotation_z(size * s) * DQuat::from_rotation_x(-3f64.to_radians());
            body.spin = DVec3::new(0., 0., size * rate * c);
            let wet = hull.step(
                &body,
                centre,
                &[0., -G * h, 0., 0., 0., 0.],
                &Sea::default(),
                h,
            );
            body.velocity.y += wet.impulse[1] / body.mass - G * h;
            body.at.y += body.velocity.y * h;
            if t >= 4. * period {
                with += -2. * wet.impulse[5] / h * s;
                against += -2. * wet.impulse[5] / h * c;
                n += 1.;
            }
        }
        [with / n / size, against / n / (size * rate)]
    };
    let (slow, fast) = (7.6, 15.2);
    let (one, two) = (forced(slow), forced(fast));
    let added = (one[0] - two[0]) / (fast * fast - slow * slow);
    let mut out: Rows = vec![
        ("roll.inertia".into(), added / (RHO * b.powi(5))),
        (
            "roll.damping".into(),
            one[1] / (RHO * G * b.powi(4) * (b / G).sqrt()),
        ),
    ];
    // Righting arm of a box against thin upright strips, counted on their own.
    let (beam, draught, depth, up) = (3., 0.5, 1.4, 0.7);
    let hull = barge(8., beam, depth, 8);
    let centre = DVec3::new(0., up, 4.);
    let mut body = Body::new(1., DVec3::ONE);
    let mut worst = 0f64;
    for degrees in [5., 10., 15., 20., 25.] {
        let (s, c) = f64::to_radians(degrees).sin_cos();
        let strips = |level: f64| {
            const N: usize = 200_000;
            let (mut area, mut mx, mut my) = (0., 0., 0.);
            for i in 0..N {
                let x = beam * ((i as f64 + 0.5) / N as f64 - 0.5);
                let y = (level - x * s / c).clamp(0., depth);
                area += y;
                mx += x * y;
                my += 0.5 * y * y;
            }
            let w = beam / N as f64;
            (area * w, mx / area, my / area)
        };
        let (mut low, mut high) = (0., depth);
        for _ in 0..40 {
            let mid = 0.5 * (low + high);
            if strips(mid).0 < beam * draught {
                low = mid
            } else {
                high = mid
            }
        }
        let (_, x, y) = strips(low);
        let real = -(x * c - (y - up) * s);
        body.turn = DQuat::from_rotation_z(degrees.to_radians());
        // Bring the same water line to the hull.
        body.at.y = -(low - up) * c;
        let (volume, arm) = hull.afloat(&body, centre);
        assert!((volume - 8. * beam * draught).abs() < 1e-3);
        worst = worst.max((-arm.x / real - 1.).abs());
    }
    out.push(("roll.gz".into(), worst));
    // Water that lies free in the same box, against water frozen in place.
    let water = Well {
        drains: 0.,
        back: 0.,
        front: 8.,
        half: 1.5,
        floor: 0.,
        rim: depth,
        volume: 8. * beam * 0.3,
    };
    let small = 1f64.to_radians();
    body.turn = DQuat::from_rotation_z(small);
    let run = body.turn * water.centre(&body);
    let still = body.turn * DVec3::new(0., 0.15, 4.);
    let inertia = 8. * beam.powi(3) / 12.;
    out.push((
        "roll.water".into(),
        -(run - still).x * water.volume / (inertia * small.sin()),
    ));
    out
}

/// Side force and turning moment of hulls that run askew.
pub fn drift() -> Rows {
    let b = 0.2286;
    let mut out: Rows = vec![];
    for (cv, side, turn) in [
        (3., "drift.y.3", Some("drift.n.3")),
        (1.5, "drift.y.15", None),
    ] {
        let mut tank = fridsma_tank(20., 5., 0.4375, 60.);
        let mut start = tank.rest();
        start.free = [0., 1., 0., 0., 0., 0.];
        start.turn = DQuat::from_rotation_y(-10f64.to_radians())
            * DQuat::from_rotation_x(-3f64.to_radians());
        let speed = cv * (G * b).sqrt();
        let got = tank.run(speed, 5., &start, |_, _, _, _| {});
        let q = 0.5 * RHO * speed * speed * b * b;
        out.push((side.into(), -got.side / q));
        if let Some(id) = turn {
            out.push((id.into(), -got.turning / (q * b)));
        }
    }
    let length = 3.048;
    let (beam, draught) = (length * 0.1328, length * 0.0434);
    let mut tank = Tank {
        hull: ship(length, beam, draught, 0.506, 0.25 * length, 28),
        mass: 0.506 * length * beam * draught * RHO,
        centre: DVec3::new(0., 0., 0.5 * length),
        gyration: [0.25 * length, 0.35 * beam],
        sea: Sea::default(),
        patch: CELLS,
        step: tick() / 4.,
    };
    let mut start = tank.rest();
    start.turn = DQuat::from_rotation_y(-10f64.to_radians()) * start.turn;
    let speed = 0.28 * (G * length).sqrt();
    let got = tank.run(speed, 20., &start, |_, _, _, _| {});
    let q = 0.5 * RHO * speed * speed * length * draught;
    out.push(("drift.ship.y".into(), -got.side / q));
    out.push((
        "drift.ship.n".into(),
        -(got.turning - 0.5 * length * got.side) / (q * length),
    ));
    out
}
