//! The drag of the bed already includes the pressure on the leading face of the
//! rut. The same force must not be charged a second time by a normal on that
//! face. Ordinary grades are physical.
use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
use oxel_vehicle::fleet::pickup::TYRE;
use oxel_vehicle::rigid::{
    CORNER_WEIGHT, HALF_WHEELBASE, PLATE_PRESSURES, RADIUS, TYRE_STIFFNESS, WIDTH,
    bed::{Bed, Track},
};
use oxel_vehicle::{Controls, Road, Rolling, Tread, Vehicle};

struct Plane {
    grade: f64,
    rut: f64,
    c: Option<Contact>,
    /// Speed of its tread, m/s.
    tread: f64,
}
impl Ground for Plane {
    fn sample(&self, _: f64, z: f64) -> Surface {
        Surface {
            height: self.grade * z,
            normal: unit_or([0., 1., -self.grade], Y),
            material: 2,
            soil_depth: 0.5,
            ..Surface::default()
        }
    }
    fn rut(&self, _: f64, z: f64) -> f64 {
        // None right under an axle, so that no wheel stands in a hole of its own.
        -self.rut * (z - HALF_WHEELBASE.copysign(z))
    }
    fn apply(&mut self, c: Contact) {
        if c.wheel == Some(2) {
            self.c = Some(c);
        }
    }
}
impl Road for Plane {
    fn roll(&mut self, c: Contact, r: Rolling, _: Option<&Tread>) {
        self.apply(c);
        if self.c == Some(c) {
            self.tread = r.tread_speed;
        }
    }
    /// Dry sand. How deep the rut is changes the drag as well, which is not the
    /// subject here.
    fn bed(&self, _: f64, _: f64, _: f64) -> Option<Bed> {
        let plates = PLATE_PRESSURES.map(|pressure| {
            let sinkage = (pressure / 2.2e6).powf(1. / 1.1);
            Strength {
                shear_pa: 1040. + 0.5317 * pressure,
                shear_length: 0.55 * sinkage,
                sinkage,
                rolling: 0.,
            }
        });
        Bed::from_plates(PLATE_PRESSURES, plates)
    }
}

/// What wheel 2 gives, its torque and the speed of its tread.
fn guided(grade: f64, rut: f64, s: f64, d: f64) -> (Contact, [f64; 2]) {
    let mut g = Plane {
        grade,
        rut,
        c: None,
        tread: 0.,
    };
    let mut v = Vehicle::default();
    let base = v.position[1];
    v.orientation = turn(X, -grade.atan());
    v.position = scale(v.up(), base);
    v.velocity = scale(v.forward(), d * 1.76 * (1. - s.max(0.)));
    for w in &mut v.wheels {
        w.omega = d * 1.76 * (1. + s.min(0.)) / (RADIUS - CORNER_WEIGHT / TYRE_STIFFNESS);
    }
    v.step(1e-8, Controls::default(), &mut g);
    (
        g.c.expect("wheel 2 is on the ground"),
        [v.wheels[2].torque, g.tread],
    )
}
#[test]
fn pressure_front_is_charged_once_but_external_grade_is_unchanged() {
    for d in [-1., 1.] {
        for s in [-0.3, 0., 0.3, 0.5] {
            let rise = d * 0.095;
            let (plain, _) = guided(rise, 0., s, d);
            let (rut, _) = guided(rise, rise, s, d);
            let bed = Plane {
                grade: 0.,
                rut: 0.,
                c: None,
                tread: 0.,
            }
            .bed(0., 0., WIDTH)
            .unwrap();
            let footing = Track::new(bed, plain.hub_speed, &TYRE).footing(plain.normal_load, s);
            // A tyre alone loses 0.01 of its load.
            let drag = footing.resistance(0., s > 0.);
            let expected = d * (footing.grip.copysign(s) - drag - 0.01);
            let ratio = |c: Contact| c.impulse[2] / c.impulse[1];
            assert!((ratio(plain) - (expected - rise) / (1. + rise * expected)).abs() < 1e-4);
            // The slope of the rut pays its part of the drag. It still turns the
            // rest of the forces with the tyre.
            let turned = expected / (1. + rise * expected + rise * rise);
            assert!(
                (ratio(rut) - turned).abs() < 1e-4,
                "direction={d} slip={s} {}/{turned}",
                ratio(rut)
            );
            assert!(rut.work >= 0.);
        }
    }
}
#[test]
fn no_crossing_from_pressure_loss_to_propulsion() {
    for slope in [0.05, 0.2, 0.4, 0.65] {
        for s in [-1., -0.7, -0.4, -0.1, 0., 0.3, 0.5, 0.7, 0.9, 1.] {
            let (c, [moment, tread]) = guided(slope, slope, s, 1.);
            let f = -dot(c.impulse, c.forward) / c.dt;
            let arm = RADIUS - CORNER_WEIGHT / TYRE_STIFFNESS;

            assert!(f.is_finite() && c.work.is_finite());
            assert!(
                f * c.hub_speed - moment * tread / arm < 1e-2,
                "s={s}, slope={slope}"
            );
        }
    }
}

#[test]
fn a_rut_gradient_without_an_opposing_normal_cannot_propel_the_truck() {
    for d in [-1., 1.] {
        for slip in [-0.3, 0., 0.3, 0.7] {
            let reference = guided(0., 0., slip, d);
            for grade in [0.05, 0.12, 0.30, 0.6] {
                let (lip, tau) = guided(0., d * grade, slip, d);
                assert_eq!((lip.impulse, tau), (reference.0.impulse, reference.1));
            }
        }
    }
}

#[test]
fn compensation_never_exceeds_the_resolved_normal_on_either_side_of_a_lip() {
    for d in [-1., 1.] {
        for slip in [-0.3, 0., 0.3, 0.7] {
            for slope in [0.02, 0.07, 0.11] {
                // A taller adjacent cell spans the pressure footprint. At the
                // wheel, however, the normal has only turned through atan(slope).
                let matched = guided(d * slope, d * slope, slip, d);
                let bigger = guided(d * slope, d * 0.4, slip, d);
                assert!((matched.0.impulse[2] - bigger.0.impulse[2]).abs() < 1e-12);
                assert!((matched.1[0] - bigger.1[0]).abs() < 1e-6);
                let other = guided(-d * slope, d * 0.4, slip, d);
                let grade_only = guided(-d * slope, 0., slip, d);
                assert_eq!(other.0.impulse, grade_only.0.impulse);
            }
        }
    }
}
