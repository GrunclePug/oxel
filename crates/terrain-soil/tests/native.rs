use terrain_soil::native::*;

fn sand(h: f64) -> Layer {
    Layer {
        soil: [0., h, 0., 0.],
        ..Layer::default()
    }
}
fn face() -> Face {
    Face {
        normal: [1., 0.],
        length: 0.125,
        distance: 0.1875,
    }
}

#[test]
fn flux_rest_nonuniform_cells_and_contact_inverse() {
    let (a, b) = (
        sand(0.3),
        sand(0.3 - 28_f64.to_radians().tan() * face().distance),
    );
    let dt = 1. / 120.;
    let f = flux(&a, &b, face(), dt);
    let (mut da, mut db) = (Change::default(), Change::default());
    assert_eq!(f.volume, 0.);
    exchange(&a, &b, f, 1., &mut da, &mut db);
    let mut after = a;
    advance(&mut after, 0.125 * 0.125, dt, da);
    assert_eq!(after, a);
    let s = a.strength(85_000., 0.33);
    assert!(s.sinkage > 0. && s.sinkage < 0.3);
    for &p in &[10., 500., 20e3, 45e3, 65e3, 100e3, 700e3] {
        let mean = a.mean_pressure(p);
        assert!((a.axial_pressure(mean) - p).abs() < 1e-8);
        assert!(mean < p);
    }
}

#[test]
fn wet_pressure_and_continuous_grading() {
    let mut layer = sand(1.);
    let mut last = 0.;
    for i in 0..=50 {
        layer.moisture = i as f64 / 50.;
        let p = layer.mean_pressure(43e3);
        assert!(p >= last && p <= 43e3);
        last = p;
    }
    assert_eq!(last, 43e3);
}

#[test]
fn material_transfer_tracks_translation() {
    let dt = 1. / 60.;
    let v = 2.;
    let a = Layer {
        velocity: [v, 0.],
        ..sand(0.4)
    };
    let mut b = a;
    let f = flux(
        &a,
        &b,
        Face {
            distance: 0.125,
            ..face()
        },
        dt,
    );
    let mut receiver = Change::default();
    let mut donor = Change::default();
    exchange(&a, &b, f, 1., &mut donor, &mut receiver);
    exchange(&a, &b, f, 1., &mut receiver, &mut donor);
    advance(&mut b, 0.125 * 0.125, dt, receiver);
    assert!((b.depth() - 0.4).abs() < 1e-14);
    assert!((b.travel[0] - f.volume / (0.4 * 0.125)).abs() < 1e-12);
    assert_eq!(b.travel[2], 0.);
}

#[test]
fn pressure_transfer_keeps_label_of_the_only_possible_donor() {
    for direction in [-1., 1.] {
        let mut donor = sand(1.);
        let mut empty = Layer::default();
        let (l, r) = if direction > 0. {
            (&donor, &empty)
        } else {
            (&empty, &donor)
        };
        let dt = 1. / 120.;
        let f = flux(l, r, face(), dt);
        let (mut da, mut db) = (Change::default(), Change::default());
        exchange(l, r, f, 1., &mut da, &mut db);
        let (a, b) = if direction > 0. { (da, db) } else { (db, da) };
        advance(&mut donor, 0.125_f64.powi(2), dt, a);
        advance(&mut empty, 0.25_f64.powi(2), dt, b);
        assert!(empty.depth() > 0.);
        assert!(
            (empty.travel[0] - direction * face().distance).abs() < 1e-14,
            "{:?}",
            empty.travel
        );
        assert!((empty.height() - empty.travel[1] - 1.).abs() < 1e-14);
        assert_eq!(donor.travel[0], 0.);
    }
}

#[test]
fn slender_layer_feels_the_bed_gradient() {
    for pitch in [25_f64, 35., 45., 75.] {
        let slope = pitch.to_radians().tan();
        let mut a = Layer {
            bed: 0.25 * slope,
            ..sand(0.05)
        };
        let b = sand(0.05);
        let mut da = Change::default();
        let mut db = Change::default();
        let f = flux(
            &a,
            &b,
            Face {
                normal: [1., 0.],
                length: 0.25,
                distance: 0.25,
            },
            1. / 120.,
        );
        exchange(&a, &b, f, 1., &mut da, &mut db);
        // A single open edge is equally consistent with a flat bench
        // above a lower floor. Only a second secant specifies the plane.
        let mut isolated = a;
        advance(&mut isolated, 0.25 * 0.25, 1. / 120., da);
        assert_eq!(isolated.velocity, [0.; 2], "one-sided drop at {pitch}");
        let uphill = Layer {
            bed: a.bed + slope * 0.25,
            ..a
        };
        let up = flux(&uphill, &a, f.face, 1. / 120.);
        exchange(&uphill, &a, up, 1., &mut Change::default(), &mut da);
        advance(&mut a, 0.25 * 0.25, 1. / 120., da);
        assert_eq!(
            a.velocity[0] > 0.,
            pitch > 33.,
            "angle {pitch}, got {}",
            a.velocity[0]
        );
    }
}

#[test]
fn loaded_thin_film_reaches_bed_at_fixed_pressure() {
    for hz in [60., 120., 600.] {
        let mut a = sand(0.05);
        let mut v = 0.;
        for _ in 0..(hz * 2.) as usize {
            let r = a.press(
                Load {
                    pressure: 85e3,
                    width: 0.35,
                    length: 0.3,
                    dt: 1. / hz,
                    ..Default::default()
                },
                1.,
            );
            v += r.displaced[1];
        }
        assert!(a.depth() < 1e-7, "{hz}: {}", a.depth());
        assert!((a.rut - 0.05).abs() < 1e-7);
        assert!((a.soil[1] + v - 0.05).abs() < 1e-12);
    }
}

#[test]
fn below_static_shear_limit_holds_at_rest() {
    let mut a = Layer {
        moisture: 0.44,
        ..sand(0.3)
    };
    let dt = 1. / 60.;
    let load = Load {
        pressure: 45e3,
        width: 0.35,
        length: 0.3,
        impulse: [0.7 * 45e3 * dt, 0.],
        dt,
        ..Default::default()
    };
    a.press(load, 1.);
    assert_eq!(a.velocity, [0.; 2]);
}

#[test]
fn dry_fill_dilutes_moisture_and_preserves_original_surface_label() {
    let mut a = Layer {
        moisture: 1.,
        ..sand(0.01)
    };
    a.deposit([0., 0.20, 0., 0.], 1., [0.; 2], [0.; 3]);
    assert!((a.moisture * 0.21 - 0.01).abs() < 1e-14);
    assert!((a.height() - a.travel[1] - 0.01).abs() < 1e-14);
}

#[test]
fn oblique_solid_wall_supports_only_normal_pressure() {
    let mut cell = Layer {
        velocity: [2., 2.],
        ..sand(0.2)
    };
    let b = Layer {
        bed: 1.,
        ..Default::default()
    };
    let normal = [0.5f64.sqrt(); 2];
    let f = flux(
        &cell,
        &b,
        Face {
            normal,
            length: 0.25,
            distance: 0.25,
        },
        1. / 120.,
    );
    let mut d = Change::default();
    exchange(&cell, &b, f, 1., &mut d, &mut Change::default());
    advance(&mut cell, 0.0625, 1. / 120., d);
    assert!(
        cell.velocity[0].abs() + cell.velocity[1].abs() < 1e-12,
        "{:?}",
        cell.velocity
    );
}

#[test]
fn near_repose_slope_spanning_unequal_faces_stays_stationary() {
    let dx = 0.125;
    let dt = 1. / 120.;
    let mu = 32.8f64.to_radians().tan();
    let mut a = sand(0.7);
    let mut d = Change::default();
    for (nx, nz, m, t) in [
        (1., 0., 1.5, 0.5),
        (-1., 0., 1., 0.),
        (0., 1., 1., 0.),
        (0., -1., 1., 0.),
    ] {
        let b = sand(0.7 - (nz + t) * mu * dx);
        let f = flux_between(
            &a,
            &b,
            Face {
                normal: [nx, nz],
                length: dx,
                distance: m * dx,
            },
            [nx * m * dx, (nz + t) * dx],
            dt,
        );
        assert_eq!(f.volume, 0.);
        exchange(&a, &b, f, 1., &mut d, &mut Change::default());
    }
    advance(&mut a, dx * dx, dt, d);
    assert_eq!(a.velocity, [0.; 2]);
}

#[test]
fn a_given_depth_applies_once_with_packing_and_preserves_inventory() {
    let initial = sand(0.36);
    let mut a = initial;
    let mut displaced = 0.;
    for _ in 0..240 {
        let update = a.press(
            Load {
                pressure: 70000.,
                width: 0.35,
                length: 0.3,
                dt: 1. / 120.,
                target_sinkage: Some(0.09),
                ..Default::default()
            },
            0.1,
        );
        displaced += update.displaced[1];
    }
    assert!((a.rut - 0.09).abs() < 1e-8);
    assert!((a.depth() + a.rut - initial.depth()).abs() < 1e-12);
    assert!((a.loose_depth() + displaced / 0.1 - initial.loose_depth()).abs() < 1e-12);
}

#[test]
fn dry_receiver_balances_incoming_momentum_and_external_bed_impulse() {
    let a = Layer {
        velocity: [2., 0.],
        ..sand(0.03)
    };
    let mut b = Layer::default();
    let c = Layer::default();
    let mut delta = Change::default();
    let dt = 1. / 120.;
    let geometry = Face {
        normal: [1., 0.],
        length: 0.125,
        distance: 0.125,
    };
    let f = flux(&a, &b, geometry, dt);
    exchange(&a, &b, f, 1., &mut Change::default(), &mut delta);
    let g = flux(&b, &c, geometry, dt);
    exchange(&b, &c, g, 1., &mut delta, &mut Change::default());
    advance(&mut b, 0.125_f64.powi(2), dt, delta);
    // The front has exactly 4 mm, so the substrate is only partly
    // shielded. Recover its specific momentum from the measured exit
    // velocity plus both independently calculated bed reactions.
    let v = b.velocity[0];
    assert!((b.soil[1] - 0.004).abs() < 1e-12);
    let tau = 1.5 * 1590. * 0.004 / (measured::QUARTZ_DENSITY * measured::DIAMETER_M);
    let drag = (1. - measured::WALL_REBOUND.powi(2)) * (-tau).exp() / (8. * measured::DIAMETER_M);
    let sliding = G * dt * FLOWING_SAND;
    let rebound_loss = v * v * drag * dt / (1. - v * drag * dt);
    assert!(rebound_loss > 0.);
    assert!((v + rebound_loss + sliding - 2.).abs() < 1e-12, "{v}");
    assert_eq!(b.velocity[1], 0.);
}
