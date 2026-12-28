use oxel_systems::ground::{Ground, Surface};
use oxel_systems::math::*;
use oxel_vehicle::rigid::{FREE_TRAVEL, GRAVITY, INERTIA, SPRUNG_MASS, spring_energy};
use oxel_vehicle::{Controls, Road, Vehicle};
use std::sync::Arc;

struct Plain;
impl Ground for Plain {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}
impl Road for Plain {}

/// Air that burns petrol and weighs nothing, so that it holds nothing back.
fn weightless(mut v: Vehicle) -> Vehicle {
    v.air.gas = 1e30;
    v
}

fn ledger(v: &Vehicle, origin: Vec3) -> (Vec3, Vec3) {
    let mut p = scale(v.velocity, SPRUNG_MASS);
    let w = inverse(v.orientation, v.angular_velocity);
    let mut l = add(
        cross(sub(v.position, origin), p),
        rotate(v.orientation, std::array::from_fn(|k| w[k] * INERTIA[k])),
    );
    for wheel in &v.wheels {
        let j = scale(wheel.velocity, wheel.mass());
        p = add(p, j);
        l = add(
            l,
            add(
                cross(sub(wheel.position, origin), j),
                scale(rotate(wheel.orientation, X), wheel.inertia() * wheel.omega),
            ),
        );
    }
    (p, l)
}

#[test]
fn unrestrained_spin_crosses_a_full_revolution_without_attitude_clamps() {
    let mut v = weightless(Vehicle::spawn(-5., 9., 0., &Plain));
    v.position[1] = 90.;
    v.angular_velocity = [0., 0., 3.2];
    v.sync_wheels();
    let start = v.center_of_mass();
    let (p, l) = ledger(&v, start);
    let mut low: f64 = 1.;
    let mut high: f64 = -1.;
    for i in 1..=240 {
        v.step(1. / 120., Controls::default(), &mut Plain);
        let t = i as f64 / 120.;
        low = low.min(v.up()[1]);
        if i > 180 {
            high = high.max(v.up()[1]);
        }
        let com = v.center_of_mass();
        let (pn, ln) = ledger(&v, com);
        let expected = add(
            start,
            add(scale(p, t / 1650.), scale(DOWN, 0.5 * GRAVITY * t * t)),
        );
        assert!(
            norm(sub(com, expected)) < 1e-7,
            "{i}: {expected:?}, {com:?}"
        );
        assert!(norm(sub(pn, add(p, scale(DOWN, 1650. * GRAVITY * t)))) < 1e-6);
        assert!(norm(sub(ln, l)) < 1e-5, "{i}: {ln:?}, {l:?}");
        assert!((v.orientation.iter().map(|q| q * q).sum::<f64>() - 1.).abs() < 1e-12);
    }
    assert!(low < -0.98 && high > 0.98, "{low} {high}");
}

#[test]
fn drive_brake_steer_and_internal_stops_cannot_change_total_airborne_spin() {
    let mut v = weightless(Vehicle::spawn(-12., 30., -1.1, &Plain));
    v.position[1] = 50.;
    v.angular_velocity = [0.8, 0.2, -0.5];
    v.wheels[1].travel_rate = -14.;
    v.wheels[3].travel_rate = 10.;
    v.sync_wheels();
    let (p, l) = ledger(&v, v.center_of_mass());
    let mut peak: f64 = 0.;
    for i in 1..=120 {
        v.step(
            1. / 60.,
            Controls {
                throttle: 1.,
                steer: if i < 30 { 1. } else { -1. },
                brake: i > 90,
                diff_lock: true,
                ..Controls::default()
            },
            &mut Plain,
        );
        let (pn, ln) = ledger(&v, v.center_of_mass());
        assert!(
            norm(sub(
                pn,
                add(p, scale(DOWN, 1650. * GRAVITY * i as f64 / 60.))
            )) < 1e-6
        );
        assert!(norm(sub(ln, l)) < 1e-5, "{i}: {ln:?}, {l:?}");
        for wheel in &v.wheels {
            peak = peak.max(wheel.omega);
            assert!(!wheel.grounded && (0.1..=0.48).contains(&wheel.travel));
        }
    }
    assert!(peak > 20.);
}

#[test]
fn point_impulse_updates_translation_and_moment_exactly_on_a_tilted_body() {
    let mut v = Vehicle::spawn(1.125, 4.25, 0.2, &Plain);
    v.orientation = compose(turn(Y, 0.8), turn(X, -1.31));
    v.sync_wheels();
    let origin = v.center_of_mass();
    let point = add(v.position, [1., -0.3, 1.5]);
    let j = [710., 315., -133.];
    v.apply_impulse_at_point(j, point);
    let (p, l) = ledger(&v, origin);
    assert!(norm(sub(p, j)) < 1e-9);
    assert!(norm(sub(l, cross(sub(point, origin), j))) < 1e-9);
}

fn in_flight(angular_velocity: Vec3) -> Vehicle {
    let mut v = weightless(Vehicle::default());
    v.position[1] = 24000.;
    v.angular_velocity = angular_velocity;
    for w in &mut v.wheels {
        w.travel = FREE_TRAVEL;
        w.omega = dot(w.local_axle(), angular_velocity);
    }
    v.sync_wheels();
    v
}

fn internal_energy(v: &Vehicle) -> f64 {
    let cm = scale(v.momenta().0, 1. / v.mass());
    let rel = sub(v.velocity, cm);
    let omega = inverse(v.orientation, v.angular_velocity);
    let mut e = SPRUNG_MASS * dot(rel, rel);
    for i in 0..3 {
        e += INERTIA[i] * omega[i].powi(2);
    }
    for w in &v.wheels {
        let vel = sub(w.velocity, cm);
        e += w.mass() * dot(vel, vel) + w.inertia() * w.omega.powi(2);
        e += 2. * spring_energy(w.travel);
    }
    for bar in &v.build.bars {
        let [a, b] = bar.wheels.map(|i| v.wheels[i].travel);
        e += bar.rate * (a - b).powi(2);
    }
    0.5 * e
}

#[test]
fn stable_major_axis_and_oblique_tumble_do_not_generate_energy() {
    for (rate, seconds) in [([0.2, 6., 0.2], 60), ([2., 3., 2.], 10)] {
        let mut v = in_flight(rate);
        let e = internal_energy(&v);
        for n in 1..=seconds * 240 {
            v.step(1. / 240., Controls::default(), &mut Plain);
            if n % 60 == 0 {
                assert!(
                    internal_energy(&v) < e + 0.01,
                    "{rate:?} {n} energy gain {} J",
                    internal_energy(&v) - e
                );
                if seconds == 60 {
                    assert!(inverse(v.orientation, v.angular_velocity)[1] > 5.9);
                }
            }
        }
    }
}

#[test]
fn the_engine_stops_pulling_at_its_highest_speed() {
    for four_wheel_drive in [false, true] {
        for throttle in [-1., 1.] {
            let mut v = in_flight([0.; 3]);
            let limit = v.power.make.limit;
            let mut top: f64 = 0.;
            for _ in 0..480 {
                let controls = Controls {
                    throttle,
                    low_gear: true,
                    four_wheel_drive,
                    ..Controls::default()
                };
                v.step(1. / 240., controls, &mut Plain);
                let drive = v.power.drive;
                let rear = v.wheels[2].omega - v.angular_velocity[0];
                assert!(rear * throttle > 0. && drive.gear as f64 * throttle > 0.);
                top = top.max(drive.crank);
            }
            assert!(
                (0.8..1.05).contains(&(top / limit)),
                "{top} rad/s of {limit}"
            );
        }
    }
}

#[test]
fn centrifugal_and_point_impulses_leave_no_outgoing_velocity_at_stops() {
    let mut v = in_flight([0., 0., 15.]);
    for w in &mut v.wheels {
        w.travel = 0.48;
    }
    v.sync_wheels();
    let e = internal_energy(&v);
    for _ in 0..30 {
        v.step(1. / 240., Controls::default(), &mut Plain);
        for w in &v.wheels {
            assert!(
                (w.travel - 0.48).abs() < 1e-8 && w.travel_rate.abs() < 1e-8,
                "{w:?}"
            );
        }
        assert!(internal_energy(&v) <= e + 1e-5);
    }
    let mut v = in_flight([0.; 3]);
    v.wheels[0].travel = 0.1;
    v.apply_impulse_at_point([0., -5000., 0.], v.position);
    assert!(v.wheels[0].travel_rate >= -1e-9);
}

#[test]
fn invalid_axes_release_controls_and_coast_is_continuous() {
    let update = |throttle, steer| {
        let mut v = in_flight([0.; 3]);
        for w in &mut v.wheels {
            w.omega = 22.;
        }
        v.step(
            1. / 240.,
            Controls {
                throttle,
                steer,
                ..Controls::default()
            },
            &mut Plain,
        );
        v
    };
    assert_eq!(update(f64::NAN, f64::INFINITY), update(0., 0.));
    assert!(
        (update(0.0009, 0.).wheels[2].omega - update(0.0011, 0.).wheels[2].omega).abs() < 0.001
    );
}

#[test]
fn oblique_tumble_pinned_at_droop_has_no_stop_chatter() {
    for rate in [[15., 0., 15.], [10., 8., 12.], [3., 6., 10.]] {
        let mut v = in_flight(rate);
        for w in &mut v.wheels {
            w.travel = 0.48;
        }
        // The pedal is all the way down from the start.
        v.braking = 1.;
        // And the hands hold the wheel, or they would do work on it.
        Arc::make_mut(&mut v.build).steering.rate = 0.;
        v.sync_wheels();
        let initial = internal_energy(&v);
        let mut peak = 0f64;
        let mut retreat = 0f64;
        for _ in 0..240 {
            v.step(
                1. / 240.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
                &mut Plain,
            );
            peak = peak.max(internal_energy(&v) - initial);
            for w in &v.wheels {
                retreat = retreat.max(0.48 - w.travel);
            }
        }
        let delta = internal_energy(&v) - initial;
        assert!(
            peak < 0.01,
            "{rate:?} {peak} J gain, {delta} J net, {retreat} m"
        );
        if rate[1] == 0. {
            // This tumbling state keeps all guides under tension throughout.
            assert!(
                delta.abs() < 1. && retreat < 1e-5,
                "{rate:?} {delta} {retreat}"
            );
        }
    }
}

#[test]
fn crossing_a_travel_stop_does_not_freeze_the_prismatic_joint() {
    let sample = |travel, subdivisions| {
        let mut v = in_flight([0.; 3]);
        v.wheels[0].travel = travel;
        v.wheels[0].travel_rate = -10.;
        v.sync_wheels();
        for _ in 0..subdivisions {
            v.step(
                1. / (240. * subdivisions as f64),
                Controls::default(),
                &mut Plain,
            );
        }
        (v.wheels[0].travel, v.wheels[0].travel_rate)
    };
    for start in [0.1000, 0.1001, 0.101, 0.105, 0.110, 0.115, 0.121] {
        let (s, rate) = sample(start, 1);
        let (s_ref, rate_ref) = sample(start, 128);
        assert!(
            (rate - rate_ref).abs() < 0.1 && (s - s_ref).abs() < 0.0005,
            "start={start}, {s},{rate} vs {s_ref},{rate_ref}"
        );
    }
}

#[test]
fn an_unloaded_shaft_turns_at_partial_throttle_in_both_directions() {
    for input in [-0.1f64, -0.01, 0.01, 0.1] {
        let mut v = in_flight([0.; 3]);
        let ground = &mut Plain;
        for k in 0..120 {
            v.step(
                1. / 240.,
                Controls {
                    throttle: input,
                    ..Default::default()
                },
                ground,
            );
            let omega = inverse(v.orientation, v.angular_velocity);
            let w = &v.wheels[0];
            let speed = (w.omega - dot(w.local_axle(), omega)) * input.signum();
            assert!(speed > 0. && speed < 200., "step {k} {input} {speed}");
        }
    }
}

#[test]
fn simultaneous_face_impulses_have_one_world_moment_about_the_sprung_origin() {
    let mut v = Vehicle::spawn(317., -501., 0.8, &Plain);
    v.orientation = compose(v.orientation, compose(turn(X, 0.6), turn(Z, -1.7)));
    v.velocity = [3., -0.9, 0.4];
    v.angular_velocity = [-0.4, 1., 0.8];
    v.wheels[2].coating_kg = 13.;
    v.wheels[3].travel = 0.1;
    v.sync_wheels();
    let origin = sub(v.position, [0.91, 1.7, -0.8]);
    let (p, l) = ledger(&v, origin);
    let free = [0.25, -0.4, 0.18];
    let (mut force, mut couple, mut expected) = ([0.; 3], free, free);
    for (arm, j) in [
        ([0.5, 1.4, -0.4], [5., 20., -4.]),
        ([-0.8, -0.25, 1.3], [-5., -20., 4.]),
        ([0.7, 0.2, -2.], [0.0001, 0., 0.]),
        ([-0.9, 0., 0.5], [0., -450., 0.]),
    ] {
        force = add(force, j);
        couple = add(couple, cross(arm, j));
        expected = add(expected, cross(sub(add(v.position, arm), origin), j));
    }
    v.apply_wrench(force, couple);
    let (after_p, after_l) = ledger(&v, origin);
    assert!(norm(sub(sub(after_p, p), force)) < 1e-9);
    assert!(norm(sub(sub(after_l, l), expected)) < 1e-9);
    assert!(v.wheels[3].travel_rate >= -1e-11);
}

#[test]
fn a_grain_striking_a_steered_wheel_transfers_the_full_hub_wrench() {
    use oxel_vehicle::rigid::SPIN_INERTIA;
    let mut v = Vehicle {
        orientation: turn(unit_or([1., -2., 3.], X), 1.1),
        position: [4., 5., 7.],
        ..Vehicle::default()
    };
    v.wheels[0].steer = 0.38;
    v.sync_wheels();
    let w = v.wheels[0];
    let axle = rotate(w.orientation, X);
    let j = [-1.2, 0.77, 0.3];
    let k = add(
        cross(rotate(w.orientation, [0.13, -0.35, 0.06]), j),
        scale(axle, 0.23),
    );
    let (p, l) = ledger(&v, [0.; 3]);
    v.apply_wheel_wrench(0, j, k);
    let (p1, l1) = ledger(&v, [0.; 3]);
    assert!(norm(sub(sub(p1, p), j)) < 1e-10);
    assert!(norm(sub(sub(l1, l), add(cross(w.position, j), k))) < 1e-10);
    assert!((v.wheels[0].omega - w.omega - dot(k, axle) / SPIN_INERTIA).abs() < 1e-12);
    assert!(v.wheels[0].travel_rate.abs() > 1e-4);
}

#[test]
fn airborne_debris_queries_the_whole_unloaded_meridian() {
    use oxel_vehicle::rigid::{tyre_distance, tyre_support};
    for a in [X, Y, Z, unit_or([1., 2., -3.], X)] {
        for i in -120..=120 {
            let n = rotate(turn(unit_or([-1., 0.5, 2.], Y), i as f64 * 0.04), Y);
            let p = tyre_support(a, n);
            let (d, normal) = tyre_distance(a, p);
            assert!(norm(sub(n, normal)) < 1e-8 && d.abs() < 1e-10);
            assert!(tyre_distance(a, scale(p, 1.001)).0 > 0.);
            assert!(tyre_distance(a, scale(p, 0.999)).0 < 0.);
        }
    }
}

#[test]
fn braking_in_the_air_leaves_the_wheels_their_spin() {
    // A locked wheel would hand its angular momentum to the body, which
    // would drop its nose by a quarter of a radian per second at 80 km/h.
    let mut v = in_flight([0.; 3]);
    v.velocity = [0., 0., 22.];
    for w in &mut v.wheels {
        w.velocity = v.velocity;
        w.omega = 50.;
    }
    v.sync_wheels();
    for w in &mut v.wheels {
        w.omega = 50.;
    }
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    for _ in 0..60 {
        v.step(1. / 60., brake, &mut Plain);
    }
    let pitch = inverse(v.orientation, v.angular_velocity)[0].abs();
    assert!(pitch < 0.05, "pitches at {pitch} rad/s");
    assert!(v.wheels.iter().all(|w| w.omega > 40.));
    // At walking pace the same pedal still locks them.
    v.velocity = [0.; 3];
    v.sync_wheels();
    for _ in 0..30 {
        v.step(1. / 60., brake, &mut Plain);
    }
    let body = inverse(v.orientation, v.angular_velocity);
    assert!(
        v.wheels
            .iter()
            .all(|w| (w.omega - dot(body, w.local_axle())).abs() < 1e-6)
    );
}
