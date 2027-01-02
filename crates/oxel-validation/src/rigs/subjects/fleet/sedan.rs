//! A compact 2 L automatic on road tyres. Only the aids fitted to the car
//! act in the road tests, so the steering stays fixed when the driver lifts.
use super::{Asphalt, GuestVehicle};
use crate::{
    Bench,
    pace::{tick, ticks},
};
use oxel_ground::{Column, Controls as GroundControls, Domain, Location, TyreKind as GroundTyre};
use oxel_vehicle::{Build, Controls, DrivingHelp, TyreKind, Vehicle, fleet, rigid::GRAVITY};
use std::sync::Arc;

fn pedals(throttle: f64, steer: f64) -> Controls {
    Controls {
        throttle,
        steer,
        tyre: TyreKind::Highway,
        help: DrivingHelp::Some,
        ..Controls::default()
    }
}

pub(super) fn road(bench: &mut Bench) {
    let mut car = Vehicle::new(fleet::sedan()).put(0., 0., 0., &Asphalt);
    let speed = 100. / 3.6;
    let mut time = f64::NAN;
    for i in 1..=ticks(20.) {
        let before = car.velocity[2];
        car.step(tick(), pedals(1., 0.), &mut Asphalt);
        let after = car.velocity[2];
        if after >= speed {
            time = (f64::from(i) - (after - speed) / (after - before)) * tick();
            break;
        }
    }
    // Correct the small excess speed at the tick boundary at equal mean deceleration.
    let scale = (speed / car.velocity[2]).powi(2);
    let start = car.position[2];
    let brake = Controls {
        brake: true,
        ..pedals(0., 0.)
    };
    let mut stop = f64::NAN;
    for _ in 0..ticks(10.) {
        car.step(tick(), brake, &mut Asphalt);
        if car.speed() < 0.1 {
            stop = (car.position[2] - start) * scale;
            break;
        }
    }
    // Class tolerances allow for launch technique and the 215 mm tyres in that test.
    bench.near("0–100 km/h", "s", time, 9.23, 0.8);
    bench.near("100–0 km/h", "m", stop, 41.86, 3.);
}

/// Approach on the straight, feed in steering over two seconds and let the
/// turn settle. Measure speed and yaw rate over the last lap segment.
fn circle(speed: f64, steer: f64) -> (Vehicle, f64, f64) {
    let mut car = Vehicle::new(fleet::sedan()).put(0., 0., 0., &Asphalt);
    let (mut mean, mut yaw) = (0., 0.);
    let samples = ticks(3.);
    for i in 0..ticks(18.) {
        let t = f64::from(i) * tick();
        let throttle = ((speed - car.speed()) * 0.65 + 0.14).clamp(0., 1.);
        car.step(
            tick(),
            pedals(throttle, steer * ((t - 7.) / 2.).clamp(0., 1.)),
            &mut Asphalt,
        );
        if i >= ticks(18.) - samples {
            mean += car.speed();
            yaw += car.angular_velocity[1];
        }
    }
    (car, mean / f64::from(samples), yaw / f64::from(samples))
}

pub(super) fn turn(bench: &mut Bench) {
    let (car, speed, yaw) = circle(19.5, 0.15);
    bench
        .near("skidpad radius", "m", speed / yaw, 150. * 0.3048, 2.)
        .must();
    bench.near(
        "sustained lateral acceleration",
        "g",
        speed * yaw / GRAVITY,
        0.82,
        0.04,
    );
    bench
        .near(
            "change from mean speed at the end of the turn",
            "m/s",
            car.speed() - speed,
            0.,
            0.1,
        )
        .must();

    // At about 0.6 g on a 40 m circle a passenger car should tighten its line
    // slightly. Compare yaw rate with the rate for the original radius at the
    // falling speed (ISO 9816). The limits on the response are assumptions.
    let steer = 0.123;
    let (mut car, initial, yaw) = circle(15.4, steer);
    let radius = initial / yaw;
    bench
        .near("radius before lift", "m", radius, 40., 2.)
        .must();
    bench
        .near("speed before lift", "km/h", 3.6 * initial, 55., 1.)
        .must();
    // ESV 1982, p. 846, fig. 5. At 55 km/h cars 8 and 15 cut about
    // 5–9 m inside the circle after a quadrant (read within a metre).
    // At release the velocity is tangent to the original circle. Project
    // the displacement onto that tangent and the line towards its centre.
    let [vx, _, vz] = car.velocity;
    let [x0, _, z0] = car.position;
    let (mut last_in, mut last_along) = (0., 0.);
    let (mut cut, mut lost, mut peak) = (f64::NAN, f64::NAN, 0_f64);
    for i in 1..=ticks(8.) {
        car.step(tick(), pedals(0., steer), &mut Asphalt);
        peak = peak.max(car.angular_velocity[1] * radius / car.speed());
        if i == ticks(2.) {
            lost = initial - car.speed();
        }
        let [x, _, z] = car.position;
        let inward = ((x - x0) * vz - (z - z0) * vx) / initial;
        let along = ((x - x0) * vx + (z - z0) * vz) / initial;
        if inward >= radius {
            let fraction = (radius - last_in) / (inward - last_in);
            cut = radius - (last_along + fraction * (along - last_along));
            break;
        }
        (last_in, last_along) = (inward, along);
    }
    bench
        .within("distance inside the original circle after a quadrant", "m", cut, 4. ..=10.)
        .gap("this six-speed automatic tightens less than the two 1982 cars, whose gearing is unspecified");
    bench
        .within(
            "peak yaw rate over original-circle rate after lift",
            "1",
            peak,
            1.01..=1.25,
        )
        .assumed();
    bench
        .within(
            "speed lost in two seconds off the throttle",
            "m/s",
            lost,
            0.1..=3.,
        )
        .assumed();
}

fn advance(world: &mut Domain, guest: &mut GuestVehicle) {
    world.step_among(
        tick(),
        GroundControls::default(),
        Some(guest.location()),
        &mut [guest],
    );
}

/// ESV 98-S2-W-36, appendices A and C. The sieve found 22.6% gravel, 64.5%
/// sand and 13% fines. Assume 15 cm of road base, partly packed and dry.
/// Table 3 gives 0.42 g for the front-drive sedan and 0.38–0.48 g across
/// vehicles with four-wheel ABS, corrected for the slight downhill grade.
pub(super) fn gravel(bench: &mut Bench) {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0.0339, 0.0966, 0.0195, 0.],
        compaction: 0.5,
        moisture: 0.05,
        ..Column::default()
    });
    let mut guest = GuestVehicle::spawn(fleet::sedan(), &world, Location::ZERO, 0.);
    let speed = 50. / 3.6;
    guest.vehicle.velocity[2] = speed;
    for wheel in &mut guest.vehicle.wheels {
        wheel.omega = speed / (wheel.mount.tyre.radius - wheel.deflection);
    }
    guest.vehicle.sync_wheels();
    let start = guest.location();
    guest.controls = GroundControls {
        brake: true,
        tyre: GroundTyre::Highway,
        help: DrivingHelp::Some,
        ..GroundControls::default()
    };
    let mut decel = f64::NAN;
    for _ in 0..ticks(10.) {
        advance(&mut world, &mut guest);
        if guest.vehicle.speed() < 0.1 {
            let dist = guest.location().relative_to(start)[2];
            decel = speed * speed / (2. * GRAVITY * dist);
            break;
        }
    }
    bench
        .within(
            "50–0 km/h on gravel, mean deceleration",
            "g",
            decel,
            0.38..=0.48,
        )
        .fitted();
}

/// Both start from rest with the game's normal controls and tread. Each gets
/// fresh soil. The last second distinguishes a bogged car from a slow start.
fn bog(build: Arc<Build>, bed: Column) -> (f64, f64, f64) {
    let mut world = Domain::new_empty(move |_: [f64; 2]| bed);
    let mut guest = GuestVehicle::spawn(build, &world, Location::ZERO, 0.);
    guest.controls.brake = true;
    for _ in 0..ticks(1.) {
        advance(&mut world, &mut guest);
    }
    let start = guest.location();
    let mut prev = start;
    let mut depth = 0_f64;
    guest.controls = GroundControls {
        throttle: 1.,
        ..GroundControls::default()
    };
    for i in 0..ticks(5.) {
        if i == ticks(4.) {
            prev = guest.location();
        }
        advance(&mut world, &mut guest);
        for w in &guest.vehicle.wheels[..2] {
            depth = depth.max(w.sinkage);
        }
    }
    (
        guest.location().relative_to(start)[2],
        guest.location().relative_to(prev)[2],
        depth,
    )
}

pub(super) fn loose(bench: &mut Bench) {
    for (name, soil, moisture) in [
        ("mud", [0., 0., 0., 0.6], 0.85),
        ("sand", [0., 0.6, 0., 0.], 0.02),
    ] {
        let bed = Column {
            soil,
            moisture,
            ..Column::default()
        };
        for (build, pickup) in [(fleet::sedan(), false), (fleet::pickup(), true)] {
            let label = format!("{} on {name}", build.name);
            let (dist, last, sunk) = bog(build, bed);
            bench
                .within(
                    &format!("{label} in 5 s"),
                    "m",
                    dist,
                    if pickup { 5.0..=50. } else { -0.5..=2. },
                )
                .assumed();
            bench
                .within(
                    &format!("{label} in the last second"),
                    "m",
                    last,
                    if pickup { 1.0..=20. } else { -0.5..=0.5 },
                )
                .assumed();
            bench
                .within(
                    &format!("{label} peak front sinkage"),
                    "m",
                    sunk,
                    0.05..=0.4,
                )
                .assumed();
        }
    }
}
