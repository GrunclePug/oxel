//! Regressions for pressure, partial openings and non-conforming cell faces.
use terrain_soil::native::*;

fn sand(h: f64) -> Layer {
    Layer {
        soil: [0., h, 0., 0.],
        ..Default::default()
    }
}
fn face(dx: f64) -> Face {
    Face {
        normal: [1., 0.],
        length: dx,
        distance: dx,
    }
}
fn change(outgoing: f64) -> Change {
    let mut delta = Change::default();
    delta.outgoing = outgoing;
    delta
}

#[test]
fn advecting_a_uniform_sheet_preserves_the_gravity_source() {
    for hz in [60, 120, 240] {
        for preload in [0., 70000.] {
            let (dt, dx) = (1. / hz as f64, 0.125);
            let mut cell = Layer {
                velocity: [2., 0.],
                confinement: preload,
                ..sand(0.2)
            };
            for _ in 0..hz / 2 {
                let up = Layer { bed: dx, ..cell };
                let down = Layer { bed: -dx, ..cell };
                let incoming = flux(&up, &cell, face(dx), dt);
                let outgoing = flux(&cell, &down, face(dx), dt);
                let mut d = change(outgoing.volume);
                let scale = d.factor(&cell, dx * dx);
                exchange(&up, &cell, incoming, scale, &mut Change::default(), &mut d);
                exchange(
                    &cell,
                    &down,
                    outgoing,
                    scale,
                    &mut d,
                    &mut Change::default(),
                );
                advance(&mut cell, dx * dx, dt, d);
            }
            // The height chart stores horizontal velocity. A 45 degree
            // slide accelerates at g(sin θ - μ cos θ) along the surface,
            // with another factor of cos θ to project back to X.
            let (sin, cos) = 45_f64.to_radians().sin_cos();
            let expected = 2. + 0.5 * G * (sin - FLOWING_SAND * cos) * cos;
            assert!(
                (cell.velocity[0] - expected).abs() < 1e-10,
                "{hz} Hz {preload} Pa: {:?}",
                cell.velocity
            );
        }
    }
}
#[test]
fn unloading_a_confined_bed_relaxes_the_contact_network_at_rest() {
    let mut a = Layer {
        confinement: 70000.,
        ..sand(0.2)
    };
    for _ in 0..120 {
        advance(&mut a, 1., 1. / 120., Change::default());
    }
    assert!(a.confinement < 70000. / 100.);
    assert_eq!(a.velocity, [0.; 2]);
}

#[test]
fn a_bank_that_only_a_fading_load_holds_up_is_not_at_rest() {
    let (dt, dx) = (1. / 60., 9. / 64.);
    let step = |slope: f64, load: f64| {
        let mut a = Layer {
            confinement: load,
            ..sand(0.5)
        };
        let mut d = Change::default();
        for normal in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
            let b = sand(0.5 - slope * dx * normal[0]);
            let f = flux(&a, &b, Face { normal, ..face(dx) }, dt);
            exchange(&a, &b, f, 0., &mut d, &mut Change::default());
        }
        let rests = advance(&mut a, dx * dx, dt, d);
        (rests, a.velocity == [0.; 2])
    };
    let repose = sand(0.5).rest_slope();
    // A pressed column pushes less to the side, which hides a steep bank.
    assert_eq!(step(1.05 * repose, 0.), (false, false));
    assert_eq!(step(1.05 * repose, 70_000.), (false, true));
    assert_eq!(step(0.95 * repose, 70_000.), (true, true));
    assert_eq!(step(0.95 * repose, 0.), (true, true));
}

#[test]
fn a_micrometre_of_overtopping_cannot_launch_the_entire_trapped_layer() {
    let (dt, dx) = (1. / 120., 0.125);
    for over in [0., 1e-12, 1e-9, 1e-6] {
        let mut a = sand(0.999 + over);
        let high = Layer {
            bed: 0.999,
            ..sand(1.)
        };
        let ridge = Layer {
            bed: 0.999,
            ..Layer::default()
        };
        let left = flux(&high, &a, face(dx), dt);
        let right = flux(&a, &ridge, face(dx), dt);
        let mut d = change(right.volume.max(0.));
        exchange(&high, &a, left, 1., &mut Change::default(), &mut d);
        exchange(&a, &ridge, right, 1., &mut d, &mut Change::default());
        advance(&mut a, dx * dx, dt, d);
        assert_eq!(a.velocity, [0.; 2], "over={over}");
    }
}
fn half_wall(angle: f64, hz: usize) -> f64 {
    let dx = 0.25;
    let dt = 1. / hz as f64;
    let slope = angle.to_radians().tan();
    let left = Layer {
        bed: dx * slope,
        ..sand(0.2)
    };
    let next = Layer {
        bed: -0.75 * dx * slope,
        ..sand(0.2)
    };
    let wall = Layer {
        bed: 5.,
        ..Layer::default()
    };
    let mut layer = sand(0.2);
    let split = Face {
        length: dx * 0.5,
        distance: 0.75 * dx,
        ..face(dx)
    };
    for _ in 0..hz / 2 {
        let a = flux(&left, &layer, face(dx), dt);
        let b = flux_between(&layer, &next, split, [dx * 0.75, dx * 0.25], dt);
        let c = flux_between(&layer, &wall, split, [dx * 0.75, -dx * 0.25], dt);
        let mut d = change(b.volume.max(0.) + c.volume.max(0.));
        let scale = d.factor(&layer, dx * dx);
        exchange(&left, &layer, a, 1., &mut Change::default(), &mut d);
        exchange(&layer, &next, b, scale, &mut d, &mut Change::default());
        exchange(&layer, &wall, c, scale, &mut d, &mut Change::default());
        let mut next = layer;
        advance(&mut next, dx * dx, dt, d);
        layer.velocity = next.velocity;
    }
    layer.velocity[0]
}
#[test]
fn split_face_reaction_resolves_in_physical_time() {
    for angle in [60., 75.] {
        let a = half_wall(angle, 60);
        let b = half_wall(angle, 240);
        assert!(
            a > 0. && (a / b - 1.).abs() < 0.1,
            "angle {angle}: {a} vs {b}"
        );
    }
}

#[test]
fn flat_pressure_uses_one_common_force_on_each_half_face() {
    let dx = 0.125;
    let dt = 1. / 120.;
    let empty = Layer::default();
    let mut a = sand(4.);
    let mut b = [sand(0.5); 2];
    let coarse = face(2. * dx);
    let split = Face {
        distance: 1.5 * dx,
        ..face(dx)
    };
    let left = flux(&empty, &a, coarse, dt);
    let right = flux(&b[0], &empty, face(dx), dt);
    let ab = [1., -1.].map(|s| flux_between(&a, &b[0], split, [dx * 1.5, s * 0.5 * dx], dt));
    let mut d = change(-left.volume + ab[0].volume + ab[1].volume);
    let scale = d.factor(&a, 4. * dx * dx);
    exchange(&empty, &a, left, scale, &mut Change::default(), &mut d);
    for (i, cell) in b.iter_mut().enumerate() {
        let mut delta = change(right.volume);
        exchange(&a, cell, ab[i], scale, &mut d, &mut delta);
        exchange(cell, &empty, right, 1., &mut delta, &mut Change::default());
        for sign in [-1., 1.] {
            let face = Face {
                normal: [0., sign],
                ..face(dx)
            };
            let f = flux(cell, cell, face, dt);
            exchange(cell, cell, f, 1., &mut delta, &mut Change::default());
        }
        advance(cell, dx * dx, dt, delta);
        assert!(
            cell.velocity[1].abs() < 1e-13,
            "spurious transverse acceleration {:?}",
            cell.velocity
        );
        assert!(cell.velocity[0] > 0.);
    }
    for sign in [-1., 1.] {
        let f = flux(
            &a,
            &a,
            Face {
                normal: [0., sign],
                ..coarse
            },
            dt,
        );
        exchange(&a, &a, f, 1., &mut d, &mut Change::default());
    }
    advance(&mut a, 4. * dx * dx, dt, d);
    assert!(a.velocity[0] < 0., "wrong-sign reaction {:?}", a.velocity);
}

#[test]
fn cross_slope_mass_matrix_cannot_unlock_a_closed_face() {
    // A steep pressure gradient parallel to a closed wall next to a
    // shallower patch. Off-diagonal inertia must preserve no-through.
    let (dx, dt) = (0.125, 1. / 120.);
    for angle in [0_f64, 0.7, -1.3] {
        let n = [angle.cos(), angle.sin()];
        let t = [-n[1], n[0]];
        let mut a = sand(0.4);
        let wall = Layer {
            bed: 2.,
            ..Default::default()
        };
        let mut delta = Change::default();
        for (normal, other) in [
            (n, wall),
            (
                n.map(|s| -s),
                Layer {
                    bed: 0.1,
                    ..sand(0.30)
                },
            ),
            (t, sand(0.1)),
            (t.map(|s| -s), sand(0.7)),
        ] {
            let f = flux(&a, &other, Face { normal, ..face(dx) }, dt);
            exchange(&a, &other, f, 1., &mut delta, &mut Change::default());
        }
        advance(&mut a, dx * dx, dt, delta);
        let outward = a.velocity[0] * n[0] + a.velocity[1] * n[1];
        let along = a.velocity[0] * t[0] + a.velocity[1] * t[1];
        assert!(outward <= 1e-14, "{angle}: {outward} m/s into wall");
        assert!(along > 0., "{angle}: {along} m/s stalled");
    }
}
#[test]
fn resting_confinement_reaches_a_representable_zero() {
    let mut a = Layer {
        confinement: 70_000.,
        ..sand(0.2)
    };
    for _ in 0..1200 {
        advance(&mut a, 1., 1. / 120., Change::default());
    }
    assert_eq!(a.confinement, 0.);
    assert_eq!(a.soil, sand(0.2).soil);
}

#[test]
fn a_subcritical_incline_does_not_amplify_roundoff_into_a_slide() {
    let dx = 9. / 64.;
    let dt = 1. / 60.;
    let downhill = 29_f64.to_radians().tan() * dx;
    let mut cells = std::array::from_fn::<_, 20, _>(|i| Layer {
        bed: -(i as f64) * downhill,
        ..sand(0.3)
    });
    cells[0].velocity[0] = 1e-100;
    let mut volume = 0.;
    for _ in 0..120 {
        let mut change = [Change::default(); 20];
        for (i, pair) in cells.windows(2).enumerate() {
            let flux = flux(&pair[0], &pair[1], face(dx), dt);
            volume += flux.volume.abs();
            let (a, b) = change.split_at_mut(i + 1);
            exchange(&pair[0], &pair[1], flux, 1., &mut a[i], &mut b[0]);
        }
        for (c, d) in cells.iter_mut().zip(change) {
            advance(c, dx * dx, dt, d);
        }
    }
    assert!(volume < 1e-90, "{volume} m^3");
    assert!(cells.iter().all(|c| c.velocity == [0.; 2]));
}

#[test]
fn a_confined_level_surface_balances_over_variable_bedrock() {
    let dx = 9. / 64.;
    for bed in [0., dx, 2. * dx, -2. * dx] {
        let a = Layer {
            confinement: 50000.,
            ..sand(1.)
        };
        let b = Layer {
            bed,
            confinement: 50000.,
            ..sand(1. - bed)
        };
        let f = flux(&a, &b, face(dx), 1. / 60.);
        assert_eq!(f.force_a, [0.; 2]);
        assert_eq!(f.force_b, [0.; 2]);
        assert_eq!(f.volume, 0.);
    }
}

#[test]
fn an_unsupported_drop_cannot_push_a_thin_bench_sideways() {
    let dx = 9. / 64.;
    let a = sand(0.05);
    for deep in [0., 0.2, 2., 200.] {
        let floor = Layer {
            bed: -deep,
            ..Default::default()
        };
        let f = flux(&a, &floor, face(dx), 1. / 120.);
        let expect = 0.5 * G * dx * a.mass_per_area() * a.depth();
        assert!(
            (f.force_a[0] - expect).abs() < 1e-12,
            "drop={deep} m, {f:?}"
        );
    }
}

#[test]
fn advancing_a_skew_face_reproduces_the_uniform_grid_for_an_affine_surface() {
    let dx = 0.125;
    let dt = 1. / 120.;
    for (slope, u) in [
        ([0.55, 0.], [0., 0.]),
        ([0., 0.53], [0., 0.5]),
        ([0.78, 0.], [1., 0.]),
        ([0.44, 0.76], [0.7, 1.3]),
    ] {
        let step = |t: f64| {
            let mut c = Layer {
                velocity: u,
                ..sand(1.)
            };
            let mut d = Change::default();
            for (n, k, bias) in [
                ([1., 0.], if t == 0. { 1. } else { 1.5 }, t),
                ([-1., 0.], 1., 0.),
                ([0., 1.], 1., 0.),
                ([0., -1.], 1., 0.),
            ] {
                let delta = [dx * n[0] * k, dx * (n[1] * k + bias)];
                let b = sand(1. - slope[0] * delta[0] - slope[1] * delta[1]);
                let mut f = flux_between(
                    &c,
                    &b,
                    Face {
                        normal: n,
                        length: dx,
                        distance: k * dx,
                    },
                    delta,
                    dt,
                );
                // Isolate the pressure source. A trace influx triggers the
                // same full update that would be used on an active front.
                f.volume = if n[0] < 0. { -1e-18 } else { 0. };
                exchange(&c, &b, f, 1., &mut d, &mut Change::default());
            }
            advance(&mut c, dx * dx, dt, d);
            c.velocity
        };
        let reference = step(0.);
        for t in [-0.5, 0.5] {
            let v = step(t);
            for k in 0..2 {
                assert!(
                    (v[k] - reference[k]).abs() < 1e-14,
                    "{slope:?} {t}: {v:?} vs {reference:?}"
                );
            }
        }
    }
}

#[test]
fn the_lower_bench_cannot_supply_pressure_across_an_air_gap() {
    let dx = 9. / 64.;
    let dt = 1. / 120.;
    for h in [0., 0.00001, 0.005, 0.05, 0.1] {
        for drop in [0.2, 2., 20., 200.] {
            let mut edge = sand(0.05);
            let upper = edge;
            let lower = Layer {
                bed: -drop,
                ..sand(h)
            };
            let mut d = Change::default();
            let left = flux(&upper, &edge, face(dx), dt);
            let right = flux(&edge, &lower, face(dx), dt);
            exchange(&upper, &edge, left, 1., &mut Change::default(), &mut d);
            exchange(&edge, &lower, right, 1., &mut d, &mut Change::default());
            advance(&mut edge, dx * dx, dt, d);
            assert_eq!(edge.velocity, [0.; 2], "lower h={h}, cliff={drop}");
            assert!(
                (right.force_a[0] - G * 0.5 * dx * upper.mass_per_area() * upper.depth()).abs()
                    < 1e-12
            );
        }
    }
}

#[test]
fn open_side_vertical_inertia_does_not_depend_on_a_wall_and_skew_face() {
    let dx = 0.125;
    let dt = 1. / 120.;
    let slope = 38_f64.to_radians().tan();
    for along in [true, false] {
        let initial = if along { [0.5, 0.] } else { [0., 0.5] };
        let run = |bias: f64| {
            let mut c = Layer {
                velocity: initial,
                ..sand(1.)
            };
            let mut d = Change::default();
            for n in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
                let wall = if along { n[1] < 0. } else { n[0] < 0. };
                let skew = n[0] > 0. && bias != 0.;
                let dist = if skew { 1.5 * dx } else { dx };
                let delta = [n[0] * dist, n[1] * dist + if skew { bias * dx } else { 0. }];
                let h = 1. - slope * delta[if along { 0 } else { 1 }];
                let other = if wall {
                    Layer {
                        bed: 5.,
                        ..Default::default()
                    }
                } else {
                    sand(h)
                };
                let mut f = flux_between(
                    &c,
                    &other,
                    Face {
                        normal: n,
                        length: dx,
                        distance: dist,
                    },
                    delta,
                    dt,
                );
                f.volume = 0.;
                exchange(&c, &other, f, 1., &mut d, &mut Change::default());
            }
            advance(&mut c, dx * dx, dt, d);
            c.velocity
        };
        for bias in [-0.5, 0.5] {
            let a = run(0.);
            let b = run(bias);
            assert!(
                (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-12,
                "along={along}: {a:?} vs {b:?}"
            );
        }
    }
}

#[test]
fn inclined_plane_horizontal_acceleration_is_projected_at_all_angles() {
    let dt = 1. / 240.;
    let dx = 9. / 64.;
    for angle in [35_f64, 45., 60., 75., 85.] {
        let (s, c) = angle.to_radians().sin_cos();
        for depth in [0.05, 0.5] {
            let mut center = Layer {
                velocity: [1., 0.],
                ..sand(depth)
            };
            let mut d = Change::default();
            for sign in [-1., 1.] {
                let other = Layer {
                    bed: -sign * dx * s / c,
                    ..center
                };
                let mut f = flux(
                    &center,
                    &other,
                    Face {
                        normal: [sign, 0.],
                        ..face(dx)
                    },
                    dt,
                );
                f.volume = 0.;
                exchange(&center, &other, f, 1., &mut d, &mut Change::default());
            }
            advance(&mut center, dx * dx, dt, d);
            let ax = (center.velocity[0] - 1.) / dt;
            let exact = G * (s - FLOWING_SAND * c) * c;
            // Sparse surface impacts slightly slow the shallower bed.
            assert!(
                (ax - exact).abs() < 5e-4,
                "{angle} deg {depth} m: {ax} vs {exact}"
            );
        }
    }
}

fn stepped_bed(
    depth: f64,
    velocity: [f64; 2],
    slope: f64,
    drop: f64,
    floor: f64,
    dry_uphill: bool,
) -> ([f64; 2], Flux) {
    let dx = 9. / 64.;
    let dt = 1. / 120.;
    let mut c = Layer {
        bed: 0.,
        velocity,
        ..sand(depth)
    };
    let mut d = Change::default();
    let mut edge = Flux::default();
    for n in [[-1., 0.], [1., 0.], [0., -1.], [0., 1.]] {
        let other = if n[0] < 0. {
            Layer {
                bed: slope * dx,
                ..sand(if dry_uphill { 0. } else { depth })
            }
        } else if n[0] > 0. {
            Layer {
                bed: -drop,
                velocity: [-0.19 * floor, 0.],
                ..sand(floor)
            }
        } else {
            c
        };
        let f = flux(
            &c,
            &other,
            Face {
                normal: n,
                ..face(dx)
            },
            dt,
        );
        if n[0] > 0. {
            edge = f;
        }
        exchange(&c, &other, f, 1., &mut d, &mut Change::default());
    }
    advance(&mut c, dx * dx, dt, d);
    (c.velocity, edge)
}

#[test]
fn a_distant_pile_cannot_choke_a_spill_or_slow_a_moving_bench() {
    let dx = 9. / 64.;
    for (depth, speed, slope, confined) in [
        (0.05, 1., 0., false),
        (0.05, 0., 1., false),
        (0.2, 0., 0., true),
    ] {
        let state = |h| {
            let (v, f) = stepped_bed(depth, [speed, 0.], slope, 20., h, false);
            let contact = if confined {
                let a = Layer {
                    confinement: 50000.,
                    ..sand(depth)
                };
                let other = Layer {
                    bed: -20.,
                    ..sand(h)
                };
                flux(&a, &other, face(dx), 1. / 120.)
            } else {
                f
            };
            [v[0], contact.volume, contact.force_a[0]]
        };
        let empty = state(0.);
        for h in [0.01, 0.05, 0.1, 0.5, 5.] {
            assert_eq!(state(h), empty);
        }
    }
}

#[test]
fn a_thin_stream_follows_the_incline_even_with_bare_rock_above() {
    for angle in [25_f64, 35., 45., 60., 85.] {
        let slope = angle.to_radians().tan();
        let (v, _) = stepped_bed(0.05, [0., 0.], slope, slope * (9. / 64.), 0.05, true);
        assert_eq!(v[0] > 0., angle > 33., "{angle} deg: {v:?}");
    }
}

#[test]
fn skew_offsets_do_not_break_continuity_of_a_thin_stream() {
    let dx = 0.125;
    for (angle, h, wall) in [(38_f64, 0.05, true), (45., 0.1, false)] {
        let slope = angle.to_radians().tan();
        let measure = |bias| {
            let mut c = Layer {
                velocity: [0., 0.5],
                ..sand(h)
            };
            let mut d = Change::default();
            for normal in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
                let skew = normal[0] > 0. && bias != 0.;
                let distance = if skew { 1.5 * dx } else { dx };
                let delta = [
                    normal[0] * distance,
                    normal[1] * distance + if skew { bias * dx } else { 0. },
                ];
                let other = if wall && normal[0] < 0. {
                    Layer {
                        bed: 5.,
                        ..Default::default()
                    }
                } else {
                    Layer {
                        bed: -slope * delta[1],
                        ..sand(h)
                    }
                };
                let mut f = flux_between(
                    &c,
                    &other,
                    Face {
                        normal,
                        length: dx,
                        distance,
                    },
                    delta,
                    1. / 120.,
                );
                f.volume = 0.;
                exchange(&c, &other, f, 1., &mut d, &mut Change::default());
            }
            advance(&mut c, dx * dx, 1. / 120., d);
            c.velocity
        };
        let expected = measure(0.);
        for bias in [-0.5, 0.5] {
            let v = measure(bias);
            assert!(
                (v[0] - expected[0]).hypot(v[1] - expected[1]) < 1e-12,
                "{angle} {bias}: {v:?} vs {expected:?}"
            );
        }
    }
}

#[test]
fn a_flat_bench_keeps_its_rest_at_skew_corners_split_walls_and_missing_faces() {
    let dx = 9. / 64.;
    for drop in [0.5, 2., 20., 200.] {
        for layout in 0..4 {
            for angle in [0_f64, 0.37, -1.9] {
                let (s, c) = angle.sin_cos();
                let rot = |[x, z]: [f64; 2]| [x * c - z * s, x * s + z * c];
                let mut layer = sand(0.05);
                let mut change = Change::default();
                let mut side = |normal: [f64; 2], step: f64, bias: f64, len: f64, bed: f64| {
                    let delta = rot([
                        step * normal[0] * dx - normal[1] * bias * dx,
                        step * normal[1] * dx + normal[0] * bias * dx,
                    ]);
                    let b = Layer {
                        bed,
                        ..sand(if bed > 0. { 0. } else { 0.05 })
                    };
                    let edge = Face {
                        normal: rot(normal),
                        distance: step * dx,
                        length: len * dx,
                    };
                    let f = flux_between(&layer, &b, edge, delta, 1. / 120.);
                    exchange(&layer, &b, f, 1., &mut change, &mut Change::default());
                };
                match layout {
                    0 | 1 => side([1., 0.], 1.5, 0.5, 1., if layout == 0 { -drop } else { 0. }),
                    2 => {
                        side([1., 0.], 0.75, 0.25, 0.5, -drop);
                        side([1., 0.], 0.75, -0.25, 0.5, 2.);
                    }
                    _ => side([1., 0.], 1., 0., 1., -drop),
                }
                if layout != 3 {
                    side([-1., 0.], 1., 0., 1., if layout == 1 { -drop } else { 0. });
                }
                side([0., 1.], 1., 0., 1., if layout == 0 { -drop } else { 0. });
                if layout == 1 {
                    side([0., -1.], 1.5, 0.5, 1., 0.);
                } else {
                    side([0., -1.], 1., 0., 1., 0.);
                }
                advance(&mut layer, dx * dx, 1. / 120., change);
                assert_eq!(layer.velocity, [0.; 2], "{layout} {angle} {drop}");
            }
        }
    }
}

#[test]
fn stockpile_just_touching_the_lip_gives_continuous_contact() {
    let dx = 9. / 64.;
    for drop in [0.2, 2., 20.] {
        let sample = |eps| {
            let other = Layer {
                bed: -drop,
                ..sand(drop + eps)
            };
            let mut result = Vec::new();
            let a = Layer {
                confinement: 50000.,
                ..sand(0.2)
            };
            let f = flux(&a, &other, face(dx), 1. / 120.);
            result.extend([f.volume, f.force_a[0]]);
            for slope in [0., 1.] {
                let (v, _) = stepped_bed(0.05, [1., 0.], slope, drop, drop + eps, false);
                result.push(v[0]);
            }
            result
        };
        for (l, r) in sample(-1e-9).into_iter().zip(sample(1e-9)) {
            assert!(
                (l - r).abs() <= 1e-6 * l.abs().max(1e-8),
                "drop {drop}: {l} vs {r}"
            );
        }
    }
}
