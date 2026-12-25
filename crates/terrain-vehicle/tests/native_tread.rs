use terrain_systems::ground::{Contact, Ground, Immersion, Reaction, Surface};
use terrain_systems::math::{add, cross, norm, scale, sub};
use terrain_vehicle::rigid::{GRAVITY, MAX_STEP, RADIUS, WIDTH};
use terrain_vehicle::{Controls, Road, Rolling, Tread, TyreKind, Vehicle};

#[derive(Default)]
struct Fluid(usize, usize);
impl Ground for Fluid {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -1e4,
            ..Surface::default()
        }
    }
    fn immerse(&mut self, r: Immersion) -> Reaction {
        assert_eq!(r.wheel, (self.0 < 4).then_some(self.0));
        self.0 += 1;
        Reaction::default()
    }
}
impl Road for Fluid {
    fn finish_immersion(&mut self, v: &Vehicle, dt: f64) -> Reaction {
        assert_eq!(self.0, 11);
        assert_eq!(dt, MAX_STEP);
        self.0 = 0;
        self.1 += 1;
        let j = [0.02, -0.08, 0.03];
        Reaction {
            impulse: j,
            moment: add(
                [0.05, -0.01, 0.02],
                cross(sub(v.center_of_mass(), v.position), j),
            ),
        }
    }
}
#[test]
fn final_fluid_impulse_is_once_per_mechanical_step() {
    let mut v = Vehicle::default();
    v.air.gas = 1e30; // It weighs nothing and holds nothing back.
    let mut g = Fluid::default();
    v.step(4. * MAX_STEP, Controls::default(), &mut g);
    assert_eq!((g.0, g.1), (0, 4));
    let (p, l) = v.momenta();
    assert!(
        norm(sub(
            p,
            scale([0.02, -0.08 - GRAVITY * MAX_STEP * 1650., 0.03], 4.)
        )) < 1e-9
    );
    assert!(norm(sub(l, scale([0.05, -0.01, 0.02], 4.))) < 1e-9);
}

#[test]
fn clean_grid_is_wheel_fixed_mirrored_and_quiet() {
    let mut v = Vehicle::default();
    let mut g = Fluid::default();
    for tyre in [
        TyreKind::Highway,
        TyreKind::AllTerrain,
        TyreKind::OffRoad,
        TyreKind::Mud,
        TyreKind::Chains,
    ] {
        v.step(
            MAX_STEP,
            Controls {
                tyre,
                ..Controls::default()
            },
            &mut g,
        );
        let left = v.tread(0);
        let right = v.tread(1);
        assert_eq!((left.around, left.across), (448, 32));
        assert_eq!(left.revision, 0);
        assert_eq!(left.revision, right.revision);
        assert!(std::ptr::eq(left, v.tread(2)));
        assert_eq!(left.cells.len(), left.around * left.across);
        let mut recess = 0.;
        for (a, b) in left.cells.iter().zip(right.cells.iter().rev()) {
            assert_eq!(a, b);
            assert_eq!((a.coverage, a.depth_m, a.film_m), (0., 0., 0.));
            assert!(a.recess_m >= 0. && a.relief_m >= 0.);
            recess += a.recess_m as f64;
        }
        let (h, void) = tyre.tread();
        assert!(
            (recess * Tread::BIN_AREA_M2 / (std::f64::consts::TAU * RADIUS * WIDTH) - h * void)
                .abs()
                < 1e-8
        );
    }
}

fn stencil(c: Contact, wheel: Rolling, cell: f64) -> Vec<f64> {
    let mut sum = [0.; 3];
    let mut samples = Vec::new();
    wheel.footprint(&c, cell, None, |x, z, w, _| {
        assert!(x.abs() <= c.width / 2. && z.abs() <= c.length / 2. && w >= 0.);
        sum[0] += w;
        sum[1] += x * w;
        sum[2] += z * w;
        samples.push(w);
    });
    assert!(norm(sub(sum, [1., 0., 0.])) < 1e-12, "{sum:?}");
    samples
}
#[test]
fn orientation_shifts_the_load_without_changing_the_resultant() {
    let c = Contact {
        wheel: Some(1),
        normal_load: 4050.,
        length: 0.3,
        width: WIDTH,
        ..Contact::default()
    };
    for dx in [0.25, 9. / 64., 0.025, 0.005] {
        let clean = Rolling::default();
        let w = stencil(c, clean, dx);
        let b = stencil(
            c,
            Rolling {
                patch_angle: 0.07,
                ..clean
            },
            dx,
        );
        assert_ne!(w, b);
        let left = stencil(
            Contact {
                wheel: Some(0),
                ..c
            },
            clean,
            dx,
        );
        for (a, b) in w.iter().zip(left.iter().rev()) {
            assert!((a - b).abs() < 1e-10);
        }
        let packed = stencil(
            c,
            Rolling {
                coverage: 1.,
                ..clean
            },
            dx,
        );
        assert_ne!(w, packed);
    }
}

#[test]
fn rescue_preserves_attached_payload_phase() {
    let mut v = Vehicle::default();
    let g = Fluid::default();
    let mut tread = v.tread(0).clone();
    tread.cells[112].mineral_kg[1] = 0.0004;
    tread.revision = 14;
    v.treads[0] = Some(Box::new(tread.clone()));
    let w = &mut v.wheels[0];
    w.spin = -1.25;
    w.omega = 10.;
    w.coating_kg = 0.0004;
    w.cargo.mineral_kg[1] = w.coating_kg;
    v.sync_wheels();
    let rot = v.wheels[0].orientation;
    let mass = v.mass();
    v.rescue(&g);
    assert_eq!(v.wheels[0].spin, -1.25);
    assert_eq!(v.wheels[0].omega, 0.);
    assert_eq!(v.wheels[0].orientation, rot);
    assert_eq!(v.tread(0).revision, 14);
    assert!(v.tread(0) == &tread);
    assert_eq!(v.mass(), mass);
    v.relocate(7., -3., 0.625, &g);
    assert_eq!(v.wheels[0].spin, -1.25);
    assert_eq!(v.mass(), mass);
    assert!(v.tread(0) == &tread);
    use terrain_systems::math::{compose, turn, Y};
    assert_eq!(v.wheels[0].orientation, compose(turn(Y, 0.625), rot));
}

#[test]
fn independent_geometric_area_preserves_local_lug_pressure() {
    let c = Contact {
        wheel: Some(3),
        pressure: 4050. / (WIDTH * 0.27),
        normal_load: 4050.,
        length: 0.27,
        width: WIDTH,
        ..Contact::default()
    };
    let mut pressure = f64::INFINITY;
    let mut peak = 0_f64;
    let mut sum = 0.;
    let mut contact = 0.;
    Rolling::default().footprint(&c, 9. / 64., None, |_, _, w, a| {
        let local = c.normal_load * w / a;
        assert!(a > 0. && local.is_finite() && local >= 0.);
        pressure = pressure.min(local);
        peak = peak.max(local);
        sum += local * a;
        contact += a;
    });
    assert!((sum - 4050.).abs() < 1e-9);
    assert!((contact - c.width * c.length).abs() < 1e-13);
    assert!(peak > c.pressure * 1.1 && pressure < c.pressure * 0.9);
}

#[test]
fn a_filled_arc_only_moves_pressure_when_it_meets_the_ground() {
    let v = Vehicle::default();
    let mut t = v.tread(1).clone();
    let c = Contact {
        wheel: Some(1),
        normal_load: 3300.,
        length: 0.21,
        width: WIDTH,
        ..Contact::default()
    };
    let weights = |patch_angle: f64, grid: Option<&Tread>| {
        let mut data = Vec::new();
        let (mut total, mut mx, mut mz, mut ar) = (0., 0., 0., 0.);
        let wheel = Rolling {
            patch_angle,
            ..Rolling::default()
        };
        wheel.footprint(&c, 9. / 64., grid, |x, z, w, area| {
            total += w;
            mx += w * x;
            mz += w * z;
            ar += area;
            data.push(w);
        });
        assert!((total - 1.).abs() < 1e-13 && mx.abs() < 1e-13 && mz.abs() < 1e-13);
        assert!((ar - c.width * c.length).abs() < 1e-13);
        data
    };
    assert_eq!(weights(0., None), weights(0., Some(&t)));
    for row in 0..t.around {
        if row > 12 && row < t.around - 12 {
            continue;
        }
        for col in 8..24 {
            let cell = &mut t.cells[row * t.across + col];
            cell.depth_m = cell.recess_m;
            cell.mineral_kg[3] = 1280. * Tread::BIN_AREA_M2 * cell.depth_m as f64;
        }
    }
    let on = weights(0., Some(&t));
    let dry = weights(0., None);
    let mid = on.len() / 2;
    assert!(on[mid] > dry[mid] + 0.002, "{} -> {}", dry[mid], on[mid]);
    let back = std::f64::consts::PI;
    assert_eq!(weights(back, Some(&t)), weights(back, None));
    for (a, b) in on.into_iter().zip(weights(std::f64::consts::TAU, Some(&t))) {
        assert!((a - b).abs() < 1e-13)
    }
}
