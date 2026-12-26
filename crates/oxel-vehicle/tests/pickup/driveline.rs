use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
use oxel_vehicle::rigid::{MAX_STEP, RADIUS, STATIC_TRAVEL};
use oxel_vehicle::{Controls, Road, Vehicle, Wheel};

#[derive(Default)]
struct Bed {
    slope: f64,
    material: u32,
    work: f64,
    gripping: Option<usize>,
}
impl Ground for Bed {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let idx = usize::from(x >= 0.) + 2 * usize::from(z < 0.);
        Surface {
            height: self.slope * z,
            normal: unit_or([0., 1., -self.slope], Y),
            material: if self.gripping.is_some_and(|i| i != idx) {
                3
            } else {
                self.material
            },
            soil_depth: 0.48,
            ..Surface::default()
        }
    }
    fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
        let sinkage = pressure / 2.5e6;
        let sand = Strength {
            shear_pa: 1040. + 0.5317 * pressure,
            shear_length: 0.55 * sinkage,
            sinkage,
            rolling: 0.,
        };
        self.gripping
            .map(|_| Strength::default())
            .or((self.material == 2).then_some(sand))
    }
    fn apply(&mut self, c: Contact) {
        self.work += c.work;
    }
}
impl Road for Bed {}

#[test]
fn four_brakes_hold_a_grade_without_dragging_or_heating_the_ground() {
    // The sand itself gives way at a grade of 0.53.
    for (mat, steep) in [(0, 0.5), (2, 0.4)] {
        for slope in [0.30_f64, -0.10, steep] {
            let mut g = Bed {
                slope,
                material: mat,
                ..Bed::default()
            };
            let angle = slope.atan();
            let mut truck = Vehicle {
                orientation: turn(X, -angle),
                position: [0., (STATIC_TRAVEL + RADIUS - 0.019) / angle.cos(), 0.],
                ..Vehicle::default()
            };
            let c = Controls {
                brake: true,
                ..Controls::default()
            };
            // Near the grade at which the sand gives way the suspension takes long to
            // come to rest, and the tyres slip by hundredths of a millimetre.
            for _ in 0..600 {
                truck.step(1. / 60., c, &mut g);
            }
            let start = truck.position;
            g.work = 0.;
            for _ in 0..120 {
                truck.step(1. / 60., c, &mut g);
            }
            let drift = norm(sub(start, truck.position));
            assert!(
                drift < 1e-4 && g.work < 0.6,
                "{mat} slope {slope}, displacement {drift} m, work {} J",
                g.work
            );
        }
    }
}

#[test]
fn total_brake_impulse_stays_inside_each_rotors_single_time_budget() {
    for rate in [0., 25., 38., 50., 70.] {
        for clay in [0., 20.] {
            let mut v = Vehicle {
                position: [0., 100., 0.],
                angular_velocity: [0., rate, rate],
                ..Vehicle::default()
            };
            for w in &mut v.wheels {
                w.travel = 0.3875;
                w.coating_kg = clay;
            }
            v.step(
                MAX_STEP,
                Controls {
                    four_wheel_drive: false,
                    brake: true,
                    ..Controls::default()
                },
                &mut Bed::default(),
            );
            for w in &v.wheels {
                let torque = w.inertia() * w.omega / MAX_STEP;
                assert!(
                    torque.abs() <= 2300. + 1e-6,
                    "omega {rate}, coating {clay} kg, torque {torque} N m"
                );
            }
        }
    }
}

#[test]
fn one_loaded_contact_stops_all_four_locked_rotors_in_one_step() {
    for idx in 0..4 {
        let mut g = Bed {
            gripping: Some(idx),
            ..Bed::default()
        };
        let mut v = Vehicle::spawn(0., 0., 0., &g);
        for w in &mut v.wheels {
            w.omega = 0.4;
        }
        v.step(
            MAX_STEP,
            Controls {
                diff_lock: true,
                ..Controls::default()
            },
            &mut g,
        );
        let w = v.wheels[idx];
        let omega = inverse(v.orientation, v.angular_velocity);
        let shaft = |w: &Wheel| w.omega - dot(w.local_axle(), omega);
        let shafts: Vec<_> = v.wheels.iter().map(shaft).collect();
        assert!(
            shafts.iter().all(|x| (x - shafts[0]).abs() < 1e-6),
            "{idx}: {shafts:?}"
        );
        let residual = w.velocity[2] - w.omega * (RADIUS - w.deflection);
        assert!(residual.abs() < 0.0002, "wheel {idx}, slip {residual} m/s");
    }
}

#[test]
fn full_braking_still_steers_and_dives() {
    struct Street;
    impl Ground for Street {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
    }
    impl Road for Street {}
    let mut v = Vehicle::spawn(0., 0., 0., &Street);
    for _ in 0..240 {
        v.step(
            1. / 60.,
            Controls {
                throttle: 1.,
                ..Controls::default()
            },
            &mut Street,
        );
    }
    let (z, speed) = (v.position[2], v.velocity[2]);
    let mut dive: f64 = 0.;
    while v.velocity[2] > 0.1 {
        let c = Controls {
            brake: true,
            steer: 0.4,
            ..Controls::default()
        };
        v.step(1. / 60., c, &mut Street);
        dive = dive.max(v.wheels[2].travel - v.wheels[0].travel);
        assert!(v.position[2] - z < 60., "does not stop");
    }
    assert!(speed > 20. && v.position[2] - z < speed * speed / (2. * 7.5));
    assert!(v.position[0] > 3., "moved only {} m aside", v.position[0]);
    assert!((0.12..0.3).contains(&dive), "nose dives by {dive} m");
}

#[test]
fn a_wheel_on_ice_does_not_hold_the_other_one_back() {
    struct Verge;
    impl Ground for Verge {
        fn sample(&self, x: f64, _: f64) -> Surface {
            let ice = if x < 0. { 0.02 } else { 0. };
            Surface {
                snow_depth: ice,
                snow_density: 917.,
                ..Surface::default()
            }
        }
    }
    impl Road for Verge {}
    // An open axle gives both wheels the torque that the ice can take,
    // which is good for 2.4 m/s after three seconds.
    let mut v = Vehicle::spawn(0., 0., 0., &Verge);
    let c = Controls {
        throttle: 0.5,
        four_wheel_drive: false,
        ..Controls::default()
    };
    for _ in 0..180 {
        v.step(1. / 60., c, &mut Verge);
    }
    assert!(v.velocity[2] > 4., "reached {} m/s", v.velocity[2]);
}
