//! Integrate exactly one complete stress stencil and compare two materials.
//! A coarse neighbour is displaced along the face as well as across it.
use oxel_soil::{self, Change, Face, G, Layer, snow};

const DX: f64 = 9. / 64.;
const DT: f64 = 1. / 120.;

fn fresh(depth: f64) -> snow::Snow {
    snow::Snow {
        depth,
        swe: depth * 0.15,
        temperature: -30.,
        ..Default::default()
    }
}
fn sand(s: snow::Snow) -> Layer {
    Layer {
        bed: s.bed,
        soil: [0., s.depth, 0., 0.],
        velocity: s.velocity,
        ..Default::default()
    }
}
fn xface() -> Face {
    Face {
        length: DX,
        distance: DX,
        normal: [1., 0.],
    }
}

fn initial(dx: f64, h: f64, split: f64, sample: impl Fn([f64; 2]) -> snow::Snow) -> [[f64; 2]; 2] {
    let a = fresh(h);
    let mut snow = a;
    let mut quartz = sand(a);
    let (mut d, mut e) = (Change::default(), Change::default());
    for normal in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
        let refine = normal[0] > 0. && split != 0.;
        let halves = if refine && dx > DX { 2 } else { 1 };
        for j in 0..halves {
            let distance = if refine { 1.5 * DX } else { dx };
            let length = dx / halves as f64;
            let bias = if refine {
                if j == 0 { split * DX } else { -split * DX }
            } else {
                0.
            };
            let offset = [distance * normal[0], distance * normal[1] + bias];
            let face = Face {
                distance,
                length,
                normal,
            };
            let b = sample(offset);
            let f = snow::flux_between(&a, &b, face, offset, DT);
            snow::add_force(&mut d, &a, &b, &f, true);
            let mut p = oxel_soil::flux_between(&quartz, &sand(b), face, offset, DT);
            // Only the pressure step is under test here.
            p.volume = 0.;
            oxel_soil::exchange(&quartz, &sand(b), p, 1., &mut e, &mut Change::default());
        }
    }
    snow::advance_resolved(&a, &mut snow, dx * dx, DT, d);
    oxel_soil::advance(&mut quartz, dx * dx, DT, e);
    [snow.velocity, quartz.velocity].map(|v| v.map(|val| val / DT))
}

#[test]
fn trapped_level_layer_cannot_launch_sideways_at_a_skew_sill() {
    for aperture in [0., 1e-12, 1e-10, 1e-6, 1e-3] {
        for split in [-0.5, 0., 0.5] {
            let got = initial(DX, 0.5, split, |[x, z]| {
                if x != 0. {
                    fresh(0.5)
                } else if z < 0. {
                    snow::Snow {
                        bed: 2.,
                        ..Default::default()
                    }
                } else {
                    snow::Snow {
                        bed: 0.5 - aperture,
                        ..fresh(1.)
                    }
                }
            });
            assert_eq!(got, [[0.; 2]; 2], "aperture {aperture}, split {split}");
        }
    }
}

#[test]
fn submerged_ramp_does_not_supply_a_second_free_surface_gradient() {
    for (angle, toe) in [(45_f64, 0.16), (60., 0.27)] {
        let rise = angle.to_radians().tan() * DX;
        let got = initial(DX, 0.05, 0., |[x, _]| {
            if x < 0. {
                snow::Snow {
                    bed: rise,
                    ..fresh(0.)
                }
            } else if x > 0. {
                snow::Snow {
                    bed: -rise,
                    ..fresh(toe)
                }
            } else {
                fresh(0.05)
            }
        });
        assert_eq!(got, [[0.; 2]; 2], "bed inclination {angle} degrees");
    }
}

#[test]
fn smooth_inclines_preserve_cross_slope_momentum_on_either_side_of_a_split() {
    for dx in [DX, 2. * DX] {
        for split in [-0.5, 0.5] {
            for (angle, h) in [
                (30_f64, 0.10),
                (45., 0.15),
                (45., 0.05),
                (60., 0.05),
                (60., 0.005),
                (85., 0.01),
                (40., 0.005),
            ] {
                let s = angle.to_radians().tan();
                for step in 0..72 {
                    let (z, x) = (step as f64 * 5.).to_radians().sin_cos();
                    let measured = initial(dx, h, split, |[a, b]| snow::Snow {
                        bed: -s * (x * a + z * b),
                        ..fresh(h)
                    });
                    for (i, (state, mu)) in measured
                        .into_iter()
                        .zip([fresh(h).rest_slope(), sand(fresh(h)).rest_slope()])
                        .enumerate()
                    {
                        let mut along = G * (s - mu).max(0.) / (1. + s * s);
                        // The mineral sheet also loses energy to bed impacts.
                        if i == 1 {
                            use oxel_soil::measured::{DIAMETER_M, QUARTZ_DENSITY, WALL_REBOUND};
                            let optical = 1.5 * sand(fresh(h)).mass_per_area()
                                / (DIAMETER_M * QUARTZ_DENSITY);
                            let drag =
                                (1. - WALL_REBOUND.powi(2)) * (-optical).exp() / (8. * DIAMETER_M);
                            along /= 1. + drag * DT * DT * along;
                        }
                        let error = (state[0] - along * x).hypot(state[1] - along * z);
                        assert!(
                            error < 1e-10,
                            "step {step} angle {angle}, h {h}, dx {dx} bias {split}, got {state:?} expected {along}*[{x},{z}]"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_moving_trace_cannot_drain_a_static_bank_or_stop_a_live_front() {
    for (h, u, v) in [(0.03, 0., 5.), (0.5, 2., 0.)] {
        let a = snow::Snow {
            velocity: [u, 0.],
            ..fresh(h)
        };
        let trial = |depth| {
            let b = snow::Snow {
                velocity: [v, 0.],
                ..fresh(depth)
            };
            let f = snow::flux_between(&a, &b, xface(), [DX, 0.], DT);
            let g = oxel_soil::flux(&sand(a), &sand(b), xface(), DT);
            [f.volume, g.volume]
        };
        for h in [1e-300, 1e-12] {
            for (a, b) in trial(0.).into_iter().zip(trial(h)) {
                assert!((a - b).abs() < 1e-13, "empty {a}, trace {h} gives {b}");
            }
        }
    }
}

#[test]
fn a_lower_pool_on_one_half_cannot_double_the_other_half_fall() {
    for eps in [0., 1e-15, 1e-12, 1e-3] {
        let got = initial(2. * DX, 0.05, 0.5, |[x, z]| {
            if x < 0. {
                snow::Snow {
                    bed: 40_f64.to_radians().tan() * (-x),
                    ..Default::default()
                }
            } else if x > 0. {
                snow::Snow {
                    bed: -1.,
                    ..fresh(if z > 0. { 1.05 - eps } else { 0. })
                }
            } else {
                fresh(0.05)
            }
        });
        assert_eq!(got, [[0.; 2]; 2], "lower pool change {eps}");
    }
}

#[test]
fn a_skew_buried_sill_cannot_move_a_level_surface() {
    for slope in [0., 26., 27.] {
        let axis: f64 = 80_f64.to_radians();
        let s = axis.tan();
        let h = 1.1;
        let at = |[x, z]: [f64; 2]| {
            let angle = 80_f64.to_radians();
            let distance = -x * angle.cos() - z * angle.sin();
            let bed = s * distance;
            let depth = h - bed + f64::to_radians(slope).tan() * distance;
            assert!(depth > 0.);
            snow::Snow {
                bed,
                ..fresh(depth)
            }
        };
        for bias in [0., -0.5, 0.5] {
            let got = initial(DX, h, bias, at);
            assert_eq!(got, [[0.; 2]; 2], "surface {slope} split {bias}");
        }
    }
}

#[test]
fn inclined_wedge_has_the_same_inertia_and_gradient_on_either_grid() {
    for dx in [DX, 2. * DX] {
        for az in [75_f64, 85.] {
            let (z, x) = az.to_radians().sin_cos();
            // All of it slides freely. A neighbour that stands would not push.
            let at = |[u, v]: [f64; 2]| snow::Snow {
                bed: -60_f64.to_radians().tan() * (x * u + z * v),
                velocity: [2., 0.],
                ..fresh(0.08 - 0.15 * u)
            };
            let uni = initial(dx, 0.08, 0., at);
            for bias in [0.5, -0.5] {
                let split = initial(dx, 0.08, bias, at);
                for (a, b) in uni.into_iter().flatten().zip(split.into_iter().flatten()) {
                    assert!(
                        (a - b).abs() < 1e-10,
                        "angle={az} pitch={dx} bias={bias} {uni:?} vs {split:?}"
                    );
                }
            }
        }
    }
}

fn skew_pressure(
    old: snow::Snow,
    mut next: snow::Snow,
    split: [f64; 2],
    gradient: [f64; 2],
) -> [f64; 2] {
    let mut d = Change::default();
    for normal in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
        let bias = if normal[0] > 0. {
            split[0]
        } else if normal[1] > 0. {
            split[1]
        } else {
            0.
        };
        let distance = if bias == 0. { DX } else { 1.5 * DX };
        let delta = [
            normal[0] * distance + normal[1] * bias * DX,
            normal[1] * distance + normal[0] * bias * DX,
        ];
        let other = snow::Snow {
            bed: -gradient[0] * delta[0] - gradient[1] * delta[1],
            ..old
        };
        let f = snow::flux_between(
            &old,
            &other,
            Face {
                normal,
                distance,
                length: DX,
            },
            delta,
            DT,
        );
        snow::add_force(&mut d, &old, &other, &f, true);
    }
    snow::advance_resolved(&old, &mut next, DX * DX, DT, d);
    next.velocity
}

#[test]
fn arriving_front_keeps_cross_slope_momentum_on_the_first_empty_cell() {
    for az in [75_f64, 80., 85.] {
        let (z, x) = az.to_radians().sin_cos();
        let old = snow::Snow::default();
        let arrived = snow::Snow {
            velocity: [2. * x, 2. * z],
            ..fresh(0.05)
        };
        let uniform = skew_pressure(old, arrived, [0.; 2], [x, z]);
        let split = skew_pressure(old, arrived, [-0.5, 0.], [x, z]);
        assert_eq!(uniform, split, "angle {az}");
    }
}

#[test]
fn inclined_sheet_at_two_skewed_edges_matches_a_uniform_grid() {
    for angle in [30_f64, 45., 60., 80.] {
        let s = angle.to_radians().tan();
        for h in [0.05, 0.10, 0.3] {
            let old = fresh(h);
            for i in 0..72 {
                let (z, x) = (i as f64 * 5.).to_radians().sin_cos();
                let target = skew_pressure(old, old, [0.; 2], [x * s, z * s]);
                for bias in [[-0.5, -0.5], [-0.5, 0.5], [0.5, 0.5], [0.5, -0.5]] {
                    let got = skew_pressure(old, old, bias, [x * s, z * s]);
                    assert!(
                        (got[0] - target[0]).hypot(got[1] - target[1]) < 1e-11,
                        "pitch={angle}, az={}, h={h} bias={bias:?} {target:?} vs {got:?}",
                        5 * i
                    );
                }
            }
        }
    }
}

#[test]
fn arrest_uses_the_inclined_momentum_and_is_continuous_through_zero() {
    let s = 60_f64.to_radians().tan();
    let old = snow::Snow {
        grain: 1.2e-3,
        ..fresh(0.5)
    };
    let [rests, slides] = [old.rest_slope(), 28_f64.to_radians().tan()];
    for v in [-0.185, -0.18499, -0.17, -0.09, -0.025, 0.1] {
        let old = snow::Snow {
            velocity: [v, 0.],
            ..old
        };
        let drive = v * (1. + s * s) + DT * G * s;
        // It loses its hold on the way to the speed that carries it 20 cm up.
        let f = v * v / (0.2 * G);
        let mu = rests + (slides - rests) * f * (3. - 2. * f.sqrt());
        let expected = drive.signum() * (drive.abs() - G * mu * DT).max(0.) / (1. + s * s);
        let got = skew_pressure(old, old, [0.; 2], [s, 0.]);
        assert!(
            (got[0] - expected).abs() < 1e-12,
            "v0={v} got {got:?} want {expected}"
        );
    }
}
