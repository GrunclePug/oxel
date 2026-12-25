//! What each kind of ground does to a driven, braked or rolling wheel.
use terrain_systems::ground::{Ground, Surface};
use terrain_systems::math::*;
use terrain_vehicle::rigid::{spring_energy, GRAVITY, INERTIA, SPRUNG_MASS, TYRE_STIFFNESS, WIDTH};
use terrain_vehicle::{Controls, Road, TyreKind, Vehicle};

const DT: f64 = 1. / 60.;

struct Bed(Surface);
impl Ground for Bed {
    fn sample(&self, _: f64, _: f64) -> Surface {
        self.0
    }
}
impl Road for Bed {}
/// Ice under the wheels on one side, hard road under the others.
struct Verge;
impl Ground for Verge {
    fn sample(&self, x: f64, _: f64) -> Surface {
        Surface {
            snow_depth: if x < 0. { 0.02 } else { 0. },
            snow_density: 917.,
            ..Surface::default()
        }
    }
}
impl Road for Verge {}

fn rolling(speed: f64, shaft: f64, ground: &impl Road) -> Vehicle {
    let mut v = Vehicle::spawn(0., 0., 0., ground);
    v.velocity[2] = speed;
    for w in &mut v.wheels {
        w.omega = shaft;
    }
    v.sync_wheels();
    v
}

/// Motion, height and coils together, in J.
fn energy(v: &Vehicle) -> f64 {
    let omega = inverse(v.orientation, v.angular_velocity);
    let body = SPRUNG_MASS * dot(v.velocity, v.velocity)
        + (0..3).map(|i| INERTIA[i] * omega[i].powi(2)).sum::<f64>();
    let wheels = v.wheels.iter().map(|w| {
        w.mass() * dot(w.velocity, w.velocity)
            + w.inertia() * w.omega.powi(2)
            + 2. * spring_energy(w.travel)
    });
    0.5 * (body + wheels.sum::<f64>()) + v.mass() * GRAVITY * v.center_of_mass()[1]
}

#[test]
fn rough_ground_never_throws_a_coasting_truck() {
    struct Rocks;
    impl Ground for Rocks {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let cell = |x: f64, z: f64| {
                let n = (x.floor() as i64 * 7 + z.floor() as i64 * 13).rem_euclid(5);
                if z > 8. {
                    0.03 * n as f64
                } else {
                    0.
                }
            };
            let height = |x: f64, z: f64| {
                let (x, z) = (x / 0.14, z / 0.14);
                let (u, v) = (x - x.floor(), z - z.floor());
                let row = |dz: f64| cell(x, z + dz) * (1. - u) + cell(x + 1., z + dz) * u;
                row(0.) * (1. - v) + row(1.) * v
            };
            let slope = |dx: f64, dz: f64| (height(x - dx, z - dz) - height(x + dx, z + dz)) / 2e-4;
            Surface {
                height: height(x, z),
                normal: unit_or([slope(1e-4, 0.), 1., slope(0., 1e-4)], Y),
                ..Surface::default()
            }
        }
    }
    impl Road for Rocks {}
    let mut v = rolling(8., 8. / 0.44, &Rocks);
    let tyres = |v: &Vehicle| {
        let load = v.wheels.iter().flat_map(|w| w.patches).map(|p| p.load);
        0.5 * load.map(|f| f * f / TYRE_STIFFNESS).sum::<f64>()
    };
    let mut least = f64::INFINITY;
    for _ in 0..720 {
        v.step(1. / 240., Controls::default(), &mut Rocks);
        // What the tyres hold may come back, and nothing more.
        least = least.min(energy(&v) + tyres(&v));
        let gain = energy(&v) - least;
        assert!(gain < 10., "gained {gain} J at {} m", v.position[2]);
    }
    assert!(v.position[2] > 9., "never reached the rocks");
}

#[test]
fn pressing_snow_down_takes_its_work_from_the_truck() {
    struct Snow(f64);
    impl Ground for Snow {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                snow_depth: 0.3,
                material: 5,
                ..Surface::default()
            }
        }
    }
    impl Road for Snow {
        fn loading(&self, _: f64, _: f64, _: f64, _: f64) -> f64 {
            self.0
        }
    }
    let lost = |work: f64| {
        let mut v = rolling(5., 5. / 0.44, &Snow(work));
        for _ in 0..60 {
            v.step(DT, Controls::default(), &mut Snow(work));
        }
        (
            energy(&rolling(5., 5. / 0.44, &Snow(work))) - energy(&v),
            v.position[2],
        )
    };
    let ((plain, _), (pressed, path)) = (lost(0.), lost(1000.));
    let work = 4. * 1000. * WIDTH * path;
    assert!(
        ((pressed - plain) / work - 1.).abs() < 0.15,
        "{pressed} J against {plain} J, work {work} J"
    );
}

#[test]
fn road_tyres_stop_best_on_the_road_and_open_lugs_pull_best_in_mud() {
    let road = |tyre| {
        let g = &mut Bed(Surface::default());
        let mut v = rolling(15., 15. / 0.44, g);
        while v.velocity[2] > 0.1 {
            v.step(
                DT,
                Controls {
                    brake: true,
                    tyre,
                    ..Controls::default()
                },
                g,
            );
        }
        v.position[2]
    };
    let mud = |tyre| {
        let g = &mut Bed(Surface {
            material: 4,
            moisture: 1.,
            soil_depth: 0.3,
            ..Surface::default()
        });
        let mut v = rolling(0., 0., g);
        for _ in 0..120 {
            v.step(
                DT,
                Controls {
                    throttle: 1.,
                    tyre,
                    ..Controls::default()
                },
                g,
            );
        }
        v.position[2]
    };
    let [highway, mixed, lugs] = [TyreKind::Highway, TyreKind::AllTerrain, TyreKind::Mud];
    assert!(road(highway) < road(mixed) && road(mixed) < road(lugs));
    assert!(mud(highway) < mud(mixed) && mud(mixed) < mud(lugs));
}

#[test]
fn brakes_also_stop_wheels_that_turn_against_the_travel() {
    let sky = &mut Bed(Surface {
        height: -500.,
        ..Surface::default()
    });
    for way in [1., -1.] {
        let mut v = rolling(5. * way, -30. * way, sky);
        v.position[1] = 50.;
        v.sync_wheels();
        for _ in 0..60 {
            v.step(
                DT,
                Controls {
                    brake: true,
                    ..Controls::default()
                },
                sky,
            );
        }
        for w in &v.wheels {
            assert!(w.omega * way > -0.5, "still turns at {} rad/s", w.omega);
        }
    }
}

#[test]
fn traction_control_brakes_the_spinning_wheel_and_drives_nothing() {
    fn after(throttle: f64, mut ground: impl Road) -> f64 {
        let mut v = Vehicle::spawn(0., 0., 0., &ground);
        let c = Controls {
            throttle,
            four_wheel_drive: false,
            ..Controls::default()
        };
        for _ in 0..180 {
            v.step(DT, c, &mut ground);
        }
        v.velocity[2]
    }
    // Half of the axle torque is all that an open differential can give
    // the good wheel. The one on ice adds what little it can hold.
    let both = after(0.1, Bed(Surface::default()));
    let gentle = after(0.1, Verge);
    assert!(
        (0.3 * both..0.65 * both).contains(&gentle),
        "{gentle} m/s, both {both}"
    );
    let after = |throttle| after(throttle, Verge);
    assert!(after(1.) > after(0.5), "more throttle must not be slower");
}
