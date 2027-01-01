use super::*;

fn rolling(speed: f64, road: &Plain) -> Vehicle {
    let mut v = stands(&fleet::motorcycle(), road);
    v.velocity = [0., 0., speed];
    for wheel in &mut v.wheels {
        wheel.omega = speed / (wheel.mount.tyre.radius - wheel.deflection);
    }
    v.sync_wheels();
    v
}

#[test]
fn a_short_press_takes_the_motorcycle_towards_the_requested_side() {
    for material in [0, 3] {
        let cruise = |speed| {
            if speed == 0. {
                0.65
            } else if material == 0 {
                0.04
            } else {
                0.28
            }
        };
        let speeds = [
            0., 0.8, 1.5, 2., 2.4, 3., 4., 5., 6., 7., 10., 15., 18., 24., 30., 35., 45., 52.,
        ];
        // Pick up speed through the handover from direct steering and
        // coast on a light stick. Both used to prolong the opposite lock.
        let transitions = [(3.7, 1.), (4.05, 1.), (4.2, 1.), (4.25, 0.), (10., 0.)];
        for (speed, throttle) in speeds
            .map(|s| (s, cruise(s)))
            .into_iter()
            .chain(transitions)
        {
            for steer in [-1_f64, -0.6, -0.3, -0.1, 0.1, 0.3, 0.6, 1.] {
                let sign = steer.signum();
                for hz in [30, 60, 144] {
                    let mut road = Plain {
                        material,
                        ..Plain::default()
                    };
                    let mut v = rolling(speed, &road);
                    let dt = 1. / f64::from(hz);
                    if speed == 0. {
                        // At a stop they are on the boot of that side by then.
                        drive(
                            &mut v,
                            &mut road,
                            dt,
                            1.,
                            Controls {
                                brake: true,
                                ..go(0., steer)
                            },
                        );
                    }
                    let from = v.position[0];
                    // The front contact first goes outside the bend. Measure
                    // the direction of travel of the whole machine at 0.5 s,
                    // then let the headstock catch up with it. On this matrix
                    // from 5 m/s up, the largest outward heading was 4.24°,
                    // back through 0° by 0.77 s. The slowest peak roll per
                    // unit input was 36.9°/s (lane change data in DRIVING.md).
                    let mut worst = 0.0_f64;
                    let mut outward = 0.;
                    let mut peak = 0.0_f64;
                    for tick in 1..=hz {
                        v.step(
                            dt,
                            Controls {
                                keys: steer.abs() == 1.,
                                tyre: oxel_vehicle::TyreKind::AllTerrain,
                                ..go(throttle, steer)
                            },
                            &mut road,
                        );
                        let heading = sign * v.yaw().to_degrees();
                        worst = worst.min(heading);
                        if heading < -0.01 {
                            outward = f64::from(tick) * dt;
                        }
                        let [bank, roll] = v.lean().map(f64::to_degrees);
                        peak = peak.max(sign * roll);
                        if tick == hz / 2 {
                            let lateral = v.momenta().0[0] / v.mass();
                            assert!(
                                // At a stand their hips still slide over to that boot.
                                sign * bank > 0.
                                    && sign * lateral > if speed == 0. { -0.02 } else { 0. }
                                    && sign * (v.position[0] - from) > 0.,
                                "material {material}, {speed} m/s, gas {throttle}, {steer}, {hz} Hz: bank {bank}°, sideways {lateral} m/s at {} m",
                                v.position[0]
                            );
                        }
                    }
                    let turn = sign * v.yaw().to_degrees();
                    assert!(
                        !v.fallen
                            && turn > 0.
                            && worst > -5.
                            && outward <= 0.9
                            && (speed < 5. || peak >= 30. * steer.abs()),
                        "material {material}, {speed} m/s, gas {throttle}, {steer}, {hz} Hz: {worst}° outward for {outward}s then {turn}°, peak {peak}°/s"
                    );
                }
            }
        }
    }
}

#[test]
fn the_clutch_does_not_skid_the_rear_tyre_into_a_fast_turn() {
    // Roll into a bend with the clutch out and the engine at idle.
    // Re-engaging sixth has to spin up the crank, taking torque from
    // the rear wheel just as it unloads.
    for hz in [30, 60, 144] {
        for speed in [40., 45., 48., 52.] {
            for throttle in [0.04, 0.15] {
                let mut road = Plain::default();
                let mut v = rolling(speed, &road);
                let input = Controls {
                    tyre: oxel_vehicle::TyreKind::AllTerrain,
                    ..go(throttle, 0.1)
                };
                let mut skid = 0_f64;
                for _ in 0..hz / 2 {
                    v.step(1. / f64::from(hz), input, &mut road);
                    let w = &v.wheels[1];
                    let rolls = w.omega * (w.mount.tyre.radius - w.deflection);
                    skid = skid.max(1. - rolls / ahead(&v));
                }
                assert!(
                    skid < 0.15 && v.yaw() > 0.,
                    "{hz} Hz, {speed} m/s, gas {throttle}: skid {skid}, heading {}",
                    v.yaw().to_degrees()
                );
            }
        }
    }
}

#[test]
fn walking_back_uses_the_requested_side_and_so_does_the_supporting_boot() {
    for steer in [-1., 1.] {
        for hz in [30, 60, 144] {
            let mut road = Plain::default();
            let mut v = rolling(0., &road);
            let dt = 1. / f64::from(hz);
            for _ in 0..2 * hz {
                v.step(dt, go(0., steer), &mut road);
            }
            let foot = usize::from(steer < 0.);
            assert!(v.feet()[foot] > 0.95 && v.feels.soles[foot].is_some());
            assert!(steer * v.lean()[0] > 0.);
            for _ in 0..2 * hz {
                v.step(dt, go(-1., steer), &mut road);
            }
            // With the bars to the left the front backs to the right.
            // The tail travels to the left of the original line.
            assert!(
                steer * v.wheels[1].position[0] > 0.05 && steer * v.yaw() < -0.1,
                "{:?} at {} rad",
                v.wheels[1].position,
                v.yaw()
            );
            // On the way back it rocks from one boot to the other.
            assert!(v.lean()[0].abs() < 0.1 && !v.fallen, "{:?}", v.lean());
        }
    }
}

#[test]
fn the_rider_picks_up_the_old_lean_when_changing_sides() {
    for material in [0, 3] {
        for speed in [5., 7., 10., 15., 24., 35.] {
            for hz in [30, 60, 144] {
                let mut road = Plain {
                    material,
                    ..Plain::default()
                };
                let mut v = rolling(speed, &road);
                let dt = 1. / f64::from(hz);
                let ask = |steer| Controls {
                    tyre: oxel_vehicle::TyreKind::AllTerrain,
                    ..go(if material == 0 { 0.04 } else { 0.28 }, steer)
                };
                drive(&mut v, &mut road, dt, 1., ask(1.));
                assert!(v.lean()[0] > 0.);
                drive(&mut v, &mut road, dt, 0.8, ask(-1.));
                // Measure the turn over the last stretch of the bend. The
                // yaw rate at one instant picks up each steering correction.
                let heading = v.yaw();
                drive(&mut v, &mut road, dt, 0.2, ask(-1.));
                assert!(
                    !v.fallen && v.lean()[0] < 0. && v.yaw() < heading,
                    "material {material}, {speed} m/s, {hz} Hz: lean {:?}, turn {}",
                    v.lean(),
                    v.yaw() - heading
                );
            }
        }
    }
}

#[test]
fn a_turn_in_the_air_exchanges_spin_but_does_not_change_course() {
    for steer in [-1., 1.] {
        for hz in [30, 60, 144] {
            let mut road = Plain::default();
            let mut v = rolling(12., &road);
            v.translate([0., 4., 0.]);
            v.air.pressure = 0.;
            let (straight, spin) = v.momenta();
            let dt = 1. / f64::from(hz);
            drive(&mut v, &mut road, dt, 0.25, go(0., steer));
            let (now, after) = v.momenta();
            assert!(v.wheels.iter().all(|w| !w.grounded));
            assert!(steer * v.feels.aims > 0. && (now[0] - straight[0]).abs() < 1e-7);
            assert!(norm(sub(after, spin)) < 1e-7);
        }
    }
}

/// The outstretched boot supplies the same impulse on any surface. A
/// bed that can print shapes also sees the rider's fitted sole size.
#[test]
fn a_supporting_boot_supplies_its_shape_and_the_same_load() {
    use oxel_systems::ground::Underside;
    #[derive(Default)]
    struct Soil {
        floor: Plain,
        feet: usize,
        size: [f64; 2],
    }
    impl Ground for Soil {
        fn sample(&self, x: f64, z: f64) -> Surface {
            self.floor.sample(x, z)
        }
        fn apply(&mut self, contact: Contact) {
            self.floor.apply(contact);
        }
        fn apply_shape(&mut self, c: Contact, shape: &Underside) {
            assert!(c.normal_load > 0.);
            let [length, width] = self.size;
            assert_eq!(c.width, width);
            assert!(c.length == 0.5 * length || c.length == 0.25 * length);
            let relief = (0..40).map(|k| {
                let z = (f64::from(k) / 40. - 0.5) * c.length;
                shape.at(z, 0.1 * c.width).map_or(0., |p| p.groove)
            });
            assert!(relief.fold(0., f32::max) > 0.001, "no tread in the print");
            assert!(
                shape.at(0.48 * c.length, 0.45 * c.width).unwrap().away > 0.,
                "a work boot has rounded ends"
            );
            self.feet += 1;
            self.apply(c);
        }
    }
    impl Road for Soil {}
    for hz in [30, 60, 144] {
        let mut plain = Plain::default();
        let mut soft = Soil::default();
        let mut a = rolling(0., &plain);
        let mut build = fleet::motorcycle();
        let boot = Arc::make_mut(&mut build).rider.as_mut().unwrap();
        if hz == 60 {
            (boot.sole, boot.boot) = (0.27, 0.10);
        }
        soft.size = [boot.sole, boot.boot];
        a.rebuild(build);
        let mut b = a.clone();
        let dt = 1. / f64::from(hz);
        for _ in 0..hz {
            let input = go(-1., 0.2);
            a.step(dt, input, &mut plain);
            b.step(dt, input, &mut soft);
        }
        assert!(soft.feet > 0, "no boot reached the ground at {hz} Hz");
        assert_eq!(plain.borne, soft.floor.borne);
        assert_eq!(a.position, b.position);
        assert_eq!(a.velocity, b.velocity);
    }
}

/// The float inside a bank-angle sensor follows the resultant in a turn.
/// It cannot diagnose a crash from a single angle, especially in free fall.
#[test]
fn the_tip_over_switch_waits_for_the_bike_to_lie_down() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        for side in [-1., 1.] {
            let mut road = Plain::default();
            let mut v = rolling(0., &road);
            drive(&mut v, &mut road, dt, 1., brake());
            let half = -side * 0.5 * 70_f64.to_radians();
            v.orientation = [0., 0., half.sin(), half.cos()];
            v.position[1] = 6.;
            v.angular_velocity = [0.; 3];
            v.sync_wheels();
            drive(&mut v, &mut road, dt, 0.5, go(0., 0.));
            assert!(!v.chassis_grounded && v.wheels.iter().all(|w| !w.grounded));
            assert!(!v.fallen && v.telemetry().fires, "in the air at {hz} Hz");
            v.position[1] = 0.45;
            v.angular_velocity = [0.; 3];
            v.velocity = [0.; 3];
            v.sync_wheels();
            drive(&mut v, &mut road, dt, 0.2, go(0., 0.));
            assert!(!v.fallen && v.telemetry().fires, "first touch at {hz} Hz");
            drive(&mut v, &mut road, dt, 3., go(0., 0.));
            assert!(v.fallen && !v.telemetry().fires, "lying down at {hz} Hz");
        }
    }
}

/// The same throttle should keep pulling through a bend on the shoulder.
/// A narrower circle needs a larger sideways force at the same speed.
#[test]
fn a_powered_bend_balances_on_the_shoulder_of_both_tyres() {
    for hz in [30, 60, 144] {
        for speed in [12., 20.] {
            let mut road = Plain::default();
            let mut v = rolling(speed, &road);
            let dt = 1. / f64::from(hz);
            let (mut bank, mut held, mut pull) = (0., 0., 0.);
            for i in 0..5 * hz {
                let steer = if i >= hz / 2 { 1. } else { 0. };
                v.step(
                    dt,
                    Controls {
                        tyre: oxel_vehicle::TyreKind::AllTerrain,
                        ..go(0.4, steer)
                    },
                    &mut road,
                );
                assert!(
                    !v.fallen && v.telemetry().fires,
                    "cut out after {} s",
                    f64::from(i) * dt
                );
                if i >= 4 * hz {
                    let lean = v.lean()[0];
                    bank += lean.to_degrees() * dt;
                    held += (ahead(&v) * v.angular_velocity[1] / v.gravity)
                        .atan()
                        .to_degrees()
                        * dt;
                    pull += v.wheels[1].tractive_force * dt;
                    for w in &v.wheels {
                        assert!(w.normal_load > 200., "lost the road at {lean} rad");
                        let across = dot(sub(w.point, w.position), rotate(w.orientation, X));
                        assert!(
                            across > 0.15 * w.mount.tyre.width,
                            "missing shoulder contact at {across} m"
                        );
                    }
                }
            }
            assert!(
                (43.5..=51.).contains(&bank) && (bank - held).abs() < 7. && pull > 0.,
                "{speed} m/s at {hz} Hz: leans {bank}°, balances at {held}°, pulls {pull} N"
            );
        }
    }
}

/// A braking rider brings one boot out over time, and does not change legs
/// or pick that foot back up as the last few newtons of brake load settle.
#[test]
fn locking_both_wheels_keeps_one_foot_down_across_a_slope() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        for grade in [-0.12, 0., 0.12] {
            let mut road = Slope(grade);
            let mut v = rolling(3., &Plain::default());
            let mut previous = v.feet();
            let mut planted = None;
            for i in 0..4 * hz {
                v.step(
                    dt,
                    Controls {
                        handbrake: true,
                        ..brake()
                    },
                    &mut road,
                );
                let out = v.feet();
                for k in 0..2 {
                    assert!(
                        // A foot that has to catch it is down within 0.14 s.
                        (out[k] - previous[k]).abs() < 11. * dt,
                        "grade {grade} at {hz} Hz: {previous:?} to {out:?}"
                    );
                }
                previous = out;
                if i < 2 * hz {
                    continue;
                }
                let foot = usize::from(out[1] > out[0]);
                assert!(
                    out[foot] > 0.95 && out[1 - foot] < 0.05 && !v.fallen,
                    "grade {grade} at {hz} Hz: {out:?}, lean {:?}",
                    v.lean()
                );
                let sole = v.feels.soles[foot].expect("a planted foot keeps its target");
                if let Some((side, old)) = planted {
                    assert_eq!(side, foot);
                    assert!(norm(sub(old, sole)) < dt);
                }
                planted = Some((foot, sole));
            }
        }
    }
}

/// Where the ground ends beside a standing motorcycle, the boot has no place in the air.
#[test]
fn a_boot_over_a_drop_lets_go_of_the_ground() {
    struct Ledge(f64);
    impl Ground for Ledge {
        fn sample(&self, x: f64, _: f64) -> Surface {
            Surface {
                height: if x.abs() > 0.2 { -self.0 } else { 0. },
                ..Surface::default()
            }
        }
    }
    impl Road for Ledge {}

    let mut v = rolling(0., &Plain::default());
    let dt = 1. / 60.;
    let mut road = Ledge(0.);
    for _ in 0..120 {
        v.step(dt, brake(), &mut road);
    }
    let foot = usize::from(v.feet()[1] > v.feet()[0]);
    assert!(v.feels.soles[foot].is_some());
    let mut far = v.clone();
    road.0 = 3.;
    v.step(dt, brake(), &mut road);
    assert!(v.feet()[foot] > 0. && v.feels.soles == [None; 2]);
    far.follow_rider(&road, dt);
    assert!(far.feet()[foot] > 0. && far.feels.soles == [None; 2]);
}

/// Soft ground meets a sliding boot below the old surface. Its reaction
/// must oppose the motion and every joule must be paid for by that boot.
#[test]
fn a_moving_dab_rubs_the_soil_in_the_direction_of_travel() {
    use oxel_systems::ground::{Strength, Underside};

    #[derive(Default)]
    struct Catch {
        loads: Vec<Contact>,
    }
    impl Ground for Catch {
        fn sample(&self, x: f64, _: f64) -> Surface {
            if x.abs() > 0.2 {
                Surface {
                    material: 3,
                    soil_depth: 0.3,
                    ..Surface::default()
                }
            } else {
                Surface::default()
            }
        }
        fn strength(&self, x: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
            (x.abs() > 0.2).then_some(Strength {
                shear_pa: pressure * 0.6,
                shear_length: 0.02,
                sinkage: (pressure / 2e6).min(0.04),
                ..Strength::default()
            })
        }
        fn apply_shape(&mut self, c: Contact, _: &Underside) {
            self.loads.push(c);
        }
    }
    impl Road for Catch {}

    for hz in [30, 60, 144] {
        let mut road = Catch::default();
        let mut v = rolling(2., &Plain::default());
        let half = -0.06_f64;
        v.orientation = [0., 0., half.sin(), half.cos()];
        v.sync_wheels();
        for _ in 0..hz {
            v.step(1. / f64::from(hz), brake(), &mut road);
        }
        let rub = road
            .loads
            .iter()
            .filter(|c| c.slip_speed > 0.2 && c.work > 0.);
        let mut work = 0.;
        for c in rub {
            assert!(c.point[1] < 0. && c.sinkage > 0.);
            let slip = add(
                scale(c.forward, c.slip_speed),
                scale(cross(c.normal, c.forward), c.lateral_speed),
            );
            assert!((dot(slip, c.impulse) - c.work).abs() < 1e-8);
            work += c.work;
        }
        assert!(
            work > 0.1,
            "no drag at {hz} Hz, {} contacts",
            road.loads.len()
        );

        // The rider can push backwards with their feet, but not cancel
        // an unexpected slide across the road by pushing along it.
        let mut v = rolling(0., &Plain::default());
        let back = go(-1., 0.);
        for _ in 0..hz {
            v.step(1. / f64::from(hz), back, &mut road);
        }
        v.velocity[0] += 1.;
        v.sync_wheels();
        road.loads.clear();
        v.step(1. / f64::from(hz), back, &mut road);
        assert!(
            road.loads
                .iter()
                .any(|c| { c.lateral_speed > 0.5 && c.impulse[0] > 0. && c.work > 0. }),
            "no lateral drag while walking back at {hz} Hz"
        );
    }
}

/// Measure curvature from the track of the machine, independently of
/// the rider's yaw estimate. Circle through the last second of travel.
#[test]
fn measured_turns_lean_further_on_a_road_than_in_loose_soil() {
    for speed in [12., 20.] {
        for (material, moisture) in [(0, 0.), (1, 0.), (2, 0.), (4, 0.85)] {
            let angles = [30, 60, 144].map(|hz| {
                let mut road = Plain {
                    material,
                    moisture,
                    ..Plain::default()
                };
                let mut v = rolling(speed, &road);
                let mut points = [[0.; 3]; 3];
                let (mut bank, mut pace) = (0., 0.);
                let dt = 1. / f64::from(hz);
                for step in 1..=6 * hz {
                    let steer = f64::from(u8::from(step > hz / 2));
                    let gas = (0.5 + 0.3 * (speed - v.speed())).clamp(0., 1.);
                    v.step(
                        dt,
                        Controls {
                            tyre: oxel_vehicle::TyreKind::AllTerrain,
                            ..go(gas, steer)
                        },
                        &mut road,
                    );
                    if step >= 5 * hz && step % (hz / 2) == 0 {
                        let [x, _, z] = v.position;
                        points[(2 * step / hz - 10) as usize] = [x, 0., z];
                    }
                    if step > 5 * hz {
                        assert!(
                            !v.fallen && v.telemetry().fires,
                            "material {material} at {hz} Hz"
                        );
                        bank += v.lean()[0].to_degrees() * dt;
                        pace += v.speed() * dt;
                    }
                }
                let [a, b, c] = points;
                let (u, w) = (sub(b, a), sub(c, b));
                let radius = norm(u) * norm(w) * norm(sub(c, a)) / (2. * norm(cross(u, w)));
                let ideal = (pace * pace / (v.gravity * radius)).atan().to_degrees();
                let range = if material == 0 { 43.5..51. } else { 3.0..30. };
                assert!(
                    range.contains(&bank) && (bank - ideal).abs() < 7.,
                    "material {material} at {hz} Hz: {pace:.2} m/s on {radius:.1} m, \
                     leans {bank:.1}°, expected {ideal:.1}° plus tyre width"
                );
                bank
            });
            assert!(
                angles.iter().all(|a| (a - angles[1]).abs() < 1.0),
                "{material}: {angles:?}"
            );
        }
    }
}

/// A road corner that runs onto wet clay can still put the bike on
/// its side. The tyres have to slide and the frame has to touch first.
#[test]
fn grip_runs_out_before_the_ignition_in_a_washout() {
    for hz in [30, 60, 144] {
        let mut road = Plain::default();
        let mut v = rolling(15., &road);
        let dt = 1. / f64::from(hz);
        let turn = Controls {
            tyre: oxel_vehicle::TyreKind::AllTerrain,
            ..go(0.2, 1.)
        };
        drive(&mut v, &mut road, dt, 4., turn);
        let mut slipped = false;
        let mut touch = None;
        road.material = 4;
        road.moisture = 0.85;
        for i in 0..6 * hz {
            v.step(dt, turn, &mut road);
            slipped |= !v.chassis_grounded
                && v.wheels
                    .iter()
                    .any(|w| w.grounded && w.patch_speed.lateral.abs() > 0.5);
            if v.chassis_grounded {
                touch.get_or_insert(i);
            }
            if !v.telemetry().fires {
                assert!(slipped && v.fallen);
                let waited =
                    f64::from(i - touch.expect("the frame must touch before the cut-off")) * dt;
                assert!(waited >= 0.45, "cut after {waited} s at {hz} Hz");
                break;
            }
        }
        assert!(
            slipped && v.fallen && !v.telemetry().fires,
            "{hz} Hz: {:?}",
            v.lean()
        );
    }
}

/// The rider must be able to finish a stop from road speed and set
/// one foot down even when the rear wheel starts to lift.
#[test]
fn braking_both_wheels_from_road_speed_ends_on_one_boot() {
    for hz in [30, 60, 144] {
        for grade in [-0.12, 0., 0.12] {
            let mut v = rolling(10., &Plain::default());
            let mut road = Slope(grade);
            let stop = Controls {
                handbrake: true,
                tyre: oxel_vehicle::TyreKind::AllTerrain,
                ..brake()
            };
            for _ in 0..4 * hz {
                v.step(1. / f64::from(hz), stop, &mut road);
            }
            let feet = v.feet();
            assert!(
                v.speed() < 0.05
                    && !v.fallen
                    && v.up()[1] > 0.95
                    && (feet[0] - feet[1]).abs() > 0.95,
                "{hz} Hz on grade {grade}: {:?}, {feet:?}, speed {}",
                v.up(),
                v.speed()
            );
        }
    }
}

/// The bars and the throttle both need authority as a tyre approaches
/// its limit. A rider who asks for a little more lean must still be able
/// to feed the engine and then pick the bike up out of the bend.
#[test]
fn a_high_lean_keeps_enough_grip_to_drive_and_straighten() {
    for hz in [30, 60, 144] {
        for side in [-1., 1.] {
            let mut road = Plain::default();
            let mut v = rolling(15., &road);
            let mut build = fleet::motorcycle();
            let rider = Arc::make_mut(&mut build).rider.as_mut().unwrap();
            rider.leans = 0.85;
            rider.trusts = 0.95;
            v.rebuild(build);
            let dt = 1. / f64::from(hz);
            let mut bank = 0.;
            let mut drive = 0.;
            for k in 0..8 * hz {
                let steer = if (hz / 2..5 * hz).contains(&k) {
                    side
                } else {
                    0.
                };
                let gas = (0.5 + 0.3 * (15. - v.speed())).clamp(0., 1.);
                let input = Controls {
                    tyre: oxel_vehicle::TyreKind::AllTerrain,
                    ..go(gas, steer)
                };
                v.step(dt, input, &mut road);
                assert!(
                    v.telemetry().fires && !v.fallen && !v.chassis_grounded,
                    "{hz} Hz at {k}, lean {:?}",
                    v.lean()
                );
                if (4 * hz..5 * hz).contains(&k) {
                    bank += side * v.lean()[0].to_degrees() * dt;
                    drive += v.wheels[1].tractive_force * dt;
                    assert!(v.wheels.iter().all(|w| w.grounded));
                }
            }
            assert!(
                (44. ..=51.).contains(&bank) && drive > 0.,
                "{hz} Hz, {bank} degrees and {drive} N rear drive"
            );
            assert!(v.lean()[0].abs() < 0.05, "exits at {:?}", v.lean());
        }
    }
}
