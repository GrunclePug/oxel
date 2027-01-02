//! Whole boats against sea trials, and what the first boat has to do.
use super::{Rows, all};
use crate::{tick, ticks};
use oxel_boat::body::*;
use oxel_boat::designs::*;
use oxel_boat::foil::G;
use oxel_boat::vessel::Vessel;
use std::f64::consts::PI;

const STILL: Sea = Sea {
    amplitude: 0.,
    number: 0.,
    heading: 0.,
    time: 0.,
};

fn heading(b: &Vessel) -> f64 {
    let a = b.ahead();
    a.x.atan2(a.z)
}
/// Runs until the speed stands still, and returns it.
fn steady(boat: &mut Vessel, h: f64, most: f64) -> f64 {
    let mut last = f64::MAX;
    let block = (4. / h) as usize;
    let mut t = 0.;
    while t < most {
        let mut sum = 0.;
        for _ in 0..block {
            boat.step(&STILL, h);
            sum += boat.speed();
        }
        t += 4.;
        let mean = sum / block as f64;
        if (mean - last).abs() < 0.002 * mean.abs().max(1.) {
            return mean;
        }
        last = mean;
    }
    last
}
/// Path of a full turn: advance, tactical and steady diameter in metres, and
/// the largest and steady heel.
struct Turn {
    advance: f64,
    tactical: f64,
    steady: f64,
    heel: f64,
    speed: f64,
}
fn circle(boat: &mut Vessel, wheel: f64, rate: f64, h: f64, most: f64) -> Turn {
    let from = boat.body.at;
    let first = heading(boat);
    let (mut turned, mut before) = (0f64, first);
    let mut out = Turn {
        advance: f64::NAN,
        tactical: f64::NAN,
        steady: f64::NAN,
        heel: 0.,
        speed: 0.,
    };
    let (mut heel, mut speed, mut spin, mut n) = (0., 0., 0., 0.);
    for _ in 0..(most / h) as usize {
        boat.wheel += (wheel - boat.wheel).clamp(-rate * h, rate * h);
        boat.step(&STILL, h);
        let now = heading(boat);
        let d = (now - before + 3. * PI).rem_euclid(2. * PI) - PI;
        let was = turned.abs();
        turned += d;
        before = now;
        let way = boat.body.at - from;
        let (along, aside) = (
            way.x * first.sin() + way.z * first.cos(),
            way.x * first.cos() - way.z * first.sin(),
        );
        if was < 0.5 * PI && turned.abs() >= 0.5 * PI {
            out.advance = along;
        }
        if was < PI && turned.abs() >= PI {
            out.tactical = aside.abs();
        }
        if turned.abs() > 2. * PI {
            heel += boat.heel();
            speed += boat.body.velocity.length();
            spin += boat.body.spin.y.abs();
            n += 1.;
        }
        if turned.abs() > 4. * PI {
            break;
        }
    }
    out.steady = 2. * speed / spin;
    // Positive leans into the turn.
    out.heel = -(heel / n) * wheel.signum();
    out.speed = speed / n;
    out
}

pub fn ship() -> Rows {
    let mut boat = tanker().with_patch(128);
    let length = 320.;
    let h = 1. / 20.;
    let goal = 15.5 * 0.514444;
    boat.body.velocity = boat.ahead() * goal;
    // The shaft speed that keeps the speed of the test, then held. Such a ship
    // does not run straight by itself, so somebody steers.
    let course = heading(&boat);
    for _ in 0..(900. / h) as usize {
        let spin = boat.body.spin.y;
        boat.wheel = (-2. * (heading(&boat) - course) - 60. * spin).clamp(-0.6, 0.6);
        boat.step(&STILL, h);
        let d = &mut boat.drives[0];
        d.fixed = Some(
            d.fixed.expect("the shaft of the tanker has a set speed")
                + (goal - boat.body.velocity.length()) * 0.02 * h,
        );
    }
    println!(
        "tanker: {:.3} m/s at {:.3} turns a second (test 1.241)",
        boat.speed(),
        boat.drives[0].spin / (2. * PI)
    );
    // To starboard, 2.34 degrees a second.
    let t = circle(
        &mut boat,
        -35f64.to_radians(),
        2.34f64.to_radians(),
        h,
        3000.,
    );
    vec![
        ("turn.advance".into(), t.advance / length),
        ("turn.tactical".into(), t.tactical / length),
        ("turn.steady".into(), t.steady / length),
    ]
}

pub fn outboard() -> Rows {
    let h = tick() / 2.;
    let speeds = [
        ("2000", 2000.),
        ("3000", 3000.),
        ("4000", 4000.),
        ("5000", 5000.),
        ("5900", 5900.),
    ];
    let mut jobs: Vec<Box<dyn FnOnce() -> Rows + Send>> = vec![];
    for (id, rpm) in speeds {
        jobs.push(Box::new(move || {
            let mut boat = warrior().with_patch(128);
            boat.drives[0].fixed = Some(rpm * RPM / 1.75);
            let v = steady(&mut boat, h, 80.);
            let d = &boat.drives[0];
            println!(
                "warrior at {rpm} rpm: {v:.2} m/s, trim {:.1}, {:.0} N, {:.0} kW, air {:.2}",
                boat.trim(),
                d.thrust,
                d.torque * d.spin * 1e-3,
                d.wake.air
            );
            vec![(format!("boat.rpm.{id}"), v)]
        }));
    }
    jobs.push(Box::new(move || {
        let mut boat = warrior().with_patch(128);
        boat.drives[0].throttle = 1.;
        let v = steady(&mut boat, h, 80.);
        let d = &boat.drives[0];
        println!(
            "warrior, throttle open: {v:.2} m/s at {:.0} rpm",
            d.spin * 1.75 / RPM
        );
        vec![("boat.fuel".into(), d.made.fuel * 1e3)]
    }));
    for (power, mass) in [
        (50., 1438.),
        (50., 1213.),
        (35., 1438.),
        (35., 1288.),
        (35., 1213.),
    ] {
        jobs.push(Box::new(move || {
            let mut boat = predator(mass, power).with_patch(128);
            boat.drives[0].throttle = 1.;
            let v = steady(&mut boat, h, 120.);
            let d = &boat.drives[0];
            println!(
                "predator {power} hp {mass} kg: {v:.2} m/s at {:.0} rpm, trim {:.1}, {:.0} N",
                d.spin * 1.85 / RPM,
                boat.trim(),
                d.thrust
            );
            vec![(format!("boat.power.{power}.{mass}"), v)]
        }));
    }
    all(jobs).into_iter().flatten().collect()
}

/// Full speed, trim and turning diameter of the loaded first boat.
fn trial(h: f64) -> [f64; 3] {
    let mut boat = first(true).with_patch(128);
    boat.drives.iter_mut().for_each(|d| d.throttle = 1.);
    let v = steady(&mut boat, h, 90.);
    let trim = boat.trim();
    let t = circle(&mut boat, 0.6, 1., h, 90.);
    [v, trim, t.steady]
}
pub fn first_boat() -> Rows {
    let h = tick() / 2.;
    let length = FIRST.length;
    let mut jobs: Vec<Box<dyn FnOnce() -> Rows + Send>> = vec![];
    let ahead = move |loaded: bool| {
        let mut boat = first(loaded).with_patch(128);
        boat.drives.iter_mut().for_each(|d| d.throttle = 1.);
        let v = steady(&mut boat, h, 90.);
        (boat, v)
    };
    jobs.push(Box::new(move || {
        let (mut boat, v) = ahead(true);
        println!(
            "first boat loaded: {v:.2} m/s, trim {:.1}, {:.0} rpm, {:.0} N each",
            boat.trim(),
            boat.drives[0].spin * 2. / RPM,
            boat.drives[0].thrust
        );
        let t = circle(&mut boat, 0.6, 1., h, 90.);
        println!(
            "its turn: steady {:.1} m at {:.1} m/s, tactical {:.1} m, heel {:.1}",
            t.steady, t.speed, t.tactical, t.heel
        );
        vec![
            ("first.loaded".into(), v),
            ("first.turn".into(), t.tactical / length),
            ("first.heel".into(), t.heel),
        ]
    }));
    jobs.push(Box::new(move || {
        let (boat, v) = ahead(false);
        println!(
            "first boat light: {v:.2} m/s, trim {:.1}, {:.0} rpm",
            boat.trim(),
            boat.drives[0].spin * 2. / RPM
        );
        vec![("first.light".into(), v)]
    }));
    jobs.push(Box::new(move || {
        let (mut boat, _) = ahead(true);
        let from = boat.body.at;
        let mut t = 0.;
        while boat.speed() > 0. && t < 60. {
            boat.drives.iter_mut().for_each(|d| d.lever(-1., h));
            boat.step(&STILL, h);
            t += h;
        }
        println!("full astern from full speed: {t:.1} s");
        vec![("first.stop".into(), (boat.body.at - from).length() / length)]
    }));
    jobs.push(Box::new(move || {
        let mut boat = first(true).with_patch(128);
        boat.drives.iter_mut().for_each(|d| d.gear = 0.);
        for _ in 0..(8. / h) as usize {
            boat.step(&STILL, h);
        }
        boat.drives.iter_mut().for_each(|d| d.gear = 1.);
        let draught = boat.wet.draught;
        println!(
            "first boat at rest: trim {:.2}, draught {draught:.3} m",
            boat.trim()
        );
        // One ahead, one astern: time for one turn.
        boat.drives[0].gear = -1.;
        boat.drives.iter_mut().for_each(|d| d.throttle = 1.);
        let (mut t, mut turned, mut before) = (0., 0., heading(&boat));
        while f64::abs(turned) < 2. * PI && t < 90. {
            boat.step(&STILL, h);
            let now = heading(&boat);
            turned += (now - before + 3. * PI).rem_euclid(2. * PI) - PI;
            before = now;
            t += h;
        }
        vec![("first.draught".into(), draught), ("first.spin".into(), t)]
    }));
    jobs.push(Box::new(move || {
        // Held by the sand: full throttle astern.
        let mut boat = first(true);
        boat.body.free = [0.; 6];
        boat.drives
            .iter_mut()
            .for_each(|d| (d.gear, d.throttle) = (-1., 1.));
        for _ in 0..(20. / h) as usize {
            boat.step(&STILL, h);
        }
        let pull: f64 = -boat.drives.iter().map(|d| d.thrust).sum::<f64>();
        println!(
            "astern at rest: {pull:.0} N at {:.0} rpm, air {:.2}",
            -boat.drives[0].spin * 2. / RPM,
            boat.drives[0].wake.air
        );
        vec![("first.back".into(), pull / (0.4 * 0.25 * boat.mass() * G))]
    }));
    jobs.push(Box::new(move || {
        // Roll at rest: heel, let go, time the swings.
        let mut boat = first(true).with_patch(128);
        boat.body.turn = glam::DQuat::from_rotation_z(0.12) * boat.body.turn;
        let (mut before, mut ups) = (boat.heel(), vec![]);
        for i in 0..(20. / h) as usize {
            boat.step(&STILL, h);
            let now = boat.heel();
            if before < 0. && now >= 0. {
                ups.push(i as f64 * h);
            }
            before = now;
        }
        let period = if ups.len() > 1 {
            (ups[ups.len().min(4) - 1] - ups[0]) / (ups.len().min(4) - 1) as f64
        } else {
            f64::NAN
        };
        // Metacentric height from the righting arm of the hull itself.
        let mut small = first(true);
        let centre = small.centre;
        small.body.turn = glam::DQuat::from_rotation_z(0.03) * small.body.turn;
        let arm = -small.hull.afloat(&small.body, centre).1.x;
        let height = arm / 0.03;
        let (beam, draught) = (2. * 1.4, 0.4);
        let c = 0.373 + 0.023 * beam / draught - 0.043 * length / 100.;
        println!("roll period {period:.2} s, metacentric height {height:.2} m");
        vec![(
            "roll.period".into(),
            period / (2. * c * beam / height.sqrt()),
        )]
    }));
    all(jobs).into_iter().flatten().collect()
}

pub fn sim() -> Rows {
    let mut jobs: Vec<Box<dyn FnOnce() -> Rows + Send>> = vec![];
    jobs.push(Box::new(|| {
        let got = all(vec![
            Box::new(|| trial(tick() / 2.)) as Box<dyn FnOnce() -> [f64; 3] + Send>,
            Box::new(|| trial(1. / 480.)),
        ]);
        println!("speed, trim and turn at 120 and 480 Hz: {got:.3?}");
        let worst = (0..3)
            .map(|k| (got[0][k] / got[1][k] - 1.).abs())
            .fold(0., f64::max);
        vec![("sim.step".into(), worst)]
    }));
    jobs.push(Box::new(|| {
        let mut boat = first(true).with_patch(128);
        boat.drives.iter_mut().for_each(|d| d.gear = 0.);
        for _ in 0..2 * ticks(60.) {
            boat.step(&STILL, tick() / 2.);
        }
        vec![("sim.rest".into(), boat.body.velocity.length())]
    }));
    all(jobs).into_iter().flatten().collect()
}
