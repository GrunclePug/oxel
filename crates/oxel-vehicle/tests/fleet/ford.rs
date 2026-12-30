use super::*;

/// A crest that passes just one side of a car. No buoyancy or drag here:
/// only the water at the inlet can stop the engine.
struct Pool {
    level: f64,
    over: Option<[f64; 2]>,
}
impl Ground for Pool {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let here = self.over.is_none_or(|[a, b]| (x - a).hypot(z - b) < 0.12);
        Surface {
            water_depth: if here { self.level } else { 0. },
            ..Surface::default()
        }
    }
}
impl Road for Pool {}

#[test]
fn the_pickup_breathes_behind_the_headlamp_and_a_splash_drains() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut pool = Pool {
            level: 0.,
            over: None,
        };
        let mut car = Vehicle::spawn(0., 0., 0., &pool);
        let mut drive = |water, steps| {
            pool.level = water;
            for _ in 0..steps {
                car.step(dt, brake(), &mut pool);
                assert!(
                    !car.power.drowned() && car.power.drive.motor.fires,
                    "{water} m, {hz} Hz"
                );
            }
        };
        drive(0.7, 2 * hz);
        // Water at the bottom of the lamp, then a 33 ms slap over the inlet.
        drive(0.84, hz);
        drive(1.06, hz / 30);
        drive(0.7, hz);
    }
}

#[test]
fn the_local_waterline_floods_the_inlet_then_the_starter_recovers() {
    let mut times = vec![];
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut pool = Pool {
            level: 1.2,
            over: Some([0., 0.]),
        };
        let mut car = Vehicle::spawn(3., 1., 0.8, &pool);
        let inlet = |car: &Vehicle| {
            let [x, _, z] = add(car.position, rotate(car.orientation, car.build.body.intake));
            [x, z]
        };
        let [x, z] = inlet(&car);
        pool.over = Some([x - 0.3, z]);
        for _ in 0..hz {
            car.step(dt, brake(), &mut pool);
        }
        assert!(!car.power.drowned());
        pool.over = Some(inlet(&car));
        let at = (1..hz)
            .find(|_| {
                car.step(dt, brake(), &mut pool);
                car.power.drowned()
            })
            .expect("the inlet stayed under");
        let time = f64::from(at) * dt;
        assert!((0.05..0.5).contains(&time), "stopped after {time} s");
        times.push(time);
        for _ in 0..3 * hz {
            car.step(dt, brake(), &mut pool);
            assert!(car.power.drowned() && !car.power.drive.motor.fires);
        }
        assert!(!car.power.draining());
        pool.level = 0.;
        for _ in 0..hz {
            car.step(dt, brake(), &mut pool);
            assert!(car.power.draining());
        }
        // Another wave interrupts the drain without an attempted restart.
        pool.level = 1.2;
        car.step(dt, brake(), &mut pool);
        assert!(car.power.drowned() && !car.power.draining());
        pool.level = 0.;
        for _ in 0..2 * hz {
            car.step(dt, brake(), &mut pool);
        }
        assert!(!car.power.drowned() && car.power.drive.motor.fires);
    }
    assert!(
        times.iter().all(|t| (t - times[0]).abs() < 1. / 30.),
        "{times:?}"
    );
}

#[test]
fn road_automatics_shift_earlier_for_keys_but_honour_a_full_trigger() {
    for build in [fleet::pickup(), fleet::sedan(), fleet::sixwheeler()] {
        let first = |keys, help| {
            let mut g = Plain::default();
            let mut v = stands(&build, &g);
            for _ in 0..6 * 60 {
                v.step(
                    TICK,
                    Controls {
                        throttle: 1.,
                        keys,
                        help,
                        ..Default::default()
                    },
                    &mut g,
                );
                assert!(v.power.drive.motor.fires, "{}", build.name);
                if v.power.drive.gear == 2 {
                    return v.power.drive.crank;
                }
            }
            panic!("{} did not shift", build.name)
        };
        use oxel_vehicle::DrivingHelp::{Full, Some};
        let (keys, trigger) = (first(true, Full), first(false, Full));
        assert!(
            keys < 0.9 * trigger && trigger <= 1.05 * build.engine.limit,
            "{}: {keys}, {trigger}",
            build.name
        );
        // Only full assistance interprets a digital pedal as a request
        // to accelerate gently through the lower gears.
        assert_eq!(first(true, Some), first(false, Some), "{}", build.name);
    }
}
