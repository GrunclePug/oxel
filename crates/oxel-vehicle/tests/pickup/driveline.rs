use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
use oxel_vehicle::rigid::{RADIUS, STATIC_TRAVEL};
use oxel_vehicle::{Controls, Road, Vehicle};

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
