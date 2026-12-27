//! Forces on the gravity-flow contract, independently of heat storage.
use oxel_soil::{
    Change, Face, G,
    snow::{Snow, add_force, advance, advance_resolved, flux_between},
};

fn fresh(depth: f64) -> Snow {
    Snow {
        depth,
        swe: depth * 0.15,
        temperature: -30.,
        ..Default::default()
    }
}
fn face(dx: f64) -> Face {
    Face {
        length: dx,
        distance: dx,
        normal: [1., 0.],
    }
}
#[test]
fn loose_cold_face_spills_but_a_small_bank_stays_put() {
    let dx = 9. / 64.;
    let dt = 1. / 120.;
    for h in [0.03, 1.65] {
        let a = fresh(h);
        let b = Snow::default();
        let f = flux_between(&a, &b, face(dx), [dx, 0.], dt);
        if h < 0.1 {
            assert_eq!(f.volume, 0.)
        } else {
            assert!(f.volume > 0. && f.volume < h * dx * dx);
            assert!(f.force_a[0] > 0.);
            assert_eq!(f.force_b, [0.; 2]);
        }
        let back = flux_between(
            &b,
            &a,
            Face {
                normal: [-1., 0.],
                ..face(dx)
            },
            [-dx, 0.],
            dt,
        );
        assert_eq!(back.volume, -f.volume);
        assert_eq!(back.force_a, f.force_b);
        assert_eq!(back.force_b, f.force_a);
    }
}

#[test]
fn measured_heap_temperature_limits_and_bonding() {
    // Round old grains, as in the heaps of Willibald and others.
    let loose = Snow {
        grain: 1.2e-3,
        ..fresh(0.25)
    };
    assert!((fresh(0.25).rest_slope().atan().to_degrees() - 49.).abs() < 1e-8);
    let angle = |s: Snow| s.rest_slope().atan().to_degrees();
    assert!((angle(loose) - 33.).abs() < 1e-8);
    assert!(
        (angle(Snow {
            temperature: -2.,
            ..loose
        }) - 43.5)
            .abs()
            < 1e-8
    );
    let packed = Snow {
        swe: 0.125,
        bond: 1.,
        ..loose
    };
    assert!(packed.rest_slope() > loose.rest_slope());
    let wet = Snow {
        liquid: 0.03 * packed.swe,
        ..packed
    };
    assert!(wet.rest_slope() < packed.rest_slope());
    assert!((wet.mass_per_area() - 128.75).abs() < 1e-10);
    assert!(packed.rest_slope() > 2.);
    assert!(loose.courant_rate(0.125) > 12.);
    assert_eq!(Snow::default().courant_rate(0.125), 0.);
}

#[test]
fn momentum_return_uses_total_wet_weight_and_cannot_reverse() {
    let mut a = Snow {
        liquid: 0.001,
        ..fresh(0.5)
    };
    let area = 0.4;
    let threshold = a.mass_per_area() * area * G * a.rest_slope();
    for vx in [0., 1e-100] {
        a.velocity = [vx, 0.];
        advance(&mut a, area, 1. / 60., [0.99 * threshold, 0.]);
        assert_eq!(a.velocity, [0.; 2]);
    }
    advance(&mut a, area, 1. / 60., [1.01 * threshold, 0.]);
    assert!(a.velocity[0] > 0.);
    advance(&mut a, area, 1. / 60., [0.; 2]);
    assert_eq!(a.velocity, [0.; 2]);
}

#[test]
fn level_free_surface_remains_still_over_a_buried_step() {
    let a = fresh(0.6);
    let b = Snow {
        bed: 0.35,
        ..fresh(0.25)
    };
    let f = flux_between(&a, &b, face(0.15), [0.15, 0.], 1. / 60.);
    assert_eq!(f.volume, 0.);
    assert!(f.force_a[0].abs() < 1e-12 && f.force_b[0].abs() < 1e-12);
}

fn slope_initial_acceleration(angle: f64, h: f64, split: bool) -> [f64; 2] {
    let dx = 9. / 64.;
    let slope = angle.to_radians().tan();
    let mut a = fresh(h);
    let mut d = Default::default();
    let dt = 1. / 120.;
    for normal in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
        let skew = normal[0] > 0. && split;
        let distance = dx * if skew { 1.5 } else { 1. };
        let offset = [
            normal[0] * distance,
            normal[1] * distance + if skew { 0.5 * dx } else { 0. },
        ];
        let b = Snow {
            bed: -slope * offset[0],
            ..a
        };
        let f = flux_between(
            &a,
            &b,
            Face {
                normal,
                length: dx,
                distance,
            },
            offset,
            dt,
        );
        oxel_soil::snow::add_force(&mut d, &a, &b, &f, true);
    }
    let old = a;
    oxel_soil::snow::advance_resolved(&old, &mut a, dx * dx, dt, d);
    a.velocity.map(|v| v / dt)
}

#[test]
fn cold_sheet_on_a_plane_starts_at_the_same_rate_at_a_refinement_edge() {
    for (angle, depth, split) in [
        (45., 0.05, false),
        (45., 0.9, false),
        (45., 0.9, true),
        (25., 0.9, true),
    ] {
        let dv = slope_initial_acceleration(angle, depth, split);
        let s = angle.to_radians().tan();
        let expected = G * (s - fresh(depth).rest_slope()).max(0.) / (1. + s * s);
        assert!(
            (dv[0] - expected).abs() < 1e-12,
            "angle={angle} depth={depth} split={split} ax={} expected={expected}",
            dv[0]
        );
        assert!(dv[1].abs() < 1e-12);
    }
}

#[test]
fn subgrain_snow_has_finite_breakaway_at_real_quarry_front() {
    // Rounding of a subnormal deposit can look like a tiny amount of
    // compaction.
    let a = Snow {
        bed: 0.6010832148817081,
        depth: 4.4682887e-317,
        swe: 6.702435e-318,
        temperature: -6.,
        ..Default::default()
    };
    for s in [
        a,
        Snow {
            depth: 2. * a.swe,
            ..a
        },
        Snow {
            depth: 1e-300,
            swe: 3e-301,
            ..a
        },
    ] {
        assert!(s.rest_slope().is_finite(), "{s:?}");
        for speed in [0., 1e-8, 0.1, 1.0] {
            let mut b = Snow {
                velocity: [speed, 0.],
                ..s
            };
            oxel_soil::snow::advance_resolved(
                &Snow::default(),
                &mut b,
                (9f64 / 64.).powi(2),
                1. / 120.,
                Default::default(),
            );
            assert_eq!(s.swe, b.swe);
            assert_eq!(s.depth, b.depth);
            assert!((0.0..=speed).contains(&b.velocity[0]), "{b:?}");
            assert_eq!(b.velocity[1], 0.);
        }
    }
}

#[test]
fn a_massless_residue_never_supplies_a_head() {
    let a = Snow {
        depth: 0.5,
        ..Default::default()
    };
    let b = Snow::default();
    let f = flux_between(&a, &b, face(0.14), [0.14, 0.], 1. / 120.);
    assert_eq!(f.volume, 0.);
    assert_eq!(f.force_b, [0.; 2]);
    let c = fresh(0.35);
    let nominal = flux_between(&c, &b, face(0.14), [0.14, 0.], 1. / 120.);
    let phantom = flux_between(&c, &a, face(0.14), [0.14, 0.], 1. / 120.);
    assert_eq!(nominal.volume, phantom.volume);
    assert_eq!(nominal.force_a, phantom.force_a);
}

#[test]
fn dilute_landing_is_not_an_undamped_projectile_on_the_ground() {
    // Cold inventory below one monolayer, incoming at high wheel speed.
    let mut snow = Snow {
        bed: 3.3751154326900563,
        depth: 0.000264378811299068,
        swe: 4.451410741556199e-5,
        velocity: [1.0683709747934134, 41.57009626791593],
        temperature: -2.,
        ..Default::default()
    };
    let initial = snow;
    let dx = 9. / 64.;
    let dt = 0.4 / snow.courant_rate(dx);
    let v = snow.velocity[0].hypot(snow.velocity[1]);
    let mut distance = 0.;
    let mut elapsed = 0_f64;
    let mut steps = 0;
    while elapsed < 1. / 60. {
        let d = 1. / 60. - elapsed;
        let dt = d.min(0.4 / snow.courant_rate(dx));
        let f = flux_between(
            &snow,
            &snow,
            Face {
                normal: [0., 1.],
                ..face(dx)
            },
            [0., dx],
            dt,
        );
        distance += f.volume / dx / snow.depth;
        let before = snow;
        oxel_soil::snow::advance_resolved(&before, &mut snow, dx * dx, dt, Default::default());
        elapsed += dt;
        steps += 1;
    }
    assert!(dt < 0.002);
    assert_eq!(initial.swe, snow.swe);
    assert_eq!(initial.depth, snow.depth);
    assert!(snow.velocity[1] > 0.);
    // Even 90% normal restitution (cold, hard ice) loses energy through
    // oblique collisions. One random contact per diameter, same closure
    // as the mineral layer. Colder ice gives the weakest braking.
    let shield = (-initial.swe * 1500. / (917. * 0.00052)).exp();
    let k = shield * (1. - 0.9f64.powi(2)) / (8. * 0.00052);
    let limit = v / (1. + k * v / 60.);
    let path = (k * v / 60.).ln_1p() / k;
    assert!(
        snow.velocity[1] <= limit,
        "speed {} vs {limit}",
        snow.velocity[1]
    );
    assert!(distance <= path, "distance {distance} vs {path}");
    eprintln!(
        "retained {:?} after {steps} steps, distance {distance}",
        snow.velocity
    );
}

#[test]
fn a_film_that_slides_away_draws_nothing_out_of_a_bank_at_rest() {
    let bank = Snow {
        depth: 0.05,
        swe: 0.0075,
        temperature: -2.,
        ..Snow::default()
    };
    let film = Snow {
        depth: 1.2e-4,
        swe: 1.8e-5,
        velocity: [0.1, 0.],
        ..bank
    };
    let gives = |a: &Snow, b: &Snow| flux_between(a, b, face(0.14), [0.14, 0.], 1. / 60.).volume;
    assert_eq!(gives(&bank, &film), 0.);
    let away = Snow {
        velocity: [-0.1, 0.],
        ..film
    };
    assert_eq!(gives(&away, &bank), 0.);
    // It still runs against the bank, and a bank that moves still gives.
    assert!(gives(&film, &Snow { bed: -0.05, ..bank }) > 0.);
    assert!(
        gives(
            &Snow {
                velocity: [0.1, 0.],
                ..bank
            },
            &film
        ) > 0.
    );
}

#[test]
fn a_bank_that_stands_does_not_push_the_loose_snow_at_its_foot() {
    let bank = fresh(0.2);
    let speed = |bank: Snow| {
        let (foot, mut next, mut stress) = (fresh(0.05), fresh(0.05), Change::default());
        let f = flux_between(&bank, &foot, face(0.14), [0.14, 0.], 1. / 60.);
        add_force(&mut stress, &bank, &foot, &f, false);
        next.velocity = [3., 0.];
        advance_resolved(&foot, &mut next, 0.14 * 0.14, 1. / 60., stress);
        next.velocity[0]
    };
    // Friction alone stops what still slides, unless the bank itself comes down. A
    // trace of a speed is not that.
    assert!(speed(bank) < 3.);
    assert!(
        (speed(Snow {
            velocity: [1e-3, 0.],
            ..bank
        }) - speed(bank))
        .abs()
            < 1e-3
    );
    assert!(
        speed(Snow {
            velocity: [1.5, 0.],
            ..bank
        }) > 3.
    );
}

#[test]
fn cold_dry_snow_drifts_sooner_than_warmer_dry_snow() {
    let dry = |temperature: f64| Snow {
        depth: 0.2,
        swe: 0.03,
        temperature,
        liquid: 0.,
        ..Snow::default()
    };
    let cold = dry(-25.).drifts_at();
    let mild = dry(-12.).drifts_at();
    let warm = dry(-2.).drifts_at();
    let wet = Snow {
        liquid: 0.005,
        ..dry(-2.)
    }
    .drifts_at();
    assert!(cold < mild && mild < warm, "{cold} < {mild} < {warm}");
    assert!(wet > warm, "wet {wet} > dry warm {warm}");
}
