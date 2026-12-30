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
                    let mut worst = 0.0_f64;
                    for _ in 0..hz / 2 {
                        v.step(
                            dt,
                            Controls {
                                keys: steer.abs() == 1.,
                                tyre: oxel_vehicle::TyreKind::AllTerrain,
                                ..go(throttle, steer)
                            },
                            &mut road,
                        );
                        worst = worst.min(sign * v.yaw().to_degrees());
                    }
                    let lean = sign * v.lean()[0].to_degrees();
                    let turn = sign * v.yaw().to_degrees();
                    assert!(
                        worst > -2. && lean > 0. && turn > 0. && sign * v.position[0] > 0.,
                        "material {material}, {speed} m/s, gas {throttle}, {steer}, {hz} Hz: {worst}° then {turn}°, lean {lean}°"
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
                    skid < v.build.rider.unwrap().spins[0] && v.yaw() > 0.,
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
            assert!(steer * v.lean()[0] > 0. && !v.fallen);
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
    }
    impl Ground for Soil {
        fn sample(&self, x: f64, z: f64) -> Surface {
            self.floor.sample(x, z)
        }
        fn apply(&mut self, contact: Contact) {
            self.floor.apply(contact);
        }
        fn apply_shape(&mut self, c: Contact, shape: &Underside) {
            assert!(c.wheel.is_none() && c.normal_load > 0.);
            assert_eq!(shape.at(c.length * 0.5, 0.).unwrap().away, 0.);
            assert_eq!(shape.at(0., c.width * 0.5).unwrap().away, 0.);
            self.feet += 1;
            self.apply(c);
        }
    }
    impl Road for Soil {}
    for hz in [30, 60, 144] {
        let mut plain = Plain::default();
        let mut soft = Soil::default();
        let mut a = rolling(0., &plain);
        let mut b = rolling(0., &plain);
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
