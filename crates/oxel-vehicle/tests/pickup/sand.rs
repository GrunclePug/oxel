use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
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
