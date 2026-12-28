use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
use oxel_vehicle::fleet::pickup::TYRE;
use oxel_vehicle::rigid::{RADIUS, WIDTH, bed::Track};
use oxel_vehicle::{Controls, Road, Rolling, Tread, Vehicle};

#[derive(Default)]
struct Sand {
    last: Option<Contact>,
    impulse: Vec3,
    moment: Vec3,
    wet: f64,
    /// Speed of the tread of wheel 2, m/s.
    tread: f64,
}
impl Ground for Sand {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            material: 2,
            soil_depth: 0.48,
            moisture: self.wet,
            ..Default::default()
        }
    }
    /// Loose dry sand, and nothing where water fills it.
    fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
        let sinkage = (pressure / 2.2e6).powf(1. / 1.1);
        (self.wet == 0.).then_some(Strength {
            shear_pa: 1040. + 0.5317 * pressure,
            shear_length: 0.55 * sinkage,
            sinkage,
            rolling: 0.,
        })
    }
    fn apply(&mut self, c: Contact) {
        self.impulse = add(self.impulse, c.impulse);
        self.moment = add(self.moment, add(c.moment, cross(c.point, c.impulse)));
        if c.wheel == Some(2) {
            self.last = Some(c);
        }
    }
}
impl Road for Sand {
    fn roll(&mut self, c: Contact, r: Rolling, _: Option<&Tread>) {
        self.apply(c);
        if c.wheel == Some(2) {
            self.tread = r.tread_speed;
        }
    }
}

#[test]
fn a_driven_wheel_in_sand_gets_force_torque_and_sinkage_from_its_track() {
    let drive = || {
        let mut g = Sand::default();
        let mut v = Vehicle::spawn(0., 0., 0., &g);
        v.velocity[2] = 1.76 * 0.7;
        for w in &mut v.wheels {
            // Equal spin rates would give different slips.
            w.omega = 1.76
                / (oxel_vehicle::rigid::RADIUS
                    - oxel_vehicle::rigid::CORNER_WEIGHT / oxel_vehicle::rigid::TYRE_STIFFNESS);
        }
        v.step(
            1e-6,
            Controls {
                throttle: 0.2,
                ..Default::default()
            },
            &mut g,
        );
        (v, g.last.unwrap())
    };
    let (v, c) = drive();
    let w = v.wheels[2];
    let bed = Sand::default().bed(0., 0., WIDTH).unwrap();
    let footing = Track::new(bed, 1.76 * 0.7, &TYRE).footing(w.normal_load, 0.3);
    // A tyre alone loses 0.01 of its load.
    let expected = footing.grip - footing.resistance(0., true) - 0.01;
    assert!(
        (w.tractive_force / w.normal_load - expected).abs() < 0.003,
        "{w:?} against {footing:?}"
    );
    // The motor turns against the shear and not against the drag.
    let torque = w.torque / ((RADIUS - w.deflection) * w.normal_load);
    assert!((torque - footing.grip).abs() < 0.003);
    assert!((w.sinkage - footing.sinkage - footing.dragged).abs() < 1e-3);
    assert!((c.target_sinkage.unwrap() - footing.first).abs() < 1e-3);
}

#[test]
fn rolling_drive_and_reverse_preserve_bed_moment_and_work() {
    for sign in [1., -1.] {
        let mut g = Sand::default();
        let mut v = Vehicle::spawn(0., 0., 0.7, &g);
        v.air.gas = 1e30; // It weighs nothing and holds nothing back.
        v.velocity = scale(v.forward(), sign * 2.);
        for w in &mut v.wheels {
            w.omega = sign * 5.;
        }
        v.sync_wheels();
        let (p, l) = v.momenta();
        let mut expected = add(l, cross(v.center_of_mass(), p));
        let h = 1. / 240.;
        for i in 0..480 {
            expected = add(
                expected,
                cross(
                    add(
                        v.center_of_mass(),
                        scale(v.momenta().0, h / (2. * v.mass())),
                    ),
                    scale(DOWN, v.mass() * 9.81 * h),
                ),
            );
            v.step(
                h,
                Controls {
                    throttle: sign * 0.9,
                    steer: 0.14,
                    brake: i > 360,
                    ..Default::default()
                },
                &mut g,
            );
            let (pn, ln) = v.momenta();
            let total = add(add(ln, cross(v.center_of_mass(), pn)), g.moment);
            assert!(
                norm(sub(total, expected)) < 1e-5,
                "{i}: {total:?} vs {expected:?}"
            );
            assert!(
                norm(sub(
                    add(pn, g.impulse),
                    add(p, scale(DOWN, v.mass() * 9.81 * h * (i + 1) as f64))
                )) < 1e-5
            );
            for w in &v.wheels {
                assert!(w.omega.is_finite() && w.omega.abs() < 100.);
            }
        }
        assert!(g.last.unwrap().target_sinkage.is_some());
    }
}

#[test]
fn both_sand_paths_use_the_loaded_contact_speed_and_moment_arm() {
    // The known circumference of a new tyre exceeds its loaded rolling
    // circumference. This difference cannot depend on which solver is active.
    for tilt in [0., 0.35, 0.76, 1.03] {
        for wet in [1., 0.5, 0.] {
            let mut g = Sand {
                wet,
                ..Sand::default()
            };
            let mut v = Vehicle {
                orientation: turn(Z, tilt),
                ..Default::default()
            };
            v.sync_wheels();
            let axis = rotate(v.orientation, X);
            let x = axis[1];
            let r = (1. - x * x).sqrt();
            let support = (0.420 * r).hypot(0.007 * x) + (0.020 * r).hypot(0.163 * x);
            v.position[1] += support - 0.020 - v.wheels[2].position[1];
            v.velocity[2] = 3.;
            for w in &mut v.wheels {
                w.omega = 6.;
            }
            v.sync_wheels();
            let hub = v.wheels[2].position;
            v.step(1e-8, Controls::default(), &mut g);
            let c = g.last.unwrap();
            let arm = sub(v.wheels[2].point, hub);
            let geometric = -dot(c.forward, cross(axis, arm)) * 6.;
            assert!(
                (geometric - g.tread).abs() < 3e-5,
                "{tilt} wet={wet} {geometric} vs {}",
                g.tread
            );
        }
    }
}
