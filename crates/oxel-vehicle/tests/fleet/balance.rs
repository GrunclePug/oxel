//! Rider inputs and balance on two wheels.
use super::*;

const RATES: [i32; 3] = [30, 60, 144];

/// Exercise single substeps as well as whole pictures. A delayed response to a
/// brief press disappears from a measurement made after the gearbox settles.
#[test]
fn the_rider_passes_each_press_and_release_to_the_motor() {
    for hz in [30, 60, 144, 240] {
        for material in [0, 1, 3, 4] {
            let mut road = Plain {
                material,
                ..Plain::default()
            };
            let mut v = stands(&fleet::motorcycle(), &road);
            v.velocity = scale(v.forward(), 2.);
            for w in &mut v.wheels {
                w.omega = 2. / (w.mount.tyre.radius - w.deflection);
            }
            v.sync_wheels();
            for (gas, brake) in [
                (1., false),
                (0.2, true),
                (0., true),
                (0.75, false),
                (0., false),
            ] {
                let controls = Controls {
                    brake,
                    ..go(gas, 0.8)
                };
                v.step(1. / f64::from(hz), controls, &mut road);
                assert_eq!(v.telemetry().gas, gas, "{hz} Hz on {material}");
                assert_eq!(v.pressed, brake);
                assert_eq!(v.braking, f64::from(u8::from(brake)));
            }
        }
    }
}

/// A spinning tread can easily outrun the bike while the crank is
/// still pulling in top gear.
#[test]
fn a_fast_rear_wheel_cannot_close_the_throttle() {
    let mut road = Plain::default();
    let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
    v.velocity = scale(v.forward(), 32.);
    v.wheels[0].omega = 32. / v.wheels[0].mount.tyre.radius;
    let spin = 166.;
    v.wheels[1].omega = spin;
    v.power.drive.gear = 6;
    v.power.drive.crank = spin * v.build.gears.ratio(6, false);
    assert!(v.power.drive.crank < v.build.engine.limit);
    v.sync_wheels();
    v.step(1. / 240., go(0.7, 0.), &mut road);
    assert_eq!(v.telemetry().gas, 0.7);
}

#[test]
fn a_rider_has_neither_a_wheel_governor_nor_a_brake_delay() {
    for build in [fleet::motorcycle(), fleet::pickup()] {
        let mut tuned = Tuned::new(Tuning::of(&build));
        let mut board = Board::default();
        board.read(&mut tuned);
        let has = |path| board.rows.iter().any(|row| row.path == path);
        assert!(has("engine/speed limit"));
        assert_eq!(has("engine/top speed"), build.rider.is_none());
        assert_eq!(has("driver aids/brake delay"), build.rider.is_none());
        if build.rider.is_none() {
            let top = Order::Set("engine/top speed".into(), Value::Number(40.));
            let delay = Order::Set("driver aids/brake delay".into(), Value::Number(0.2));
            assert!(top.obey(&mut tuned).is_empty());
            assert!(delay.obey(&mut tuned).is_empty());
            let changed = tuned.build();
            assert_eq!(changed.governed, 40.);
            assert_eq!(changed.aids.bites, 0.2);
        }
    }
}

/// The clutch opens on the shift. A short press while the wheels
/// no longer drive the crank still reaches the motor.
#[test]
fn a_shift_opens_the_clutch_and_leaves_the_throttle_alone() {
    let mut road = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &road);
    drive(&mut v, &mut road, TICK, 1., brake());
    v.roll_at(17.);
    v.power.drive.gear = 1;
    v.power.drive.crank = v.wheels[1].omega * v.build.gears.ratio(1, false);
    for asks in [0.7, 1., 0.2, 0.] {
        v.step(1. / 240., go(asks, 0.), &mut road);
        assert_eq!(v.power.drive.gear, 2);
        assert_eq!(v.power.pulls(), 0.);
        assert_eq!(v.telemetry().gas, asks);
    }
}

/// Rolling backwards with the controls released is not a brake request.
#[test]
fn a_slope_cannot_press_the_brake_for_the_player() {
    let mut road = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &road);
    v.velocity = scale(v.forward(), -0.4);
    v.sync_wheels();
    v.step(TICK, go(0., 0.), &mut road);
    assert!(!v.pressed);
    assert_eq!(v.braking, 0.);
}

/// Full steering at every speed from a walk on. The inside leg took the lean they had asked for
/// for a fall and pushed against it with all it had. On loose ground the bike then came round
/// the wrong way, and on a road it lifted the tyres off and threw the bike over.
#[test]
fn a_full_turn_goes_to_the_requested_side_and_stays_on_its_tyres() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        for material in [0, 1, 2] {
            for kmh in [8., 10., 12., 14., 17., 20., 23., 27., 35.] {
                for steer in [-1., 1.] {
                    let ride = format!("{hz} Hz, {kmh} km/h on {material}, to {steer}");
                    let mut road = Plain {
                        material,
                        ..Plain::default()
                    };
                    let mut v = stands(&fleet::motorcycle(), &road);
                    v.velocity = scale(v.forward(), kmh / 3.6);
                    for w in &mut v.wheels {
                        w.omega = kmh / 3.6 / (w.mount.tyre.radius - w.deflection);
                    }
                    v.sync_wheels();
                    let (mut turned, mut wrong) = (0., 0_f64);
                    for i in 0..3 * hz {
                        let gas = (0.12 + 0.4 * (kmh / 3.6 - ahead(&v))).clamp(0., 1.);
                        let turns = if i < hz / 2 { 0. } else { steer };
                        v.step(dt, go(gas, turns), &mut road);
                        assert!(!v.fallen && !v.chassis_grounded, "{ride}: down");
                        turned += steer * v.angular_velocity[1].to_degrees() * dt;
                        wrong = wrong.min(turned);
                    }
                    assert!(
                        turned > 30. && wrong > -8.,
                        "{ride}: {turned} degrees, {wrong} the wrong way"
                    );
                }
            }
        }
    }
}

/// The brake that keeps a stopped rider on a slope is gone on
/// the very first step of drive, including a small trigger press.
#[test]
fn a_boot_on_the_ground_holds_only_a_stationary_machine() {
    for hz in [30, 60, 144] {
        let mut road = Slope(0.05);
        let mut v = stands(&fleet::motorcycle(), &road);
        let dt = 1. / f64::from(hz);
        drive(&mut v, &mut road, dt, 2., brake());
        assert!(v.stance.as_ref().unwrap().boots().iter().any(|&n| n > 0.));
        v.step(dt, go(0., 0.), &mut road);
        assert!(v.pressed && v.braking == 1.);
        v.step(dt, go(0.01, 0.), &mut road);
        assert_eq!(v.telemetry().gas, 0.01);
        assert!(!v.pressed && v.braking == 0.);
    }
}

/// A leg must carry weight on the loose inside of both bends. A pose
/// over the ground without an impulse at the sole cannot stop a fall.
#[test]
fn an_inside_boot_carries_its_share_when_the_rear_steps_out() {
    #[derive(Default)]
    struct Bend {
        loads: [f64; 2],
    }
    impl Ground for Bend {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                material: 1,
                ..Surface::default()
            }
        }
        fn apply(&mut self, c: Contact) {
            if let Some(i @ 2..=5) = c.wheel {
                self.loads[i / 2 - 1] += c.normal_load * c.dt;
            }
        }
    }
    impl Road for Bend {}
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut on = Bend::default();
        let mut v = stands(&fleet::motorcycle(), &on);
        let speed = 2.5;
        v.velocity = scale(v.forward(), speed);
        for w in &mut v.wheels {
            w.omega = speed / (w.mount.tyre.radius - w.deflection);
        }
        v.sync_wheels();
        for (foot, side) in [1., -1.].into_iter().enumerate() {
            let mut spin = 0_f64;
            let (mut held, mut out, mut seconds) = (0., 0., 0.);
            for i in 0..3 * hz {
                let t = f64::from(i) * dt;
                let gas = if t < 0.35 {
                    1.
                } else {
                    (0.1 + 0.4 * (speed - ahead(&v))).clamp(0., 1.)
                };
                on.loads = [0.; 2];
                v.step(dt, go(gas, side * 0.85), &mut on);
                assert!(
                    !v.chassis_grounded && !v.fallen,
                    "{hz} Hz going {side} after {t}s"
                );
                spin = spin.max(v.wheels[1].patch_speed.slip);
                if t > 0.7 && v.lean()[0] * side > 0. && (0.6..4.1).contains(&ahead(&v)) {
                    seconds += dt;
                    out += if v.feet()[foot] > 0.9 { dt } else { 0. };
                    held += on.loads[foot];
                }
            }
            assert!(spin > 1., "{hz} Hz, rear slip {spin} m/s");
            assert!(
                seconds > 0.3 && out >= 0.9 * seconds,
                "{hz} Hz, foot {foot} out for {out} of {seconds} s"
            );
            assert!(
                held > 10. * seconds,
                "{hz} Hz, foot {foot} supplied only {held} N s"
            );
        }
    }
}

/// With all of the gas held from a standing start they have to catch
/// the first slide, then get on, even on a slight cross-slope.
#[test]
fn straight_away_across_a_grade_with_the_throttle_wide_open() {
    struct Run {
        material: u32,
        grade: f64,
    }
    impl Ground for Run {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let grade = self.grade;
            Surface {
                height: grade * (x + z),
                normal: unit_or([-grade, 1., -grade], Y),
                material: self.material,
                ..Surface::default()
            }
        }
    }
    impl Road for Run {}
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        for material in [0, 1, 2, 3] {
            for grade in [-0.03, 0.03] {
                let mut road = Run { material, grade };
                let mut v = stands(&fleet::motorcycle(), &road);
                drive(&mut v, &mut road, dt, 1., brake());
                let mut peak = 0_f64;
                for i in 0..5 * hz {
                    v.step(dt, go(1., 0.), &mut road);
                    assert!(
                        !v.chassis_grounded && !v.fallen,
                        "{hz} Hz, {material} on {grade} at {i}"
                    );
                    peak = peak.max(ahead(&v));
                    if i == 0 {
                        assert_eq!(v.telemetry().gas, 1., "{hz} Hz, {material} on {grade}");
                    }
                }
                assert!(
                    peak >= 30. / 3.6,
                    "{hz} Hz, {material} on {grade} reached {peak} m/s"
                );
            }
        }
    }
}

/// Brief contact with a guard is not a trip of the tip-over switch.
#[test]
fn a_scrape_cannot_close_the_throttle_or_pull_the_lever() {
    let mut road = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &road);
    v.orientation = turn(Z, -1.3);
    v.chassis_grounded = true;
    v.sync_wheels();
    v.step(1. / 240., go(0.65, 0.), &mut road);
    assert!(!v.fallen && !v.pressed);
    assert_eq!(v.telemetry().gas, 0.65);
    assert_eq!(v.braking, 0.);
}

/// Hold the throttle open from rest, then add full left or right.
/// A spinning rear tyre still leaves the rider the front to turn with.
#[test]
fn a_turn_under_full_drive_begins_on_the_requested_side() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        for material in [1, 3] {
            let mut road = Plain {
                material,
                ..Plain::default()
            };
            let mut starts = stands(&fleet::motorcycle(), &road);
            drive(&mut starts, &mut road, dt, 1., brake());
            for i in 1..=3 * hz {
                starts.step(dt, go(1., 0.), &mut road);
                assert_eq!(starts.telemetry().gas, 1.);
                if ![hz / 2, hz, 2 * hz].contains(&i) {
                    continue;
                }
                for side in [-1., 1.] {
                    let mut v = starts.clone();
                    let mut turned = 0.;
                    let mut away = 0_f64;
                    for _ in 0..2 * hz {
                        let before = v.yaw();
                        v.step(dt, go(1., side), &mut road);
                        assert!(
                            !v.fallen && !v.chassis_grounded,
                            "{hz} Hz on {material}, {i}, {side}"
                        );
                        assert_eq!(v.telemetry().gas, 1.);
                        let delta = v.yaw() - before;
                        turned += side * delta.sin().atan2(delta.cos()).to_degrees();
                        away = away.max(-turned);
                    }
                    assert!(
                        turned > 20. && away <= 10.,
                        "{hz} Hz on {material}, {i}, {side}, turned {turned}°, away {away}°"
                    );
                }
            }
            assert!(ahead(&starts) > 20. / 3.6, "{hz} Hz on {material}");
        }
    }
}

/// Apply both brakes as soon as the rider has established the bank.
/// The old full squeeze unloaded the back and put the frame down.
#[test]
fn braking_from_a_ten_degree_bend_keeps_the_frame_off_the_road() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        for side in [-1., 1.] {
            let mut road = Plain::default();
            let mut v = stands(&fleet::motorcycle(), &road);
            v.roll_at(10.);
            let bank = 10_f64.to_radians();
            for _ in 0..2 * hz {
                v.step(dt, go(0.15, side * 0.75), &mut road);
                if side * v.lean()[0] >= bank {
                    break;
                }
            }
            assert!(side * v.lean()[0] >= bank && !v.fallen);
            for _ in 0..5 * hz {
                v.step(dt, brake(), &mut road);
                assert!(
                    !v.chassis_grounded && !v.fallen,
                    "{hz} Hz, side {side}, bank {}°, speed {} m/s",
                    v.lean()[0].to_degrees(),
                    v.speed()
                );
            }
            assert!(v.speed() < 0.15);
        }
    }
}
