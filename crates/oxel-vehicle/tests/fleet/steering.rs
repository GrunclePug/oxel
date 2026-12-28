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
        for speed in [
            0., 0.8, 1.5, 2., 2.4, 3., 4., 5., 6., 7., 10., 15., 18., 24., 30., 35.,
        ] {
            for steer in [-1_f64, -0.3, 0.3, 1.] {
                for hz in [30, 60, 144] {
                    let mut road = Plain {
                        material,
                        ..Plain::default()
                    };
                    let mut v = rolling(speed, &road);
                    let throttle = if speed == 0. {
                        0.65
                    } else if material == 0 {
                        0.04
                    } else {
                        0.28
                    };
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
                        worst = worst.min(steer * v.yaw().to_degrees());
                    }
                    let lean = steer * v.lean()[0].to_degrees();
                    let turn = steer * v.yaw().to_degrees();
                    assert!(
                        worst > -2. && lean > 0. && turn > 0. && steer * v.position[0] > 0.,
                        "material {material}, {speed} m/s, {steer}, {hz} Hz: {worst}° then {turn}°, lean {lean}°"
                    );
                }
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
