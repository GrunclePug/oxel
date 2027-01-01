use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
use oxel_vehicle::rigid::{RADIUS, SPIN_INERTIA, STATIC_TRAVEL, bed::Bed};
use oxel_vehicle::{Controls, Road, Vehicle};

#[derive(Default)]
struct Plane {
    slope: f64,
    shear: bool,
    contacts: Vec<Contact>,
}
impl Ground for Plane {
    fn sample(&self, _: f64, z: f64) -> Surface {
        Surface {
            height: self.slope * z,
            normal: unit_or([0., 1., -self.slope], Y),
            material: 3,
            soil_depth: 0.48,
            ..Default::default()
        }
    }
    fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
        Some(if self.shear {
            Strength {
                shear_pa: 5000. + 0.35 * pressure,
                shear_length: 0.03,
                rolling: 0.08,
                sinkage: pressure / 800000.,
            }
        } else {
            Strength::default()
        })
    }
    fn apply(&mut self, c: Contact) {
        self.contacts.push(c);
    }
}
impl Road for Plane {
    /// As in mud with its pores full, where no bed under a wheel has been measured.
    fn bed(&self, _: f64, _: f64, _: f64) -> Option<Bed> {
        None
    }
}

#[test]
fn deformation_on_a_frictionless_slope_cannot_spin_an_axle() {
    let mut previous: Option<f64> = None;
    for omega in [-50., 0., 50.] {
        let mut g = Plane {
            slope: 0.5,
            ..Default::default()
        };
        let mut v = Vehicle {
            orientation: turn(X, -g.slope.atan()),
            ..Default::default()
        };
        v.position[1] = (STATIC_TRAVEL + RADIUS - 0.02) / g.sample(0., 0.).normal[1];
        // Vary only the disconnected front axle. Rear engine drag would change pitch. Its
        // bearings would slow it down.
        for w in &mut v.wheels[..2] {
            w.omega = omega;
            w.mount.drags = 0.;
        }
        v.step(
            1. / 240.,
            Controls {
                four_wheel_drive: false,
                ..Default::default()
            },
            &mut g,
        );
        let w = &v.wheels[0];
        assert!(
            (w.omega - omega).abs() < 1e-10 && w.torque.abs() < 1e-7,
            "{w:?}"
        );
        if let Some(p) = previous {
            assert!((w.normal_load - p).abs() < 1e-4);
        }
        previous = Some(w.normal_load);
    }
}

#[test]
fn first_contact_pressure_matches_the_solved_wheel_load() {
    let mut g = Plane {
        shear: true,
        ..Default::default()
    };
    let mut v = Vehicle::default();
    // The incoming half-step moves up 0.10417 mm before contact.
    v.position[1] = STATIC_TRAVEL + RADIUS - 0.000105;
    v.velocity = [0., 0.05, 3.];
    v.step(
        1. / 240.,
        Controls {
            brake: true,
            ..Default::default()
        },
        &mut g,
    );
    assert_eq!(g.contacts.len(), 4);
    for c in g.contacts {
        let deflection = c.normal_load / 210000.;
        let chord = 2. * (deflection * (2. * RADIUS - deflection)).sqrt();
        assert!((c.length - chord).abs() < 1e-5, "{c:?}");
        assert!((c.pressure - c.normal_load / (chord * c.width)).abs() < 1.);
        let ratio = c.impulse[2].abs() / c.impulse[1].abs();
        assert!(ratio <= 0.35 + 5000. / c.pressure + 0.08 + 0.012 + 1e-5);
    }
}

#[test]
fn reported_horizontal_work_includes_wheel_arrest() {
    #[derive(Default)]
    struct SurfaceWork {
        material: u32,
        work: f64,
    }
    impl Ground for SurfaceWork {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                material: self.material,
                soil_depth: 0.48,
                ..Default::default()
            }
        }
        fn apply(&mut self, c: Contact) {
            self.work += c.work;
        }
    }
    impl Road for SurfaceWork {}
    for material in [0, 2] {
        let mut g = SurfaceWork { material, work: 0. };
        let mut v = Vehicle {
            ..Default::default()
        };
        v.velocity[2] = 0.002;
        // Equal and opposite wheel speeds remove engine drag on the carrier.
        for (i, w) in v.wheels.iter_mut().enumerate() {
            w.omega = if i % 2 == 0 { 0.8 } else { -0.8 };
        }
        let energy = |v: &Vehicle| {
            0.5 * v.mass() * v.velocity[2].powi(2)
                + v.wheels
                    .iter()
                    .map(|w| 0.5 * SPIN_INERTIA * w.omega.powi(2))
                    .sum::<f64>()
        };
        let before = energy(&v);
        v.step(1. / 240., Controls::default(), &mut g);
        let lost = before - energy(&v);
        assert!(
            lost > 1. && g.work > 0.95 * lost && g.work < 1.05 * lost,
            "{material} {} vs {lost}",
            g.work
        );
    }
}

struct Edge {
    lateral: bool,
}
impl Ground for Edge {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let top = if self.lateral { x >= 0. } else { z <= 0. };
        Surface {
            height: if top { 0.30 } else { 0. },
            ..Default::default()
        }
    }
}
impl Road for Edge {}

#[test]
fn hard_edge_follows_the_complete_tread_arc() {
    for distance in [
        0.003, 0.05, 0.13, 0.135, 0.254, 0.258, 0.37, 0.38, 0.401, 0.414,
    ] {
        let expected = (0.30 + (RADIUS * RADIUS - distance * distance).sqrt()).max(RADIUS);
        let mut g = Edge { lateral: false };
        for delta in [-0.0007, 0.0007] {
            let mut v = Vehicle {
                position: [0., expected + delta + STATIC_TRAVEL, distance - 1.32],
                ..Default::default()
            };
            v.step(1e-6, Controls::default(), &mut g);
            assert_eq!(
                v.wheels[0].grounded,
                delta < 0.,
                "{distance} {delta} {:?}",
                v.wheels[0]
            );
        }
    }
}

#[test]
fn a_sideways_curb_catches_the_leading_shoulder() {
    for offset in [-0.145, -0.12, -0.08] {
        let mut v = Vehicle {
            position: [offset - 0.84, STATIC_TRAVEL + RADIUS + 0.18, 0.],
            velocity: [2., 0., 0.],
            ..Default::default()
        };
        let mut g = Edge { lateral: true };
        v.step(1. / 240., Controls::default(), &mut g);
        let w = &v.wheels[1];
        assert!(w.grounded && w.normal[0] < 0., "{w:?}");
        // At the third offset the top corner is almost under the flat
        // rim. Check the edge witness and the measured support gradient,
        // which is much shallower there than it is at the shoulder.
        assert!(w.point[0].abs() < 2e-6 && (w.point[1] - 0.30).abs() < 2e-6);
        let hub_x = offset + 1. / 240.;
        let hub_y = RADIUS + 0.18;
        let relative = [-hub_x, 0.30 - hub_y, 0.];
        let strain = |t: f64| {
            let arm = relative[0] * t - relative[1];
            let tread = 0.420_f64.hypot(0.007 * t) + 0.020_f64.hypot(0.163 * t);
            let alloy = 0.2649_f64.hypot(0.0013 * t) + 0.0006383083_f64.hypot(0.1459212897 * t);
            (tread - arm) / (tread - alloy)
        };
        let tangent = -w.normal[0] / w.normal[1];
        // Independently check that no supporting plane requires
        // less compression than the witness selected by the solver.
        let minimum = (0..=10000)
            .map(|k| strain(0.001 * k as f64))
            .fold(f64::INFINITY, f64::min);
        assert!(
            strain(tangent) <= minimum + 0.001,
            "{:?} {}",
            w.normal,
            minimum
        );
    }
}

#[test]
fn near_horizontal_axle_disc_has_no_witness_jump() {
    let point = |eps| {
        let mut v = Vehicle {
            orientation: turn(Z, std::f64::consts::FRAC_PI_2 + eps),
            position: [0., 1., 0.],
            ..Default::default()
        };
        v.step(1e-6, Controls::default(), &mut Plane::default());
        assert!(v.wheels[0].grounded);
        v.wheels[0].point
    };
    assert!(norm(sub(point(-1e-9), point(1e-9))) < 1e-5);
}
