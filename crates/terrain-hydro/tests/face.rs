fn face(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    let [zl, hl, u] = left;
    let [zr, hr, v] = right;
    let f = terrain_hydro::face(zl, hl, u, zr, hr, v);
    [f.flux, f.left, f.right]
}

#[test]
fn lake_at_rest_with_a_dry_bank_and_submerged_steps() {
    for z in [-1.0, 0.0, 0.1, 0.2, 0.3, 0.75] {
        let h = f64::max(0.0, 0.3 - z);
        for f in face([0.1, 0.2, 0.0], [z, h, 0.0]) {
            assert!(f.abs() < 1e-14, "water level step {z} moved at {f}");
        }
    }
}

#[test]
fn uniform_flow_carries_exactly_the_donor_momentum() {
    for u in [-3.0, -0.75, 0.0, 0.1, 2.5] {
        let a = [0.1, 0.2, u];
        let [q, dl, dr] = face(a, a);
        assert!((q - 0.2 * u).abs() < 1e-14);
        assert!((dl + q * u).abs() < 1e-14);
        assert!((dr - q * u).abs() < 1e-14);
    }
}

#[test]
fn mirrored_interfaces_match_even_at_a_flood_front() {
    for [z, h, u] in [[0.0, 0.0, 0.0], [0.07, 0.28, -1.0], [-0.09, 0.02, 2.7]] {
        let [q, dl, dr] = face([0.1, 0.33, 0.5], [z, h, u]);
        let [qm, dlm, drm] = face([z, h, -u], [0.1, 0.33, -0.5]);
        if h == 0.0 {
            assert!(q > 0.0);
        }
        assert!((q + qm).abs() < 1e-14);
        assert!((dl + drm).abs() < 1e-14);
        assert!((dr + dlm).abs() < 1e-14);
    }
}

#[test]
fn an_expanding_wet_front_cannot_impart_reverse_momentum_to_a_dry_cell() {
    let g = 9.81_f64;
    let c = g.sqrt();
    for u in [-3.0 * c, -c, 0.0, 0.5 * c, c, 2.0 * c] {
        let [q, l, r] = face([0.0, 1.0, u], [0.0, 0.0, -100.0]);
        assert!(q >= 0.0 && r >= 0.0, "q={q} right momentum={r}");
        assert_eq!([q, l, r], face([0.0, 1.0, u], [0.0, 0.0, 10.0]));
        assert!((l + r - 0.5 * g).abs() < 1e-13);
        if u <= -2.0 * c {
            assert_eq!((q, r), (0.0, 0.0));
        }
        if u >= c {
            assert_eq!((q, r), (u, u * u + 0.5 * g));
        }
        if (-2.0 * c..c).contains(&u) {
            let cf = (u + 2.0 * c) / 3.0;
            assert!((q - cf.powi(3) / g).abs() < 1e-13);
            assert!((r - 1.5 * cf.powi(4) / g).abs() < 1e-13);
        }
    }
}

#[test]
fn dam_break_and_supercritical_upwind_have_signed_pressure() {
    let g = 9.81;
    let [q, l, r] = face([0.0, 0.3, 0.0], [0.0, 0.1, 0.0]);
    assert!(q > 0.0 && l > 0.0 && r > 0.0);
    assert!((l + r - 0.5 * g * (0.09 - 0.01)).abs() < 1e-14);
    for dir in [1.0, -1.0] {
        let [q, l, r] = face([0.0, 0.3, 4.0 * dir], [0.0, 0.1, 5.0 * dir]);
        let (h, u) = if dir > 0.0 { (0.3, 4.0) } else { (0.1, -5.0) };
        let f = h * u * u + 0.5 * g * h * h;
        assert!((q - h * u).abs() < 1e-14);
        assert!((l + f - 0.5 * g * 0.09).abs() < 1e-14);
        assert!((r - f + 0.5 * g * 0.01).abs() < 1e-14);
    }
}

#[test]
fn diverging_water_does_not_pull_on_a_wall() {
    for h in [0.02_f64, 0.2, 1.4] {
        let c = (9.81 * h).sqrt();
        for multiple in [0.25, 0.65, 1., 1.75, 2., 3.] {
            let u = multiple * c;
            let [q, _, right] = face([0., h, -u], [0., h, u]);
            let p = 0.5 * 9.81 * h * h;
            let exact = p * (1. - 0.5 * multiple).max(0.).powi(4);
            assert_eq!(q, 0.);
            assert!((right + p - exact).abs() < 1e-13);
        }
    }
}

#[test]
fn a_receding_column_does_not_pull_back_the_newly_wetted_front() {
    for (a, u, b, v) in [
        (1., -4., 0.001, 1.),
        (1., -2., 0.05, 2.),
        (1.5, -4., 0.05, 2.),
    ] {
        let [q, l, r] = face([0., a, u], [0., b, v]);
        let m = r + 4.905 * b * b;
        assert!(m >= 0., "tensile momentum flux {m} at {a},{u},{b},{v}");
        assert!((m + l - 4.905 * a * a).abs() < 1e-13);
        let [qm, lm, rm] = face([0., b, -v], [0., a, -u]);
        assert!((q + qm).abs() + (l + rm).abs() + (r + lm).abs() < 1e-12);
    }
}

#[test]
fn colliding_streams_meet_at_the_rankine_hugoniot_depth() {
    let g = 9.81_f64;
    for h in [1e-12_f64, 0.002, 0.15, 2.] {
        for factor in [1.00001, 1.1, 2., 10., 1e6] {
            let hs = h * factor;
            let u = (hs - h) * (0.5 * g * (1. / hs + 1. / h)).sqrt();
            let [q, l, r] = face([0., h, u], [0., h, -u]);
            let delta = 0.5 * g * (hs * hs - h * h);
            assert_eq!(q, 0.);
            assert!(
                (r - delta).abs() < 1e-10 * delta && l == -r,
                "h={h},hs={hs},p={r},expected={delta}"
            );
        }
    }
}

#[test]
fn wet_dam_approaches_the_ritter_flux_as_the_film_thins() {
    for u in [-4., -0.6, 0., 1., 4.] {
        let [q, l, r] = face([0., 1., u], [0., 0., 0.]);
        for b in [1e-8, 1e-14, 1e-50] {
            let [qf, lf, rf] = face([0., 1., u], [0., b, 0.]);
            assert!((qf - q).abs() + (lf - l).abs() + (rf - r).abs() < 1e-12);
        }
    }
}

// Extreme receding thin-film wet front where both nonlinear shocks move left.
#[test]
fn receding_thin_shocks_sample_the_correct_upwind_side() {
    let a = 9.510660263337409e-129;
    let b = 3.6121011076783404e-160;
    let u = 1.8908406196753704e-127;
    let v = -5.5;
    for (lo, hi, sign) in [
        ([0., a, u], [0., b, v], 1.),
        ([0., b, -v], [0., a, -u], -1.),
    ] {
        let [q, l, r] = face(lo, hi);
        assert_eq!(q, sign * b * v);
        assert_eq!(
            l,
            -b * (v * v + 0.5 * 9.81 * b) + 0.5 * 9.81 * lo[1] * lo[1]
        );
        assert_eq!(r, b * (v * v + 0.5 * 9.81 * b) - 0.5 * 9.81 * hi[1] * hi[1]);
    }
}

#[test]
fn vacuum_and_thin_collisions_never_request_unbounded_donor_speeds() {
    let depths = [
        0.,
        f64::from_bits(1),
        1e-320,
        1e-306,
        1e-270,
        1e-195,
        1e-165,
        1e-140,
        1e-91,
        1e-65,
        1e-40,
        1e-25,
        1e-16,
        1e-10,
        1e-4,
        0.05,
        1.,
    ];
    for a in depths {
        for b in depths {
            for u in [-5.5, -0.001, 0., 1e-120, 0.2, 5.5] {
                for v in [-5.5, -1e-90, 0., 1e-90, 0.02, 5.5] {
                    let [q, l, r] = face([0., a, u], [0., b, v]);
                    let [p, m, n] = face([0., b, -v], [0., a, -u]);
                    let c = (9.81 * a.max(b)).sqrt();
                    let limit = 2. * (u.abs() + v.abs() + 2. * c);
                    assert!(q.is_finite() && l.is_finite() && r.is_finite());
                    assert!(
                        q <= a * limit && q >= -b * limit,
                        "q={q:e}, h={a:e} {b:e}, u={u:e} {v:e}"
                    );
                    let tol = 1e-12 * a.max(b) + f64::from_bits(4);
                    assert!((p + q).abs() <= tol && (l + n).abs() <= tol && (r + m).abs() <= tol);
                }
            }
        }
    }
}

#[test]
fn subnormal_waves_keep_their_exact_direction() {
    // Signs and end states from 100-digit shock/rarefaction matching.
    let s = f64::from_bits(1);
    for (a, u, b, v, reference) in [
        (s, 5.15, 3. * s, -3., -9. * s),
        (5e-162, 0., s, -4.95, 2.233e-244),
        (8e-162, 0., 3. * s, -4.62, -14. * s),
    ] {
        let q = face([0., a, u], [0., b, v])[0];
        let mirror = face([0., b, -v], [0., a, -u])[0];
        assert_eq!(q, -mirror);
        assert!(
            (q - reference).abs() <= reference.abs() * 5e-4,
            "q={q:e} vs {reference:e}"
        );
    }
}

#[test]
fn equal_depth_shock_retains_a_small_mean_drift() {
    let u = 1.1e-11;
    let v = -1.09999e-11;
    let q = face([0., 1., u], [0., 1., v])[0];
    assert!((q - 0.5 * (u + v)).abs() < 1e-25, "q={q:e}");
}

#[test]
fn weak_wave_acceleration_matches_prescribed_riemann_states() {
    let g = 9.81;
    // Start from the exact intermediate state. Build incoming velocities
    // independently with the shock jump in depth or a fan invariant.
    for c in [0.1_f64, 1., 3.] {
        for i in -20..=26 {
            for j in -20..=26 {
                let h = c * c / g;
                let side = |index: i32| {
                    let c0 = c / (1. + index as f64 * 0.001);
                    let a = c0 * c0 / g;
                    let jump = if a < h {
                        (h - a) * (0.5 * g * (1. / h + 1. / a)).sqrt()
                    } else {
                        2. * (c - c0)
                    };
                    (a, jump)
                };
                let (a, l) = side(i);
                let (b, r) = side(j);
                for u in [-0.96 * c, -0.4 * c, 0., 0.4 * c, 0.96 * c] {
                    let f = terrain_hydro::face(0., a, u + l, 0., b, u - r);
                    let expected = h * (u * u + 0.5 * c * c);
                    assert!(
                        (f.flux - h * u).abs() < 2e-13 * h * c,
                        "{i} {j} {c} {u} {:?}",
                        f
                    );
                    let err = (f.right + 0.5 * g * b * b - expected) / (h * c * c);
                    assert!(
                        err.abs() < 2e-13,
                        "{i} {j} {c} {u}, scaled momentum error {err:e}"
                    );
                    assert!((0.5 * g * a * a - f.left - expected).abs() < 2e-13 * h * c * c);
                }
            }
        }
    }
}
