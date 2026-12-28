//! Propellers against open-water, four-quadrant, cavitation and depth tests.
use super::{Rows, rms};
use crate::{tick, ticks};
use oxel_boat::data::{bseries, numbers};
use oxel_boat::foil::{G, RHO};
use oxel_boat::prop::*;
use std::f64::consts::PI;

const DEEP: f64 = 100.;

/// KT and KQ at an advance ratio.
fn open(p: &Propeller, j: f64, turns: f64) -> [f64; 2] {
    let w = Inflow {
        along: j * turns * p.diameter,
        depth: DEEP,
        down: [-1., 0.],
        ..Default::default()
    };
    coefficients(p, &p.settled(turns * 2. * PI, &w).0, turns)
}
fn coefficients(p: &Propeller, l: &Load, turns: f64) -> [f64; 2] {
    let k = RHO * turns * turns * p.diameter.powi(4);
    [l.thrust / k, l.torque / (k * p.diameter)]
}
/// Errors over the working range, over the values at rest.
pub fn series(law: Law, blades: usize, area: f64, pitch: f64) -> [f64; 2] {
    let p = Propeller {
        law,
        ..wageningen(1., blades, area, pitch)
    };
    let real = |j| bseries(blades as f64, area, pitch, j);
    let first = real(0.);
    let errors: Vec<[f64; 2]> = (0..)
        .map(|i| i as f64 * 0.1)
        .take_while(|&j| real(j)[0] > 0.)
        .map(|j| {
            let (a, b) = (open(&p, j, 5.), real(j));
            [0, 1].map(|k| (a[k] - b[k]) / first[k])
        })
        .collect();
    [0, 1].map(|k| rms(errors.iter().map(|e| e[k])))
}
/// CT* and CQ* at an angle of the flow at 0.7 of the radius.
fn quadrant(p: &Propeller, degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    let speed = 0.7 * PI * 5. * p.diameter;
    let w = Inflow {
        along: speed * s,
        depth: DEEP,
        down: [-1., 0.],
        ..Default::default()
    };
    let load = p.settled(2. * speed * c / (0.7 * p.diameter), &w).0;
    let k = 0.5 * RHO * speed * speed * PI * 0.25 * p.diameter.powi(2);
    [load.thrust / k, load.torque / (k * p.diameter)]
}
/// Errors over all directions of flow and turning, over the largest values.
pub fn four(law: Law, blades: usize, area: f64, pitch: f64) -> [f64; 2] {
    let p = Propeller {
        law,
        ..wageningen(1., blades, area, pitch)
    };
    let table: Vec<_> = numbers(include_str!(
        "../../../../oxel-boat/data/fourquadrant_table.csv"
    ))
    .into_iter()
    .filter(|r| r[0] == blades as f64 && r[1] == area && r[2] == pitch)
    .collect();
    assert!(!table.is_empty());
    let errors: Vec<[f64; 2]> = table
        .iter()
        .map(|r| {
            let m = quadrant(&p, r[3]);
            [m[0] - r[4], m[1] - r[5]]
        })
        .collect();
    [0, 1].map(|k| {
        let most = table.iter().map(|r| r[4 + k].abs()).fold(0., f64::max);
        rms(errors.iter().map(|e| e[k])) / most
    })
}

pub fn open_water() -> Rows {
    let mut out = vec![];
    let mut put = |id: &str, v: f64| out.push((id.to_string(), v));
    let worst = |all: Vec<[f64; 2]>, k: usize| all.iter().map(|e| e[k]).fold(0., f64::max);
    let fit: Vec<_> = [0.8, 1.0, 1.2]
        .map(|p| series(Law::default(), 4, 0.7, p))
        .to_vec();
    let mean = |k: usize| rms(fit.iter().map(|e| e[k]));
    put("prop.fit.kt", mean(0));
    put("prop.fit.kq", mean(1));
    let rest = [
        (3, 0.65, 1.),
        (5, 0.75, 1.),
        (4, 0.55, 1.),
        (4, 0.85, 1.),
        (4, 0.7, 0.6),
        (4, 0.7, 1.4),
        (3, 0.5, 1.),
    ];
    let held: Vec<_> = rest
        .iter()
        .map(|&(z, a, p)| series(Law::default(), z, a, p))
        .collect();
    put("prop.series.kt", worst(held.clone(), 0));
    put("prop.series.kq", worst(held, 1));
    let b575 = wageningen(1., 5, 0.75, 1.);
    let best = (0..45).map(|i| i as f64 * 0.025).map(|j| {
        let [t, q] = open(&b575, j, 5.);
        t * j / (2. * PI * q)
    });
    put("prop.series.eta", best.fold(0., f64::max));
    let sva = vp1304();
    put("prop.pptc.kt0", open(&sva, 0., 15.)[0]);
    let work = open(&sva, 0.93, 15.);
    put("prop.pptc.kt", work[0]);
    put("prop.pptc.kq", 10. * work[1]);
    let fit = four(Law::default(), 4, 0.7, 1.);
    put("prop.quad.fit", fit[0]);
    let held: Vec<_> = [(4, 0.7, 0.6), (4, 0.7, 1.4), (3, 0.65, 1.), (5, 0.75, 1.)]
        .iter()
        .map(|&(z, a, p)| four(Law::default(), z, a, p))
        .collect();
    put("prop.quad.kt", worst(held.clone(), 0));
    put("prop.quad.kq", worst(held, 1));
    put("prop.astern", open(&b575, 0., -5.)[0]);
    put("prop.locked", quadrant(&b575, 90.)[0]);
    out
}

/// VP1304 of SVA Potsdam: five blades, skewed, controllable pitch.
pub fn vp1304() -> Propeller {
    let mut table: Vec<[f64; 5]> =
        numbers(include_str!("../../../../oxel-boat/data/pptc_geometry.csv"))
            .iter()
            .map(|r| [r[0], r[3], r[5], r[13], r[11]])
            .filter(|r| r.iter().all(|x| x.is_finite()))
            .collect();
    if table.last().expect("the table has rows")[0] < 1. {
        let t = *table.last().expect("the table has rows");
        table.push([1., 0., t[2], t[3], t[4]]);
    }
    Propeller::new(0.25, 5., &table, 0.3)
}
/// KCA 514 of the King's College series: elliptical outline, flat faces.
fn kca514() -> Propeller {
    let outline = |x: f64| 2. * (x * (1. - x)).max(0.).sqrt();
    let whole: f64 = (0..800)
        .map(|i| outline(0.2 + (i as f64 + 0.5) * 1e-3))
        .sum::<f64>()
        * 1e-3;
    // Area of three blades over that of the disc: 3 c R / (pi/4 D^2).
    let widest = 0.95 * PI / 4. / (3. * 0.5 * whole);
    let table: Vec<[f64; 5]> = (0..=16)
        .map(|i| {
            let x = 0.2 + 0.05 * i as f64;
            let c = widest * outline(x);
            let t = (0.045 * (1. - x) + 0.003 * x) / c.max(0.05);
            [x, c, 1.4, 0.5 * t, t]
        })
        .collect();
    Propeller::new(0.4, 3., &table, 0.2)
}

pub fn cavitation() -> Rows {
    let mut out = vec![];
    let sva = vp1304();
    // Vapour pressure number on the turning speed: the test sets it through
    // the tunnel's pressure, here the turning speed does.
    let depth = 1.5;
    let head = AIR - VAPOUR + RHO * G * depth;
    for (id, j, sigma) in [
        ("prop.cav.1", 1.019, 2.024),
        ("prop.cav.2", 1.269, 1.424),
        ("prop.cav.3", 1.408, 2.0),
    ] {
        let turns = (2. * head / (RHO * sigma)).sqrt() / sva.diameter;
        let w = Inflow {
            along: j * turns * sva.diameter,
            depth,
            down: [-1., 0.],
            ..Default::default()
        };
        let got = coefficients(&sva, &sva.settled(turns * 2. * PI, &w).0, turns)[0];
        out.push((id.to_string(), got / open(&sva, j, turns)[0]));
    }
    let kca = kca514();
    let tests = numbers(include_str!(
        "../../../../oxel-boat/data/kca514_cavitation.csv"
    ));
    for (id, sigma) in [
        ("prop.cav.kca2", 2.0),
        ("prop.cav.kca1", 1.0),
        ("prop.cav.kca05", 0.5),
    ] {
        let speed = (2. * head / (RHO * sigma)).sqrt();
        // Over the advance ratios of the test.
        let most = tests
            .iter()
            .filter(|r| r[0] == sigma)
            .map(|r| r[2])
            .map(|j| {
                let turns = speed / (j * kca.diameter);
                let w = Inflow {
                    along: speed,
                    depth,
                    down: [-1., 0.],
                    ..Default::default()
                };
                coefficients(&kca, &kca.settled(turns * 2. * PI, &w).0, turns)[0]
            });
        out.push((id.to_string(), most.fold(0., f64::max)));
    }
    out
}

/// Loads near the surface over those far below, `h` in radii.
fn shallow(p: &Propeller, j: f64, h: f64) -> [f64; 2] {
    let turns = 16.;
    let w = Inflow {
        along: j * turns * p.diameter,
        depth: 0.5 * h * p.diameter,
        down: [-1., 0.],
        ..Default::default()
    };
    let mut wake = p.still();
    let mut load = Load::default();
    let dt = 0.05 / turns;
    let (mut sum, mut n) = ([0.; 2], 0.);
    for i in 0..8000 {
        load = p.step(&mut wake, turns * 2. * PI, &w, dt);
        if i >= 7000 {
            sum[0] += load.thrust;
            sum[1] += load.torque;
            n += 1.;
        }
    }
    let _ = load;
    let mean = Load {
        thrust: sum[0] / n,
        torque: sum[1] / n,
        ..Default::default()
    };
    let (a, b) = (coefficients(p, &mean, turns), open(p, j, turns));
    [a[0] / b[0], a[1] / b[1]]
}

pub fn depth() -> Rows {
    let mut out = vec![];
    let p1374 = wageningen(0.25, 4, 0.6, 1.1);
    let mut powers = vec![];
    for (j, h) in [
        ("0", "1.2"),
        ("0.4", "1.0"),
        ("0.8", "1.0"),
        ("0", "0.5"),
        ("0.2", "1.0"),
        ("0.6", "1.0"),
        ("0.6", "0.5"),
        ("0.8", "0.5"),
        ("0.6", "0.0"),
        ("0.8", "0.0"),
        ("0.4", "-0.5"),
    ] {
        let [t, q] = shallow(
            &p1374,
            j.parse().expect("j is a number"),
            h.parse().expect("h is a number"),
        );
        if t < 0.9 {
            powers.push(q.ln() / t.ln());
        }
        out.push((format!("prop.depth.j{j}h{h}"), t));
    }
    let other = wageningen(0.25, 4, 0.447, 1.2);
    out.push(("prop.depth.other0".into(), shallow(&other, 0., 1.)[0]));
    out.push(("prop.depth.other8".into(), shallow(&other, 0.8, 1.)[0]));
    out.push((
        "prop.depth.torque".into(),
        powers.iter().sum::<f64>() / powers.len() as f64,
    ));
    let dry = Inflow {
        along: 1.,
        depth: -0.126,
        down: [-1., 0.],
        ..Default::default()
    };
    out.push((
        "prop.depth.air".into(),
        p1374.settled(100., &dry).0.thrust.abs(),
    ));
    // Heave with a period of 4 s, as in the test, between 0 and 3 radii.
    let (turns, mut wake) = (16., p1374.still());
    let deep = open(&p1374, 0., turns)[0];
    let (mut lost, mut back, mut before) = (f64::NAN, f64::NAN, 1.);
    let dt = 0.05 / turns;
    for i in 0..(8. / dt) as usize {
        let t = i as f64 * dt;
        let h = 1.5 + 1.5 * (2. * PI * t / 4.).cos();
        let w = Inflow {
            depth: 0.125 * h,
            down: [-1., 0.],
            ..Default::default()
        };
        let now = coefficients(
            &p1374,
            &p1374.step(&mut wake, turns * 2. * PI, &w, dt),
            turns,
        )[0] / deep;
        if t > 3. {
            if before >= 0.5 && now < 0.5 {
                lost = h;
            }
            if before < 0.5 && now >= 0.5 {
                back = h;
            }
        }
        before = now;
    }
    out.push(("prop.depth.hyst".into(), back - lost));
    out
}

pub fn side_and_jet() -> Rows {
    let mut out = vec![];
    let slanted = |p: &Propeller, j: f64, degrees: f64| {
        let turns = 5.;
        let (s, c) = f64::to_radians(degrees).sin_cos();
        let v = j * turns * p.diameter;
        let w = Inflow {
            along: v * c,
            across: [v * s, 0.],
            depth: DEEP,
            down: [-1., 0.],
            cover: 0.,
        };
        p.settled(turns * 2. * PI, &w).0
    };
    let p = wageningen(1., 4, 0.7, 1.);
    out.push((
        "prop.oblique.kt".into(),
        slanted(&p, 0.8, 15.).thrust / slanted(&p, 0.8, 0.).thrust,
    ));
    let p = wageningen(1., 4, 0.689, 1.1);
    let l = slanted(&p, 0.88, 10.);
    out.push(("prop.oblique.side".into(), l.side[0] / l.thrust));
    // Four propellers at rest with pitch ratios as in the measurements.
    let speeds = [0.75, 0.85, 0.95, 1.0].map(|pitch| {
        let p = wageningen(1., 4, 0.6, pitch);
        let w = Inflow {
            depth: DEEP,
            down: [-1., 0.],
            ..Default::default()
        };
        let (l, wake) = p.settled(10. * PI, &w);
        let most = (1..50)
            .map(|i| p.jet(&wake, 0., 0.35, i as f64 * 0.01)[0])
            .fold(0., f64::max);
        most / (5. * coefficients(&p, &l, 5.)[0].sqrt())
    });
    out.push(("prop.jet.speed".into(), speeds.iter().sum::<f64>() / 4.));
    // One second that crosses every state.
    let p = wageningen(0.4, 4, 0.6, 1.);
    let mut wake = p.still();
    let (mut given, mut thrust, mut size) = (0., 0., 0.);
    let dt = tick() / 4.;
    for i in 0..4 * ticks(1.) {
        let t = i as f64 * dt;
        let w = Inflow {
            along: 5. * (5. * t).sin(),
            across: [1., 0.5],
            depth: 0.4 * (9. * t).cos(),
            down: [-1., 0.],
            cover: 0.,
        };
        let l = p.step(&mut wake, 120. * (7. * t).cos(), &w, dt);
        given += wake.given[0];
        thrust += l.thrust * dt;
        size += (l.thrust * dt).abs();
    }
    out.push(("prop.jet.books".into(), (given - thrust).abs() / size));
    // The hole deepens until the water at its bottom has one known speed.
    let tests = numbers(include_str!("../../../../oxel-boat/data/scour.csv"));
    let tests: Vec<_> = tests.iter().take(9).collect();
    let share = |r: &Vec<f64>, height: f64| on_bed(r[6], 0.01 * r[2], 0.01 * height)[0];
    let end = tests[..3]
        .iter()
        .map(|r| share(r, r[3] + r[10]).ln())
        .sum::<f64>()
        / 3.;
    let worst = tests[3..]
        .iter()
        .map(|r| on_bed(r[6], 0.01 * r[2], 1.)[0] / end.exp() / (0.01 * (r[3] + r[10])))
        .max_by(|a, b| a.ln().abs().total_cmp(&b.ln().abs()));
    out.push(("jet.scour".into(), worst.expect("six tests are compared")));
    out
}
