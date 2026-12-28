use oxel_systems::ground::{Contact, Ground, Immersion, Reaction, Surface};
use oxel_systems::math::{add, cross, norm, scale, sub};
use oxel_vehicle::rigid::{GRAVITY, MAX_STEP, RADIUS, WIDTH};
use oxel_vehicle::{CoatLoad, Controls, Road, Rolling, Tread, TyreKind, Vehicle};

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
        assert!(std::ptr::eq(left, v.tread(2)));
        assert_eq!(left.cells.len(), left.around * left.across);
        let mut recess = 0.;
        for (i, a) in left.cells.iter().enumerate() {
            let j = if tyre == TyreKind::Mud {
                // The arrow of a directional tyre points the same way on either side.
                i / left.across * left.across + left.across - i % left.across - 1
            } else {
                left.cells.len() - 1 - i
            };
            assert_eq!(*a, right.cells[j]);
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
    v.wears(0, CoatLoad::mass(0.0004), 0.35);
    let w = &mut v.wheels[0];
    w.spin = -1.25;
    w.omega = 10.;
    v.sync_wheels();
    let rot = v.wheels[0].orientation;
    let mass = v.mass();
    v.rescue(&g);
    assert_eq!(v.wheels[0].spin, -1.25);
    assert_eq!(v.wheels[0].omega, 0.);
    assert_eq!(v.wheels[0].orientation, rot);
    assert_eq!(v.wheels[0].coverage, 0.35);
    assert_eq!(v.mass(), mass);
    v.relocate(7., -3., 0.625, &g);
    assert_eq!(v.wheels[0].spin, -1.25);
    assert_eq!(v.wheels[0].coverage, 0.35);
    assert_eq!(v.mass(), mass);
    use oxel_systems::math::{Y, compose, turn};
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
fn groove_coverage_evens_out_footprint_pressure() {
    let v = Vehicle::default();
    let t = v.tread(1);
    let c = Contact {
        wheel: Some(1),
        normal_load: 3300.,
        length: 0.21,
        width: WIDTH,
        ..Contact::default()
    };
    let weights = |patch_angle: f64, coverage: f64, grid: Option<&Tread>| {
        let mut data = Vec::new();
        let (mut total, mut mx, mut mz, mut ar) = (0., 0., 0., 0.);
        let wheel = Rolling {
            patch_angle,
            coverage,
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
    assert_eq!(weights(0., 0., None), weights(0., 0., Some(t)));
    let clean = weights(0., 0., Some(t));
    let filled = weights(0., 1., Some(t));
    let spread = |w: &[f64]| {
        let lo = w.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = w.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        hi - lo
    };
    assert!(spread(&filled) < spread(&clean) * 0.1);
    for (a, b) in clean
        .into_iter()
        .zip(weights(std::f64::consts::TAU, 0., Some(t)))
    {
        assert!((a - b).abs() < 1e-13);
    }
}

/// Changing the depth or the cut plane of one relief never changes the
/// order of its highs and lows. A different mould has some different cuts.
fn different_blocks(a: &Tread, b: &Tread) -> bool {
    let opposed = (0..a.cells.len()).filter(|&i| {
        let j = (i + 7 * a.across + 5) % a.cells.len();
        let step = |t: &Tread| t.cells[i].recess_m - t.cells[j].recess_m;
        step(a) * step(b) < -1e-7
    });
    opposed.count() > a.cells.len() / 50
}

#[test]
fn each_tyre_option_has_its_own_cuts() {
    use TyreKind::*;
    use oxel_vehicle::fleet;
    for mut v in [
        Vehicle::default(),
        Vehicle::new(fleet::motorcycle()),
        Vehicle::new(fleet::buggy()),
        Vehicle::new(fleet::sixwheeler()),
        Vehicle::new(fleet::rally()),
        Vehicle::new(fleet::sedan()),
    ] {
        for wheel in [0, v.wheels.len() - 1] {
            let mut tyres = vec![];
            for kind in [Highway, AllTerrain, OffRoad, Mud, Chains] {
                v.tyre = kind;
                for (other, map) in &tyres {
                    assert!(
                        different_blocks(v.tread(wheel), map),
                        "{} wheel {wheel}, {kind:?} and {other:?}",
                        v.build.name
                    );
                }
                tyres.push((kind, v.tread(wheel).clone()));
            }
        }
    }
}

#[test]
fn the_fleet_prints_its_own_rubber_with_the_mounted_direction() {
    use oxel_vehicle::fleet;
    let pickup = Vehicle {
        tyre: TyreKind::AllTerrain,
        ..Vehicle::default()
    };
    for build in [
        fleet::motorcycle(),
        fleet::sixwheeler(),
        fleet::buggy(),
        fleet::rally(),
        fleet::sedan(),
    ] {
        let mut v = Vehicle::new(build.clone());
        v.tyre = pickup.tyre;
        for (i, w) in v.wheels.iter().enumerate() {
            let tread = v.tread(i);
            assert_eq!(tread.width, w.mount.tyre.width);
            assert!(
                different_blocks(tread, pickup.tread(0)),
                "{} wheel {i}",
                build.name
            );
            if !w.right() {
                continue;
            }
            let other = v.tread(i + 1);
            // The guest assets reflect only X. Turning the ring end for
            // end would reverse the pitch on one side of a directional pair.
            for (a, b) in tread
                .cells
                .chunks_exact(tread.across)
                .zip(other.cells.chunks_exact(other.across))
            {
                assert!(a.iter().eq(b.iter().rev()), "{} wheel {i}", build.name);
            }
        }
    }
}
