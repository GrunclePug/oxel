//! Native body-frame contact regressions. Independent of rendering cadence.
use oxel_soil::native::*;
use std::f64::consts::PI;

fn grain(r: f64, pos: [f64; 3], v: [f64; 3]) -> Grain {
    Grain::new(pos, v, [0., 4. / 3. * PI * r.powi(3), 0., 0.])
}
fn k(g: &Grain) -> f64 {
    let s = |v: [f64; 3]| v.into_iter().map(|x| x * x).sum::<f64>();
    g.mass() * (0.5 * s(g.velocity) + 0.2 * s(g.spin) * g.radius().powi(2))
}
fn p(g: &Grain) -> [f64; 3] {
    g.velocity.map(|v| g.mass() * v)
}
fn moment_z(g: &Grain) -> f64 {
    let m = p(g);
    g.position[0] * m[1] - g.position[1] * m[0] + 0.4 * g.mass() * g.radius().powi(2) * g.spin[2]
}

#[test]
fn glancing_fifty_to_one_collision_retains_momentum_and_dissipates() {
    let r = 0.01;
    let b_radius = r * 50f64.cbrt();
    let mut a = grain(r, [0., 0., 0.], [5., 1., 0.3]);
    let mut b = grain(b_radius, [b_radius + r * 0.8, 0., 0.], [0.03, -0.25, 0.]);
    let before = (p(&a), p(&b), k(&a) + k(&b), moment_z(&a) + moment_z(&b));
    assert!(a.collide(&mut b));
    for i in 0..3 {
        assert!((p(&a)[i] + p(&b)[i] - before.0[i] - before.1[i]).abs() < 1e-12);
    }
    assert!(k(&a) + k(&b) <= before.2);
    assert!((moment_z(&a) + moment_z(&b) - before.3).abs() < 1e-12);
    assert_ne!(a.spin, [0.; 3]);
}

#[test]
fn dry_impact_preserves_measured_rebound_across_subframe_arrivals() {
    for hz in [30., 60., 120., 240.] {
        let dt = 1. / hz;
        for target in [0.5, 1., 2.] {
            let r = 0.002;
            for phase in 0..16 {
                let h = target * target / (2. * G) + target * dt * phase as f64 / 16.;
                let mut g = grain(r, [0., r + h, 0.], [0.; 3]);
                let mut measured = 0.;
                for _ in 0..200 {
                    g.step_coupled(Ground::default(), dt, |j| j);
                    assert_eq!(g.spin, [0.; 3]);
                    assert_eq!(g.orientation, [0., 0., 0., 1.]);
                    if g.velocity[1] > 0. {
                        // Use phase-independent ballistic energy. Measuring
                        // after the remainder of the tick subtracts gravity.
                        measured =
                            ((g.velocity[1].powi(2) / (2. * G) + g.position[1] - r) / h).sqrt();
                        break;
                    }
                }
                assert!(
                    (measured - measured::WALL_REBOUND).abs() < 0.01,
                    "{hz} {target} {phase} {measured}"
                );
            }
        }
    }
}
#[test]
fn no_slope_crawl_no_airborne_freeze_and_correct_underwater_limit() {
    for (angle, wet, rests) in [
        (28_f64, false, true),
        (35., false, false),
        (25., true, false),
        (12., true, true),
    ] {
        for hz in [30., 120., 500.] {
            let (s, c) = angle.to_radians().sin_cos();
            let mut g = grain(0.02, [0., 0.02 / c, 0.], [0.; 3]);
            let mut done = false;
            for _ in 0..hz as usize {
                let x = g.position[0] + g.velocity[0] / hz;
                let floor = Ground {
                    height: -x * s / c,
                    normal: [s, c, 0.],
                    water_depth: if wet { 1. } else { 0. },
                    ..Default::default()
                };
                done = g.step_coupled(floor, 1. / hz, |j| j);
                if done {
                    break;
                }
            }
            assert_eq!(done, rests, "{hz}Hz {angle} degrees {:?}", g.position);
            if rests {
                assert!(g.position[0].abs() < 1e-9);
            } else {
                assert!(g.position[0] > 0.001);
            }
        }
    }
}

#[test]
fn torsion_decays_only_in_contact() {
    let mut g = grain(0.03, [0., 2., 0.], [0.; 3]);
    g.spin[1] = 10.;
    let mut done = false;
    for i in 0..1200 {
        done = g.step_coupled(Ground::default(), 1. / 120., |j| j);
        let n = g.orientation.into_iter().map(|x| x * x).sum::<f64>();
        assert!((n - 1.).abs() < 1e-12);
        if i == 30 {
            assert_eq!(g.spin[1], 10.);
            assert_ne!(g.orientation, [0., 0., 0., 1.]);
        }
        if done {
            break;
        }
    }
    assert!(done);
}

#[test]
fn wet_parcel_deposition_preserves_volumes_and_moisture() {
    let mut source = Layer {
        moisture: 0.6,
        soil: [0.2, 0.06, 0.1, 0.05],
        ..Default::default()
    };
    let original = source;
    let mut dest = Layer::default();
    assert!(source.detach(0.03, f64::NAN, [0.; 3], [0.; 3]).is_none());
    let g = source
        .detach(1., 0.25, [0., 0.41, 0.], [1., 0., 0.])
        .unwrap();
    assert_eq!(source.loose_depth(), 0.);
    dest.settle(&g, 0.125);
    for i in 0..4 {
        assert!((dest.soil[i] * 0.125 - original.soil[i] * 0.25).abs() < 1e-14);
    }
    assert!((dest.moisture - 0.6).abs() < 1e-14);
    assert!((dest.height() - dest.travel[1] - 0.41).abs() < 1e-14);
}

#[test]
fn water_reaction_and_downward_motion_agree() {
    for r in [0.000005, 0.000025, 0.0002, 0.01] {
        let mut g = grain(r, [0., 0.8, 0.], [0.2, 0., 0.]);
        g.volumes.swap(1, 3);
        let water = Ground {
            water_depth: 1.,
            ..Ground::default()
        };
        for _ in 0..20 {
            let before = g;
            let mut j = [0.; 2];
            g.step_coupled(water, 1. / 30., |dv| {
                for k in 0..2 {
                    j[k] += dv[k];
                }
                dv
            });
            assert!(
                g.velocity[1] < 0. && g.position[1] < before.position[1],
                "{r} {:?}",
                g.position
            );
            assert!((g.mass() * (g.velocity[0] - before.velocity[0]) + j[0]).abs() < 1e-14);
        }
    }
}

#[test]
fn recheck_pairs_moved_by_neighbour_and_keep_steep_contact_local() {
    let mut chain = [
        grain(0.03, [-0.04, 0., 0.], [2., 0., 0.]),
        grain(0.01, [-0.01, 0., 0.], [0.; 3]),
        grain(0.01, [0.015, 0., 0.], [0.; 3]),
    ];
    collide_all(&mut chain);
    assert!(chain[2].velocity[0] > 0.);
    let mut g = grain(0.05, [0., 0.05, 0.], [0.; 3]);
    let ground = Ground {
        normal: [0.99995, 0.01, 0.],
        ..Default::default()
    };
    g.step_coupled(ground, 1. / 120., |j| j);
    assert!(g.position[1] < 0.1);
}

#[test]
fn shallow_water_rebound_cannot_reuse_incident_drag() {
    for hz in [30., 60., 120., 240.] {
        let r = 0.002;
        let dt = 1. / hz;
        let floor = Ground {
            water_depth: 0.0012,
            ..Default::default()
        };
        let mut g = grain(r, [0., r + 0.0001, 0.], [0., -10., 0.]);
        let e = |g: &Grain| k(g) + G * g.mass() * g.position[1];
        let before = e(&g);
        g.step_coupled(floor, dt, |j| j);
        assert!(
            e(&g) <= before * measured::WALL_REBOUND.powi(2) + g.mass() * G * r,
            "{} Hz, gained energy ratio {}",
            hz,
            e(&g) / before
        );
    }
}
#[test]
fn a_moving_roller_resolves_the_same_low_speed_motion_at_all_tick_sizes() {
    let (s, c) = 20_f64.to_radians().sin_cos();
    let r = 0.02;
    let v0 = 0.05;
    let expected = v0 + 5. / 7. * G * (s - measured::ROLL * c);
    for hz in [30, 60, 120, 240] {
        let dt = 1. / hz as f64;
        let mut g = grain(r, [0., r / c, 0.], [v0 * c, -v0 * s, 0.]);
        g.spin[2] = -v0 / r;
        for _ in 0..hz {
            let x = g.position[0] + g.velocity[0] * dt;
            let ground = Ground {
                height: -x * s / c,
                normal: [s, c, 0.],
                ..Default::default()
            };
            assert!(!g.step_coupled(ground, dt, |j| j));
        }
        assert!(
            (g.velocity[0] - expected * c).abs() < 1e-8,
            "{hz} Hz, {:.14}",
            g.velocity[0]
        );
    }
}

#[test]
fn finite_patch_torsion_is_independent_of_timestep_during_a_bounce() {
    let mut loss = 0_f64;
    for hz in [30, 60, 120, 480, 1920] {
        let mut g = grain(0.03, [0., 2., 0.], [0.; 3]);
        g.spin[1] = 500.;
        for _ in 0..hz * 2 {
            g.step_coupled(Ground::default(), 1. / hz as f64, |j| j);
            if g.velocity[1] > 0. {
                break;
            }
        }
        let delta = 500. - g.spin[1];
        assert!(delta > 0. && delta < 500.);
        if hz == 30 {
            loss = delta;
        }
        assert!((delta - loss).abs() < 1e-8, "{hz} Hz {delta} vs {loss}");
    }
}

#[test]
fn ejected_material_preserves_vertical_origin_when_spawned_above_the_bed() {
    let mut bed = Layer {
        bed: 2.,
        soil: [0., 0.3, 0., 0.],
        travel: [0., -0.12, 0.],
        ..Default::default()
    };
    let label = bed.height() - bed.travel[1];
    let mut grain = bed
        .detach(0.001, 0.1, [0., 2.36, 0.], [0., 1., 0.])
        .unwrap();
    grain.step_coupled(Ground::default(), 0.1, |j| j);
    assert!((grain.position[1] - grain.travel[1] - label).abs() < 1e-12);
    let mut to = Layer::default();
    to.settle(&grain, 0.1);
    assert!((to.height() - to.travel[1] - label).abs() < 1e-12);
}

#[test]
fn fast_splash_does_not_apply_hydrodynamic_drag_to_the_airborne_arc() {
    let mut coarse = 0.;
    for hz in [30, 60, 120, 240, 480, 960, 1920] {
        let r = 0.002;
        let mut a = grain(r, [0., r + 0.0001, 0.], [0., -10., 0.]);
        let floor = Ground {
            water_depth: 0.0012,
            ..Default::default()
        };
        for _ in 0..hz / 30 {
            a.step_coupled(floor, 1. / hz as f64, |j| j);
        }
        if hz == 30 {
            coarse = a.position[1];
        }
        assert!(
            (a.position[1] - coarse).abs() < 0.001,
            "{hz}Hz {} vs {coarse}",
            a.position[1]
        );
    }
}

#[test]
fn a_residual_film_converges_to_the_dry_ballistic_arc() {
    for (r, h, v) in [
        (0.095, 3.4611e-8, 0.10),
        (0.05, 5e-9, 0.50),
        (0.002, 1e-14, 0.2),
    ] {
        let mut g = grain(r, [0., r, 0.], [0., v, 0.]);
        let dt = 1. / 60.;
        g.step_coupled(
            Ground {
                water_depth: h,
                ..Ground::default()
            },
            dt,
            |j| j,
        );
        let exact = r + dt * (v - 0.5 * G * dt);
        assert!(
            (g.position[1] - exact).abs() < 1e-11,
            "wet film {h} m, {:?} vs {exact}",
            g.position
        );
        assert!((g.velocity[1] - v + G * dt).abs() < 1e-11);
    }
    let r = 0.095;
    let mut g = grain(r, [0., r + 0.02, 0.], [0.; 3]);
    let mut vmax: f64 = 0.;
    for _ in 0..20 {
        g.step_coupled(
            Ground {
                water_depth: 3.4611e-8,
                ..Default::default()
            },
            1. / 60.,
            |j| j,
        );
        vmax = vmax.max(g.velocity[1]);
    }
    assert!((vmax - 0.2921).abs() < 1e-4, "no film rebound {vmax}");
}

#[test]
fn a_last_bit_horizontal_shift_cannot_unpin_a_resting_grain() {
    let (s, c) = 28_f64.to_radians().sin_cos();
    let r = 0.02;
    for x in [0_f64, 10., 500.] {
        let mut g = grain(r, [x.next_up(), r / c, 0.], [0.; 3]);
        let ground = Ground {
            height: -(x.next_up() - x) * s / c,
            normal: [s, c, 0.],
            ..Default::default()
        };
        for _ in 0..120 {
            if g.step_coupled(ground, 1. / 120., |j| j) {
                break;
            }
        }
        assert!(g.rest_time > 0.05, "x={x}: {:?}", g.velocity);
        assert!((g.position[0] - x).abs() < 1e-12);
    }
}

#[test]
fn sloped_still_water_applies_no_rebounding_kick_to_a_supported_roller() {
    let (s, c) = 30_f64.to_radians().sin_cos();
    let dt = 1. / 60.;
    for (r, depth, speed) in [(0.002, 0.001, 2.), (0.005, 0.002, 3.), (0.020, 0.010, 5.)] {
        let mut g = grain(r, [0., r / c, 0.], [speed * c, -speed * s, 0.]);
        g.spin[2] = -speed / r;
        let height = -speed * s * dt;
        let ground = Ground {
            height,
            normal: [s, c, 0.],
            water_depth: depth - height,
            ..Default::default()
        };
        g.step_coupled(ground, dt, |j| j);
        let gap = s * g.position[0] + c * g.position[1] - r;
        assert!(gap.abs() < 1e-10, "gap={gap}");
        assert!((s * g.velocity[0] + c * g.velocity[1]).abs() < 1e-10);
    }
}

#[test]
fn a_weak_current_cannot_release_a_subcritical_slope() {
    let (s, c) = 20_f64.to_radians().sin_cos();
    let dt = 1. / 60.;
    for speed in [-1e-4, 1e-4] {
        let r = 0.02;
        let mut g = grain(r, [0., r / c, 0.], [0.; 3]);
        for _ in 0..120 {
            let height = -(g.position[0] + dt * g.velocity[0]) * s / c;
            let ground = Ground {
                height,
                normal: [s, c, 0.],
                water_depth: 10.,
                water_velocity: [speed, 0.],
                ..Default::default()
            };
            if g.step_coupled(ground, dt, |j| j) {
                break;
            }
        }
        assert!(g.position[0].abs() < 1e-11, "drift={}", g.position[0]);
        assert!(g.rest_time > 0.05);
    }
}

#[test]
fn submerged_intervals_govern_both_horizontal_impulse_and_vertical_motion() {
    for (r, h, depth, vy) in [(0.002, 0.0001, 0.0012, -10.), (0.005, 0.5001, 0.5, -5.)] {
        let path = |hz: usize| {
            let mut g = grain(r, [0., r + h, 0.], [5., vy, 0.]);
            let dt = 1. / hz as f64;
            let ground = Ground {
                water_depth: depth,
                ..Default::default()
            };
            let mut total = 0.;
            for _ in 0..hz / 30 {
                g.step_coupled(ground, dt, |j| {
                    total += j[0];
                    j
                });
            }
            [g.position[0], g.velocity[0], total]
        };
        let fine = path(1920);
        for hz in [30, 60, 120, 240] {
            let p = path(hz);
            for k in 0..3 {
                assert!(
                    (p[k] / fine[k] - 1.).abs() < 0.05,
                    "r={r} hz={hz} {p:?} vs {fine:?}"
                );
            }
        }
    }
}
#[test]
fn a_reservoir_can_partially_accept_the_submerged_impulse() {
    let floor = Ground {
        water_depth: 0.5,
        ..Default::default()
    };
    for fraction in [0., 0.25, 1.] {
        let mut g = grain(0.005, [0., 0.5051, 0.], [5., -5., -1.]);
        let before = p(&g);
        let mut fluid = [0.; 2];
        g.step_coupled(floor, 1. / 60., |request| {
            let accepted = request.map(|j| j * fraction);
            for k in 0..2 {
                fluid[k] += accepted[k];
            }
            accepted
        });
        let after = p(&g);
        assert!((after[0] - before[0] + fluid[0]).abs() < 1e-14);
        assert!((after[2] - before[2] + fluid[1]).abs() < 1e-14);
        assert_eq!(fluid[0] > 0., fraction > 0.);
    }
}

#[test]
fn crossing_a_surface_at_deep_signed_elevation_requires_finite_work() {
    for depth in [10., 100., 1000., 10000.] {
        let r = 0.002_f64;
        let mut g = grain(r, [0., r.next_up(), 0.], [1., -4., 0.]);
        let floor = Ground {
            height: -depth,
            water_depth: depth,
            ..Default::default()
        };
        let mut requests = 0;
        g.step_coupled(floor, 1. / 60., |j| {
            requests += 1;
            j
        });
        assert!((1..64).contains(&requests), "at {depth}: {requests}");
        assert!(g.position[1] < -0.001);
    }
}

#[test]
fn partially_rejected_water_drag_preserves_support_at_the_shore() {
    let (s, c) = 30_f64.to_radians().sin_cos();
    let dt = 1. / 60.;
    for (r, speed) in [(0.018, 3.), (0.05, 4.), (0.095, 5.)] {
        for acceptance in [0., 0.25, 0.8, 1.] {
            for current in [0., speed * c, 5.5] {
                let mut g = grain(r, [0., r / c, 0.], [speed * c, -speed * s, 0.]);
                g.spin[2] = -speed / r;
                let floor = Ground {
                    height: -speed * s * dt,
                    normal: [s, c, 0.],
                    water_depth: 0.5,
                    water_velocity: [current, 0.],
                    ..Default::default()
                };
                g.step_coupled(floor, dt, |j| j.map(|x| x * acceptance));
                let gap = s * g.position[0] + c * g.position[1] - r;
                let vn = s * g.velocity[0] + c * g.velocity[1];
                assert!(
                    gap.abs() < 1e-12 && vn.abs() < 1e-11,
                    "r={r} accepted={acceptance} current={current} gap={gap} vn={vn}"
                );
            }
        }
    }
}

#[test]
fn wet_impact_uses_the_accepted_horizontal_trajectory() {
    for slope in [15_f64, 30.] {
        let (s, c) = slope.to_radians().sin_cos();
        for (r, vx, vy) in [
            (0.018, 6., -4.),
            (0.05, 6., -4.),
            (0.095, 8., -5.),
            (0.018, -5., -0.5),
        ] {
            for f in [0., 0.25, 0.8, 1.] {
                let mut g = grain(r, [0., (r + 0.005) / c, 0.], [vx, vy, 0.]);
                let dt = 1. / 30.;
                let ground = Ground {
                    height: -vx * dt * s / c,
                    normal: [s, c, 0.],
                    water_depth: 0.5,
                    ..Default::default()
                };
                // The reservoir can reject enough impulse that a receding
                // bed is never struck. Independently integrate the unconstrained
                // path at 122880 Hz and check whether it reaches the bed.
                let beta = 0.5 * 0.47 * 1000. * PI * r * r / g.mass();
                let gravity = G * (1. - 1000. * g.volume() / g.mass());
                let step = dt / 4096.;
                let (mut u, mut v) = (vx, vy);
                let mut clearance = 0.005_f64;
                let mut lowest = clearance;
                for _ in 0..4096 {
                    let um = u - 0.5 * step * f * beta * u.abs() * u;
                    let vm = v - 0.5 * step * (gravity + beta * v.abs() * v);
                    clearance += step * (s * um + c * vm);
                    lowest = lowest.min(clearance);
                    u -= step * f * beta * um.abs() * um;
                    v -= step * (gravity + beta * vm.abs() * vm);
                }
                g.step_coupled(ground, dt, |j| j.map(|x| x * f));
                let gap = s * g.position[0] + c * g.position[1] - r;
                assert!(
                    gap >= -1e-10,
                    "penetration r={r} slope={slope} vx={vx} f={f} gap={gap}"
                );
                if lowest > 0. {
                    assert_eq!(
                        g.spin, [0.; 3],
                        "false hit r={r} slope={slope} vx={vx} f={f} min={lowest}"
                    );
                    assert!(
                        (gap - clearance).abs() < 0.0005,
                        "r={r} slope={slope} vx={vx} f={f} {gap} vs {clearance}"
                    );
                } else {
                    assert!(
                        gap.abs() < 1e-10,
                        "r={r} slope={slope} vx={vx} f={f} gap={gap}"
                    );
                    assert!(g.spin[2].abs() > 1e-4);
                }
            }
        }
    }
}

#[test]
fn partially_accepted_drag_converges_to_the_quadratic_law() {
    for r in [0.018, 0.050, 0.095] {
        let mut g = grain(r, [0., 1., 0.], [8., 0., 0.]);
        let floor = Ground {
            water_depth: 2.,
            ..Default::default()
        };
        let beta = 0.5 * 0.47 * 1000. * PI * r * r / g.mass();
        let exact = 8. / (1. + 0.25 * beta * 8. * 0.1);
        for _ in 0..3 {
            g.step_coupled(floor, 1. / 30., |j| j.map(|x| x * 0.25));
        }
        assert!(
            (g.velocity[0] / exact - 1.).abs() < 0.02,
            "r={r} vx={} target={exact}",
            g.velocity[0]
        );
    }
}

#[test]
fn a_grazing_partial_cap_transfers_a_resolved_impulse() {
    for (r, wd, vx, vy, h) in [
        (0.095, 0.050, 10., -0.01, 1e-4),
        (0.095, 0.005, 5., -4., 0.005),
        (0.05, 0.003, 5., -4., 0.005),
    ] {
        let impulse = |hz: usize| {
            let mut g = grain(r, [0., r + wd + h, 0.], [vx, vy, 0.]);
            let floor = Ground {
                water_depth: wd,
                ..Default::default()
            };
            let mut jx = 0.;
            for _ in 0..hz / 30 {
                g.step_coupled(floor, 1. / hz as f64, |j| {
                    jx += j[0];
                    j
                });
            }
            jx
        };
        let fine = impulse(1920);
        assert!(fine > 0.);
        for hz in [30, 60, 120] {
            let coarse = impulse(hz);
            assert!(
                (coarse / fine - 1.).abs() < 0.05,
                "h={h} hz={hz} {coarse} vs {fine}"
            );
        }
    }
}

#[test]
fn a_rising_clast_cannot_extract_energy_from_a_static_waterline() {
    for (r, wd, v) in [
        (0.095, 0.095, 0.30),
        (0.095, 0.05, 0.4),
        (0.018, 0.018, 0.2),
    ] {
        let mut g = grain(r, [0., r, 0.], [0., v, 0.]);
        let floor = Ground {
            water_depth: wd,
            ..Default::default()
        };
        let energy = |g: &Grain| {
            let cap = (wd + r - g.position[1]) / r;
            let head = r * (1. - 0.25 * cap.powi(3) + cap.powi(4) / 16.);
            k(g) + G * (g.mass() * g.position[1] - 1000. * g.volume() * head)
        };
        let e0 = energy(&g);
        g.step_coupled(floor, 1. / 30., |j| j);
        assert!(
            energy(&g) <= e0 * (1. + 1e-10),
            "r={r} ratio={}",
            energy(&g) / e0
        );
    }
}

#[test]
fn departing_a_subprecision_film_makes_progress_past_contact() {
    let dt = 1. / 60.;
    for height in [0., -10., 60.] {
        let initial = grain(0.05, [0., height + 0.05, 0.], [1., 0.5, 0.]);
        let mut dry = initial;
        let mut bed = Ground {
            height,
            ..Ground::default()
        };
        dry.step_coupled(bed, dt, |j| j);
        for depth in [1e-16, 1e-15, 1e-14, 1e-13, 1e-12] {
            bed.water_depth = depth;
            let mut wet = initial;
            let mut exchanges = 0;
            wet.step_coupled(bed, dt, |j| {
                exchanges += 1;
                assert!(
                    exchanges < 128,
                    "film at {height} m, h={depth:e} m never cleared"
                );
                j
            });
            assert!((wet.position[1] - dry.position[1]).abs() < 2e-12);
            assert!((wet.velocity[1] - dry.velocity[1]).abs() < 2e-12);
        }
    }
}

#[test]
fn a_rejecting_reservoir_does_not_trap_a_near_tangent_in_impact_search() {
    let dt = 1. / 30.;
    let (s, c) = 30_f64.to_radians().sin_cos();
    for r in [0.018, 0.05, 0.095] {
        let base = grain(r, [0.; 3], [0.; 3]);
        let g = G * (1. - 1000. * base.volume() / base.mass());
        let drag = 0.5 * 1000. * 0.47 * PI * r * r / base.mass();
        let terminal = (g / drag).sqrt();
        for (clearance, shift) in [(1e-13, 0.), (1e-10, 0.), (0., 1e-5)] {
            let (s0, c0) = (30_f64 - shift).to_radians().sin_cos();
            let vx = terminal * c0 / s0;
            let mut clod = grain(r, [0., (r + clearance) / c, 0.], [vx, -terminal, 0.]);
            let bed = Ground {
                normal: [s, c, 0.],
                height: -vx * dt * s / c,
                water_depth: 1.,
                ..Ground::default()
            };
            let mut requests = 0;
            clod.step_coupled(bed, dt, |_| {
                requests += 1;
                assert!(
                    requests < 256,
                    "stalled at {clearance} with r={r} shift={shift}"
                );
                [0.; 2]
            });
            let gap = s * clod.position[0] + c * clod.position[1] - r;
            assert!((-1e-12..1e-6).contains(&gap), "{gap} m");
            assert!(clod.position[0] > 0.);
        }
    }
}

#[test]
fn supported_wet_displacement_speed_and_impulse_converge() {
    for r in [0.018, 0.05, 0.095] {
        for (angle, speed) in [(0_f64, 6.), (30., 6.), (30., -6.)] {
            let (s, c) = angle.to_radians().sin_cos();
            for acceptance in [0.25, 0.5, 1.] {
                let roll = |hz: usize| {
                    let mut clod = grain(r, [0., r / c, 0.], [speed * c, -speed * s, 0.]);
                    clod.spin[2] = -speed / r;
                    let dt = 1. / hz as f64;
                    let mut impulse = 0.;
                    for _ in 0..hz / 10 {
                        let x = clod.position[0] + dt * clod.velocity[0];
                        let bed = Ground {
                            height: -x * s / c,
                            normal: [s, c, 0.],
                            water_depth: 1.,
                            ..Ground::default()
                        };
                        clod.step_coupled(bed, dt, |j| {
                            impulse += acceptance * j[0];
                            j.map(|u| acceptance * u)
                        });
                    }
                    [clod.position[0], clod.velocity[0], impulse]
                };
                let fine = roll(7680);
                for hz in [30, 60, 120] {
                    let v = roll(hz);
                    for i in 0..3 {
                        assert!(
                            (v[i] / fine[i] - 1.).abs() < 0.012,
                            "hz={hz} angle={angle}, speed={speed}, r={r}, f={acceptance}: {v:?} vs {fine:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_current_outside_the_static_cone_cannot_settle_a_slow_clast() {
    let r = 0.095;
    for (material, angle, accept, u) in [
        (1, 0_f64, 1., 1.5),
        (1, 20., 1., 1.5),
        (1, 0., 0.25, 2.31),
        (3, 0., 1., 0.56),
        (3, 0., 0.25, 1.12),
    ] {
        let (s, c) = angle.to_radians().sin_cos();
        let run = |hz: usize| {
            let dt = 1. / hz as f64;
            let mut volumes = [0.; 4];
            volumes[material] = 4. / 3. * PI * r * r * r;
            let mut clod = Grain::new([0., r / c, 0.], [0.; 3], volumes);
            for _ in 0..hz {
                let x = clod.position[0] + dt * clod.velocity[0];
                let g = Ground {
                    height: -x * s / c,
                    normal: [s, c, 0.],
                    water_depth: 1.,
                    water_velocity: [u, 0.],
                    ..Ground::default()
                };
                assert!(
                    !clod.step_coupled(g, dt, |j| j.map(|v| v * accept)),
                    "settled at {hz} Hz, material={material} slope={angle} acceptance={accept}"
                );
            }
            [clod.velocity[0], clod.position[0]]
        };
        let reference = run(1920);
        for hz in [30, 60, 120] {
            let result = run(hz);
            for k in 0..2 {
                assert!(
                    result[k] > 0.01 && (result[k] / reference[k] - 1.).abs() < 0.02,
                    "{hz} Hz, material={material} slope={angle} acceptance={accept} {result:?} vs {reference:?}"
                );
            }
        }
    }
}

#[test]
fn grazing_impact_resolution_does_not_inject_normal_or_spin_impulse() {
    let r = 0.018;
    let (s, c) = 30_f64.to_radians().sin_cos();
    for (speed, flow) in [(10., 0.), (6., -5.)] {
        for dt in [1. / 120., 0.00015, 0.000016] {
            let evaluate = |gap| {
                let mut clod = grain(r, [0., (r + gap) / c, 0.], [speed, -speed * s / c, 0.]);
                let g = Ground {
                    height: -speed * dt * s / c,
                    normal: [s, c, 0.],
                    water_depth: 0.014,
                    water_velocity: [flow, 0.],
                    ..Ground::default()
                };
                clod.step_coupled(g, dt, |j| j);
                clod
            };
            let contact = evaluate(0.);
            let near = evaluate(1e-12);
            let vn = s * near.velocity[0] + c * near.velocity[1];
            assert!(vn.abs() < 1e-7, "phantom normal kick {vn} m/s");
            assert!(
                (near.spin[2] - contact.spin[2]).abs() < 0.003,
                "{speed} m/s, {dt} s, spin {} vs {}",
                near.spin[2],
                contact.spin[2]
            );
        }
    }
}
