//! Real donor/receiver interface. No test deposits are written into the wheel.
use terrain_systems::ground::{Ground, Surface};
use terrain_systems::math::*;
use terrain_vehicle::rigid::{MAX_STEP, RADIUS, WIDTH};
use terrain_vehicle::{Cargo, Controls, Road, TyreKind, Vehicle};

const DENSITY: [f64; 4] = [1680., 1590., 1410., 1280.];
struct Bed {
    height: f64,
    wet: f64,
    ice: f64,
    fractions: [f64; 4],
    accept: f64,
    receive: f64,
    taken: [f64; 5],
    deposited: [f64; 5],
    net: Vec3,
    torque: Vec3,
    first: Vec3,
    requests: usize,
}
impl Default for Bed {
    fn default() -> Self {
        Self {
            height: 0.,
            wet: 0.82,
            ice: 0.,
            fractions: [0.05, 0.15, 0.30, 0.50],
            accept: 1.,
            receive: 1.,
            taken: [0.; 5],
            deposited: [0.; 5],
            net: [0.; 3],
            torque: [0.; 3],
            first: [0.; 3],
            requests: 0,
        }
    }
}
impl Ground for Bed {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: self.height,
            soil_depth: if self.fractions == [0.; 4] { 0. } else { 0.4 },
            snow_depth: if self.ice > 0. { 0.2 } else { 0. },
            snow_density: self.ice,
            moisture: self.wet,
            material: if self.ice > 0. {
                5
            } else if self.fractions == [0.; 4] {
                0
            } else {
                4
            },
            ..Surface::default()
        }
    }
}
impl Road for Bed {
    fn mineral_density(&self) -> [f64; 4] {
        DENSITY
    }
    fn mineral_fractions(&self, _: f64, _: f64) -> Option<[f64; 4]> {
        Some(self.fractions)
    }
    fn exchange(&mut self, mut p: Cargo) -> Cargo {
        self.requests += 1;
        let portion = if p.take { self.accept } else { self.receive };
        let ledger = if p.take {
            &mut self.taken
        } else {
            &mut self.deposited
        };
        if p.take {
            p.velocity = [0.; 3];
            p.moisture = self.wet;
            p.snow_density = self.ice;
            p.snow_temperature = -6.;
        }
        for (a, b) in p.mineral_kg.iter_mut().chain([&mut p.snow_kg]).zip(ledger) {
            *a *= portion;
            *b += *a;
        }
        let mass = (p.mineral_kg.iter().sum::<f64>() + p.snow_kg) * if p.take { 1. } else { -1. };
        let j = scale(p.velocity, mass);
        self.net = add(self.net, j);
        self.torque = add(self.torque, cross(p.point, j));
        self.first = add(self.first, scale(p.point, mass));
        p
    }
}
fn roll(speed: f64) -> Vehicle {
    let mut v = Vehicle::default();
    v.velocity[2] = speed;
    for w in &mut v.wheels {
        w.omega = speed / RADIUS;
    }
    v.sync_wheels();
    v
}
fn check(v: &Vehicle, b: &Bed) {
    let mut grid = [0.; 5];
    for (i, w) in v.wheels.iter().enumerate() {
        let mut sum = [0.; 5];
        for t in v.tread(i).cells.iter() {
            for (d, m) in sum
                .iter_mut()
                .zip(t.mineral_kg.into_iter().chain([t.snow_kg]))
            {
                *d += m;
                assert!(m >= 0.);
            }
            assert!((t.film_m - (t.depth_m - t.recess_m).max(0.)).abs() < 2e-8);
            assert!((0.0..=1.0).contains(&t.coverage));
        }
        for ((global, local), m) in grid
            .iter_mut()
            .zip(sum)
            .zip(w.cargo.mineral_kg.into_iter().chain([w.cargo.snow_kg]))
        {
            assert!((local - m).abs() < 1e-9, "{i}: {local} {m}");
            *global += local;
        }
        let mass = sum.iter().sum::<f64>();
        assert!((w.coating_kg - mass).abs() < 1e-9);
        assert!((w.inertia() - 2.4 - mass * RADIUS * RADIUS).abs() < 1e-9);
    }
    for j in 0..5 {
        assert!((b.taken[j] - b.deposited[j] - grid[j]).abs() < 1e-9);
    }
}
#[test]
fn only_real_stock_can_change_a_wheel() {
    for mut b in [
        Bed {
            accept: 0.,
            ..Bed::default()
        },
        Bed {
            wet: 0.,
            ..Bed::default()
        },
        Bed {
            ice: 917.,
            ..Bed::default()
        },
        Bed {
            ice: 550.,
            ..Bed::default()
        },
    ] {
        let mut v = roll(3.);
        for _ in 0..24 {
            v.step(MAX_STEP, Controls::default(), &mut b);
        }
        check(&v, &b);
        assert_eq!(v.tread(0).revision, 0);
        assert_eq!(v.mass(), 1650.);
    }
}
#[test]
fn accepted_minerals_and_snow_stay_with_their_bins_until_shed() {
    for sign in [-1., 1.] {
        let mut b = Bed {
            accept: 0.35,
            ..Bed::default()
        };
        let mut v = roll(sign * 2.5);
        for _ in 0..20 {
            v.step(MAX_STEP, Controls::default(), &mut b);
        }
        assert!(v.wheels[0].coating_kg > 0.001);
        assert!(v.tread(0).revision > 0);
        let kg = v.wheels[0].coating_kg;
        assert!(kg < 0.02 * WIDTH * std::f64::consts::TAU * RADIUS * DENSITY[0]);
        check(&v, &b);
        b.ice = 225.;
        for _ in 0..20 {
            v.step(MAX_STEP, Controls::default(), &mut b);
        }
        assert!(v.wheels[0].cargo.snow_kg > 0.);
        assert!((v.wheels[0].cargo.snow_temperature + 6.).abs() < 1e-11);
        check(&v, &b);
        let snapshot = v.tread(0).clone();
        let mass = v.mass();
        let angle = v.wheels[0].spin;
        v.relocate(12., 6., 0.4, &b);
        v.rescue(&b);
        assert!(v.tread(0) == &snapshot);
        assert_eq!(v.wheels[0].spin, angle);
        assert_eq!(v.mass(), mass);
        b.height = -200.;
        b.receive = 0.;
        for w in &mut v.wheels {
            w.omega = sign * 95.;
        }
        v.step(MAX_STEP, Controls::default(), &mut b);
        assert!(v.tread(0) == &snapshot);
        b.receive = 0.4;
        v.step(MAX_STEP, Controls::default(), &mut b);
        assert!(v.mass() < mass);
        assert!(v.tread(0).revision > snapshot.revision);
        check(&v, &b);
        b.receive = 1.;
        for _ in 0..120 {
            v.step(MAX_STEP, Controls::default(), &mut b);
        }
        check(&v, &b);
        assert!(b.deposited.iter().sum::<f64>() > 0.);
    }
}
#[test]
fn tyre_swap_retains_actual_grains() {
    let mut v = roll(2.);
    let mut b = Bed::default();
    for _ in 0..20 {
        v.step(MAX_STEP, Controls::default(), &mut b);
    }
    let old = v.mass();
    assert!(old > 1650.);
    b.height = -200.;
    b.receive = 0.;
    v.step(
        MAX_STEP,
        Controls {
            tyre: TyreKind::Highway,
            ..Controls::default()
        },
        &mut b,
    );
    assert_eq!(v.mass(), old);
    check(&v, &b);
    assert!(v.tread(0).cells.iter().all(|c| c.recess_m <= 0.004001));
}

#[test]
fn one_rejected_or_broken_bond_cannot_make_a_cloud_of_fractional_parcels() {
    let mut v = roll(2.);
    let mut b = Bed::default();
    for _ in 0..20 {
        v.step(MAX_STEP, Controls::default(), &mut b);
    }
    b.height = -200.;
    b.requests = 0;
    for k in 1..60 {
        for w in &mut v.wheels {
            w.omega = 20. + 2. * k as f64;
        }
        v.step(MAX_STEP, Controls::default(), &mut b);
    }
    assert!(
        b.requests > 0 && b.requests <= 4 * 28,
        "{} requests",
        b.requests
    );
    check(&v, &b);
}

#[test]
fn a_weak_sand_bridge_cannot_lift_an_entire_wet_plug_at_redline() {
    // At omega~60 rad/s even 500 Pa of pull-off strength can only
    // accelerate 0.2 mm of continuous sand film around this wheel.
    let mut b = Bed {
        wet: 0.035,
        fractions: [0.06, 0.89, 0.05, 0.],
        ..Bed::default()
    };
    let mut v = roll(2.);
    for _ in 0..20 {
        for w in &mut v.wheels {
            w.omega = 60.;
        }
        v.step(
            MAX_STEP,
            Controls {
                throttle: 1.,
                ..Controls::default()
            },
            &mut b,
        );
    }
    // generous ceiling for donor mass per swept tread area (kg/m²)
    let lifted = b.taken.iter().sum::<f64>();
    let area = 4. * WIDTH * RADIUS * 60. * MAX_STEP * 20.;
    assert!(lifted / area < 0.4, "{} kg/m² transferred", lifted / area);
    check(&v, &b);
}

#[test]
fn sector_revisions_follow_only_touched_lug_pairs_and_rebinds() {
    let mut v = roll(3.);
    let mut b = Bed::default();
    let mut prev = v.tread(0).clone();
    assert_eq!(prev.sector_revision, [0; 28]);
    for _ in 0..8 {
        v.step(MAX_STEP, Controls::default(), &mut b);
        let next = v.tread(0);
        let bins = next.cells.len() / 28;
        assert_eq!(next.revision, prev.revision + 1);
        for (j, stamp) in next.sector_revision.iter().enumerate() {
            let r = (j * bins)..((j + 1) * bins);
            let changed = prev.cells[r.clone()] != next.cells[r];
            assert_eq!(
                *stamp,
                if changed {
                    next.revision
                } else {
                    prev.sector_revision[j]
                }
            );
        }
        assert!(next.sector_revision.contains(&0));
        prev = next.clone();
    }
    v.rescue(&b);
    assert_eq!(v.tread(0).sector_revision, prev.sector_revision);
    b.height = -500.;
    b.receive = 0.;
    v.step(
        MAX_STEP,
        Controls {
            tyre: TyreKind::Highway,
            ..Controls::default()
        },
        &mut b,
    );
    let swapped = v.tread(0);
    assert_eq!(swapped.revision, prev.revision + 1);
    assert_eq!(swapped.sector_revision, [swapped.revision; 28]);
    let stamp = swapped.revision;
    v.step(
        MAX_STEP,
        Controls {
            tyre: TyreKind::Highway,
            ..Controls::default()
        },
        &mut b,
    );
    assert_eq!(v.tread(0).revision, stamp);
}

#[test]
fn a_submonolayer_cannot_claim_the_pull_of_a_full_contact_patch() {
    // Single sphere on a plane. The upper bound on bridge force for a
    // wetting grain and neutral rubber is pi*gamma*diameter. F/m is
    // independent of the number of grains spread across a tread bin.
    for (k, d, speed) in [(0, 0.0187, 0.5), (1, 0.00085, 16.)] {
        let omega: f64 = speed / RADIUS;
        let demand = RADIUS * omega.powi(2) + 9.81;
        assert!(demand > 6. * 0.072 / (2648.57 * d * d));
        let mut bed = Bed {
            wet: 0.5,
            fractions: [0.; 4],
            ..Bed::default()
        };
        bed.fractions[k] = 1.;
        let mut v = roll(speed);
        v.step(MAX_STEP, Controls::default(), &mut bed);
        assert_eq!(
            bed.taken[k], 0.,
            "lifted {} kg of {d} m grains",
            bed.taken[k]
        );
        check(&v, &bed);
    }
    let mut bed = Bed {
        wet: 0.5,
        fractions: [0., 1., 0., 0.],
        ..Bed::default()
    };
    let mut v = roll(1.);
    v.step(MAX_STEP, Controls::default(), &mut bed);
    assert!(bed.taken[1] > 0.);
    check(&v, &bed);
}
