use oxel_systems::ground::{Contact, Ground, Immersion, Reaction, Surface};
use oxel_systems::math::{add, cross, norm, scale, sub};
use oxel_vehicle::rigid::{GRAVITY, MAX_STEP, WIDTH};
use oxel_vehicle::{Controls, Road, Rolling, Tread, TyreKind, Vehicle};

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
