use oxel_soil::native::{BULK_DENSITY, G, Grain, Ground, TreadRelease};
use std::f64::consts::PI;
// Sample four-mineral tread sector release. Mass by material, not
// four copies of a ball with the apparent loose inventory diameter.
fn release() -> (Grain, TreadRelease) {
    let mass = [0.06165, 0.09938, 0.04503, 0.03102];
    let volumes = std::array::from_fn(|i| mass[i] / BULK_DENSITY[i]);
    let mut g = Grain::new([-0.862, 1.868, 6.574], [0.071, 16.536, 19.210], volumes);
    g.moisture = 0.38513;
    (
        g,
        TreadRelease {
            omega: 43.760,
            radius: 0.44,
            extent: [0.0987353, 0.34],
            axle: [1., 0., 0.],
            tangent: [0., 0.878, 0.479],
            stress_pa: 5917.,
        },
    )
}
fn air() -> Ground {
    Ground {
        height: -100.,
        ..Ground::default()
    }
}
#[test]
fn sector_mass_is_distributed_over_physical_fragments() {
    let (mut g, source) = release();
    let before = g;
    g.from_tread(source);
    assert_eq!(before.volumes, g.volumes);
    assert_eq!(before.velocity, g.velocity);
    assert!(g.solid_radius() < g.radius() / 10.);
    assert!(g.solid_count() > 1000.);
    assert_eq!(g.source_strip_m(), [0.34, 0., 0.]);
    assert!((g.source_arc_m()[1] - 0.0987353 * 0.878).abs() < 0.0001);
    assert_eq!(g.spread_m(), [0.; 3]);
    assert!(g.panel_restitution() < 0.51);
    let m = g.mass();
    let dt = 1. / 120.;
    let mut impulse = [0.; 3];
    let mut top = 0.;
    for _ in 0..240 {
        let (_, j) = g.step_atmosphere(air(), dt, |j| j);
        for k in 0..3 {
            impulse[k] += j[k];
        }
        top = f64::max(top, g.position[1]);
    }
    for (i, j) in impulse.iter().enumerate() {
        let v = before.velocity[i] - if i == 1 { 2. * G } else { 0. };
        assert!((j + m * (g.velocity[i] - v)).abs() < 1e-11);
    }
    assert!(impulse[2] > 0.);
    assert!(top < before.position[1] + before.velocity[1].powi(2) / (2. * G));
    assert!(g.spread_m()[1] < 0. && g.spread_m()[2] > 0.);
    eprintln!(
        "r={} n={} peak={} J={impulse:?} sigma={:?}",
        g.solid_radius(),
        g.solid_count(),
        top,
        g.spread_m()
    );
}
#[test]
fn dry_primary_sand_and_coherent_clasts_have_different_ballistics() {
    let (_, source) = release();
    let mut sand = Grain::new([0., 2., 0.], [0., 0., 30.], [0., 0.0002, 0., 0.]);
    let mut stone = sand;
    sand.from_tread(source);
    assert!((sand.solid_radius() - 0.000425).abs() < 1e-12);
    assert!(
        (sand.solid_count() * 4. / 3. * PI * sand.solid_radius().powi(3) * 2648.572459
            / sand.mass()
            - 1.)
            .abs()
            < 1e-6
    );
    assert_eq!(stone.solid_radius(), stone.radius());
    assert_eq!(stone.solid_count(), 1.);
    for g in [&mut sand, &mut stone] {
        for _ in 0..60 {
            g.step_atmosphere(air(), 1. / 120., |j| j);
        }
    }
    assert!(sand.velocity[2] < 15. && stone.velocity[2] > 25.);
}

#[test]
fn accepted_water_momentum_converges_for_a_packet_of_fines() {
    let (_, src) = release();
    fn path(src: TreadRelease, accept: f64, hz: usize, flow: f64) -> ([f64; 4], usize) {
        let mut g = Grain::new([0.; 3], [0., 0., 0.15], [0., 0., 0.000000125, 0.]);
        g.from_tread(src);
        let r = g.solid_radius();
        assert!((r - 0.000028).abs() < 1e-12);
        let (s, c) = 7_f64.to_radians().sin_cos();
        g.position[1] = r / c;
        g.velocity[1] = 0.15 * s / c;
        let dt = 1. / hz as f64;
        let mut jz = 0.;
        let mut calls = 0;
        for _ in 0..hz / 60 {
            let z = g.position[2] + g.velocity[2] * dt;
            let bed = Ground {
                height: z * s / c,
                normal: [0., c, -s],
                water_depth: 0.2,
                water_velocity: [0., flow],
                ..Default::default()
            };
            let (_, air) = g.step_atmosphere(bed, dt, |j| {
                jz += j[1] * accept;
                calls += 1;
                j.map(|v| v * accept)
            });
            assert_eq!(air, [0.; 3]);
            assert!((g.position[1] * c - g.position[2] * s - r).abs() < 1e-12);
        }
        (
            [g.position[2], g.velocity[2], jz / g.mass(), g.spin[0] * r],
            calls,
        )
    }
    for flow in [0.2, 1.5, -0.7] {
        for accepted in [0., 0.25, 0.5, 1.] {
            let reference = path(src, accepted, 61440, flow).0;
            let (got, steps) = path(src, accepted, 60, flow);
            for (i, (v, w)) in got.into_iter().zip(reference).enumerate() {
                assert!(
                    (v - w).abs() < 0.01 * w.abs().max(0.001),
                    "item {i} u={flow} f={accepted} got {got:?} vs {reference:?}, {steps}"
                );
            }
            assert!(
                steps < 100,
                "one tick of {flow} m/s current with uptake {accepted} took {steps} evaluations"
            );
        }
    }
}

#[test]
fn a_tiny_tread_residue_represents_fractional_occupancy_at_the_true_diameter() {
    let (_, src) = release();
    for volume in [1e-15, 1e-32, 1e-140, 1e-300] {
        let mut g = Grain::new([0., 1., 0.], [0., 0., 12.], [0., volume, 0., 0.]);
        g.from_tread(src);
        let r = g.solid_radius();
        assert!((r - 0.000425).abs() < 1e-12, "{volume} maps to {r}");
        assert!(g.solid_count() > 0. && g.solid_count() < 1.);
        assert!(
            (g.solid_count() * 4. / 3. * PI * r.powi(3) * 2648.572459 / g.mass() - 1.).abs() < 1e-6
        );
        let (_, j) = g.step_atmosphere(air(), 1. / 60., |j| j);
        assert!((j[2] / g.mass() + g.velocity[2] - 12.).abs() < 1e-11);
    }
}

#[test]
fn mixed_stock_uses_projected_area_and_intact_uses_volume_shares() {
    let (mut g, src) = release();
    assert_eq!(g.mineral_area(), g.volumes.map(|x| x / g.volume()));
    g.moisture = 0.;
    g.from_tread(src);
    let widths = [0.0187, 0.00085, 0.000056, 0.000008];
    let sizes: [f64; 4] = std::array::from_fn(|i| g.volumes[i] * BULK_DENSITY[i] / widths[i]);
    let expected = sizes.map(|s| s / sizes.iter().sum::<f64>());
    for (x, y) in g.mineral_area().into_iter().zip(expected) {
        assert!((x - y).abs() < 1e-12)
    }
    assert_eq!(Grain::default().mineral_area(), [0.; 4]);
}

#[test]
fn partial_blast_keeps_fractional_inventory_at_actual_sand_radius() {
    use oxel_soil::native::Layer;
    let area = (9_f64 / 64.).powi(2);
    for volume in [1e-20, 1e-300, 1e-315, f64::from_bits(1)] {
        let mut layer = Layer {
            soil: [0., volume / area, 0., 0.],
            ..Default::default()
        };
        let mut g = layer
            .detach(volume, area, [0., 1., 0.], [2., 4., 0.])
            .unwrap();
        assert_eq!(layer.loose_depth() * area + g.volume(), volume);
        assert!((g.solid_radius() - 0.000425).abs() < 1e-15);
        assert!(g.solid_count() > 0. && g.solid_count() < 1.);
        let mut raw = Grain::new(g.position, g.velocity, g.volumes);
        let mut reference = None;
        for p in [&mut g, &mut raw] {
            let (_, j) = p.step_atmosphere(air(), 1. / 60., |j| j);
            assert!(
                p.position
                    .iter()
                    .chain(&p.velocity)
                    .chain(&j)
                    .all(|v| v.is_finite())
            );
            assert_eq!(p.volume(), volume);
            assert!(p.velocity[0] > 1. && p.velocity[0] < 2.);
            let old = reference.replace(p.velocity);
            if let Some(v) = old {
                assert_eq!(p.velocity, v);
            }
        }
    }
}
#[test]
fn a_statistical_cloud_does_not_collide_as_a_rigid_ball_at_its_centroid() {
    let (mut g, src) = release();
    g.from_tread(src);
    let mut stone = Grain::new(g.position, [0.; 3], [3.35e-5, 0., 0., 0.]);
    let untouched = (g, stone);
    assert!(!g.collide(&mut stone));
    assert_eq!(untouched, (g, stone));
}

#[test]
fn individual_gravel_between_the_sieve_cutoff_and_field_median_stays_individual() {
    use oxel_soil::native::Layer;
    for r in [0.01_f64, 0.02, 0.026] {
        let v = 4. * PI * r.powi(3) / 3.;
        let mut l = Layer {
            soil: [v, 0., 0., 0.],
            ..Default::default()
        };
        let mut stone = l.detach(v, 1., [0., r, 0.], [0.; 3]).unwrap();
        let mut control = stone;
        assert_eq!(stone.solid_count(), 1.);
        assert_eq!(stone.solid_radius(), stone.radius());
        let wet = Ground {
            water_depth: 1.,
            ..Default::default()
        };
        let (_, j) = stone.step_atmosphere(wet, 1. / 60., |j| j);
        control.step_coupled(wet, 1. / 60., |j| j);
        assert_eq!(stone, control);
        assert_eq!(j, [0.; 3]);
        assert!((stone.position[1] - r).abs() < 1e-12);
        let mut other = stone;
        other.position[0] += r;
        assert!(stone.collide(&mut other));
    }
}

#[test]
fn waterline_and_rebound_partition_air_drag_in_physical_time() {
    for case in 0..4 {
        let run = |hz: usize| {
            let (mut g, src) = release();
            if case == 1 || case == 3 {
                g.volumes = [0., 0., 1e-5, 0.];
                g.moisture = 0.;
            }
            g.from_tread(src);
            let r = g.solid_radius();
            let depth = [0.50, 0.001, 0., r][case];
            g.position = [0., r + [0.5001, 0.0001, 0.0001, 0.][case], 0.];
            g.velocity = [
                [15., -15., 0.],
                [10., 15., 0.],
                [15., -15., 0.],
                [5., 0., 0.],
            ][case];
            let ground = Ground {
                water_depth: depth,
                ..Ground::default()
            };
            let mut air = [0.; 3];
            let mut water = 0.;
            for _ in 0..hz / 30 {
                let (_, j) = g.step_atmosphere(ground, 1. / hz as f64, |q| {
                    water += q[0];
                    q
                });
                for k in 0..3 {
                    air[k] += j[k];
                }
            }
            if case == 2 {
                let expected = 0.0001 / 15. * src.omega * src.extent[0] / 12_f64.sqrt();
                let spread = g.spread_m()[1].hypot(g.spread_m()[2]);
                assert!(
                    (spread / expected - 1.).abs() < 0.001,
                    "spread={spread} expected={expected}"
                );
            }
            [
                air[0] / g.mass(),
                air[1] / g.mass(),
                water / g.mass(),
                g.velocity[0],
                g.velocity[1],
            ]
        };
        let reference = run(7680);
        for hz in [30, 60, 120] {
            let result = run(hz);
            for (x, y) in result.into_iter().zip(reference) {
                assert!(
                    (x - y).abs() < 0.02 * y.abs().max(0.0001),
                    "case {case}, {hz} Hz: {result:?} vs {reference:?}"
                );
            }
        }
    }
}

#[test]
fn velocity_probe_cannot_supply_static_support_above_repose() {
    let (_, src) = release();
    let (s, c) = 23.0005_f64.to_radians().sin_cos();
    for hz in [30, 60, 120, 240] {
        let mut g = Grain::new([0.; 3], [0.; 3], [0., 1e-6, 0., 0.]);
        g.from_tread(src);
        g.position[1] = g.solid_radius() / c;
        let dt = 1. / hz as f64;
        for _ in 0..hz {
            let h = -(g.position[0] + g.velocity[0] * dt) * s / c;
            let ground = Ground {
                height: h,
                water_depth: 1.,
                normal: [s, c, 0.],
                ..Default::default()
            };
            let settled = g.step_coupled(ground, dt, |j| j);
            assert!(
                !settled && g.velocity[0] > 0.,
                "{hz} Hz x={} vx={}",
                g.position[0],
                g.velocity[0]
            );
        }
    }
}

#[test]
fn full_and_rejected_underwater_drag_are_bounded_at_high_slip() {
    let (_, src) = release();
    let (s, c) = 30_f64.to_radians().sin_cos();
    for accepted in [0., 1.] {
        for i in [1, 2, 3] {
            let mut g = Grain::new([0., 0.30, 0.], [20., -2., 0.], [0.; 4]);
            g.volumes[i] = 1e-5;
            g.from_tread(src);
            let dt = 1. / 60.;
            let ground = Ground {
                height: -20. * dt * s / c,
                water_depth: 1.,
                normal: [s, c, 0.],
                ..Default::default()
            };
            let mut calls = 0;
            let mut total = 0.;
            let (_, air) = g.step_atmosphere(ground, dt, |j| {
                calls += 1;
                total += accepted * j[0];
                j.map(|x| x * accepted)
            });
            assert_eq!(air, [0.; 3]);
            assert!((total / g.mass() + g.velocity[0] - 20.).abs() < 1e-10);
            assert!(calls < 100, "class {i} accepted {accepted}, calls {calls}");
        }
    }
}
#[test]
fn tensile_breakup_at_one_grain_preserves_area_across_the_threshold() {
    let (_, mut src) = release();
    src.extent = [0.12, 0.3];
    let mut previous: Option<f64> = None;
    for j in 0..=600 {
        let mut g = Grain::new([0.; 3], [0.; 3], [0., 0.0002, 0., 0.]);
        g.moisture = 0.38513;
        src.omega = 20. + 0.05 * j as f64;
        src.stress_pa = 0.;
        g.from_tread(src);
        let area = g.solid_count() * PI * g.solid_radius().powi(2);
        if let Some(old) = previous {
            assert!(
                (area / old - 1.).abs() < 0.006,
                "omega={} changed area {} to {}",
                src.omega,
                old,
                area
            );
        }
        previous = Some(area);
    }
}

#[test]
fn incomplete_sector_area_and_acceleration_have_distinct_units() {
    let (mut a, src) = release();
    let mut b = a;
    a.from_tread_loading(src, 840., 0.01678);
    let mut altered = src;
    altered.extent[0] *= 2.;
    altered.stress_pa *= 7.;
    b.from_tread_loading(altered, 840., 0.01678);
    assert_eq!(a.solid_radius(), b.solid_radius());
    assert_eq!(a.solid_count(), b.solid_count());
    assert_eq!(a.mineral_area(), b.mineral_area());
    assert_ne!(a.source_arc_m(), b.source_arc_m());
}

#[test]
fn current_acceptance_after_flow_reversal_converges() {
    let (_, src) = release();
    let (s, c) = 30_f64.to_radians().sin_cos();
    let path = |hz: usize| {
        let mut g = Grain::new([0.; 3], [-0.02 * c, 0.02 * s, 0.], [0., 0., 1e-6, 0.]);
        g.from_tread(src);
        g.position[1] = g.solid_radius() / c;
        let dt = 1. / hz as f64;
        let mut j = 0.;
        for _ in 0..hz / 20 {
            let x = g.position[0] + g.velocity[0] * dt;
            let bed = Ground {
                height: -x * s / c,
                normal: [s, c, 0.],
                water_depth: 1.,
                ..Default::default()
            };
            g.step_coupled(bed, dt, |q| {
                if q[0] < 0. {
                    [0.; 2]
                } else {
                    j += q[0];
                    q
                }
            });
        }
        [g.position[0], g.velocity[0], j / g.mass()]
    };
    let fine = path(61440);
    for hz in [60, 120, 240] {
        let coarse = path(hz);
        for (a, b) in coarse.into_iter().zip(fine) {
            assert!((a / b - 1.).abs() < 0.025, "{hz} Hz {coarse:?} vs {fine:?}");
        }
    }
}
