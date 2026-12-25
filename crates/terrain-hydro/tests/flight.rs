use terrain_hydro::Spray;

#[test]
fn tilted_strike_projects_every_signed_extent_and_keeps_the_impulse_separate() {
    let initial = Spray {
        position: [-0.6, 0.8, 0.15],
        velocity: [1., 2., 3.],
        volume: 0.000_012,
        cargo: [1e-8; 16],
        spray_strip: [0.08, 0., 0.01],
        spray_arc: [0.001, 0.02, -0.01],
        spray_spread: [0.15, 0.04, 0.001],
        spray_velocity_spread: [0., 0.02, 0.5],
        ..Spray::default()
    };
    let mut drop = initial;
    let normal = [0.6, 0.8, 0.];
    drop.constrain_spread(normal);
    for (before, after) in [
        (initial.spray_strip, drop.spray_strip),
        (initial.spray_arc, drop.spray_arc),
        (initial.spray_spread, drop.spray_spread),
        (initial.spray_velocity_spread, drop.spray_velocity_spread),
    ] {
        assert!((after[0] * normal[0] + after[1] * normal[1]).abs() < 1e-15);
        let tangent = |a: [f64; 3]| a[0] * normal[1] - a[1] * normal[0];
        assert!((tangent(after) - tangent(before)).abs() < 1e-15);
        assert_eq!(after[2], before[2]);
    }
    assert_eq!(
        (initial.position, initial.velocity),
        (drop.position, drop.velocity)
    );
    assert_eq!((initial.volume, initial.cargo), (drop.volume, drop.cargo));
}

// Source: Gunn and Kinzer (1949), stationary air, 20°C.
// Illustrates the failure of treating each mass packet as a ballistic sphere.
#[test]
fn water_entrained_by_a_fast_tread_must_not_fly_thirty_metres() {
    let mut p = Spray {
        diameter: terrain_hydro::tread_diameter(0.44, 25.16 / 0.44),
        velocity: [0., 25.16, 0.],
        volume: 0.000065,
        ..Spray::default()
    };
    let mut peak = 0f64;
    for _ in 0..300 {
        p.step(1. / 60.);
        peak = peak.max(p.position[1]);
    }
    assert!(peak < 10., "maximum height {peak}");
}
#[test]
fn independent_sizes_reproduce_terminal_fall_and_preserve_volume() {
    for (mm, vt) in [
        (0.3, 1.17),
        (0.5, 2.06),
        (0.7, 2.87),
        (1., 4.03),
        (1.6, 5.65),
        (2., 6.49),
        (3., 8.06),
        (4., 8.83),
        (5.4, 9.14),
    ] {
        let mut p = Spray {
            diameter: mm / 1000.,
            volume: 0.00001,
            ..Spray::default()
        };
        for _ in 0..600 {
            p.step(1. / 60.)
        }
        assert!(
            (p.velocity[1] + vt).abs() < 0.025 * vt,
            "{mm} mm at {} m/s",
            p.velocity[1]
        );
        assert_eq!(p.volume, 0.00001);
    }
}

#[test]
fn very_fine_mist_loses_inertia_without_reversing() {
    for microns in [1., 5., 10., 20., 50.] {
        let mut s = Spray {
            diameter: microns * 1e-6,
            volume: 1e-9,
            velocity: [25., 25., 0.],
            ..Default::default()
        };
        for _ in 0..3 {
            let old = s.velocity;
            s.step(1. / 60.);
            assert!(
                (0.0..=old[0]).contains(&s.velocity[0]),
                "d={microns}, {s:?}"
            );
            if microns <= 10. {
                assert!(
                    s.velocity[1] < 0. && s.velocity[1] > -0.01,
                    "d={microns}, {s:?}"
                );
            }
        }
    }
}

#[test]
fn the_two_sides_of_a_velocity_distribution_feel_their_own_drag() {
    let mut p = Spray {
        diameter: 0.0008,
        volume: 0.00001,
        position: [-0.8, 0.4, 3.],
        velocity: [-2., 5., 3.],
        spray_velocity_spread: [-1.7, 4., 1.5],
        ..Default::default()
    };
    let mut pair = [-1., 1.].map(|side| Spray {
        velocity: std::array::from_fn(|i| p.velocity[i] + side * p.spray_velocity_spread[i]),
        spray_velocity_spread: [0.; 3],
        ..p
    });
    for _ in 0..24 {
        p.step(1. / 60.);
        for s in &mut pair {
            s.step(1. / 60.);
        }
        for i in 0..3 {
            assert!(
                (p.position[i] - (pair[0].position[i] + pair[1].position[i]) * 0.5).abs() < 1e-12
            );
            assert!(
                (p.spray_spread[i] - (pair[1].position[i] - pair[0].position[i]) * 0.5).abs()
                    < 1e-12
            );
            assert!(
                (p.spray_velocity_spread[i] - (pair[1].velocity[i] - pair[0].velocity[i]) * 0.5)
                    .abs()
                    < 1e-12
            );
        }
    }
    assert!(p.spray_spread[1] > 0.);
}

#[test]
fn fine_mist_stopping_distances_match_schiller_naumann() {
    // Independent fine-step reference for 20 m/s lateral projection in air
    // at 20 °C under gravity, with Re below 100. Times in seconds.
    for (um, range) in [(10., 0.004127), (20., 0.01395), (50., 0.06512)] {
        for dt in [1. / 30., 1. / 60., 1. / 240.] {
            let mut s = Spray {
                diameter: um * 1e-6,
                volume: 1e-9,
                velocity: [20., 0., 0.],
                ..Default::default()
            };
            for _ in 0..(0.1_f64 / dt).round() as usize {
                s.step(dt);
            }
            assert!(
                (s.position[0] - range).abs() < 0.015 * range,
                "{um} µm {dt} s {s:?}"
            );
        }
    }
    let mut p = Spray {
        diameter: 1e-6,
        volume: 1e-15,
        velocity: [1., 0., 0.],
        ..Default::default()
    };
    p.step(1e-10);
    let loss = (1. - p.velocity[0]) / 1e-10;
    assert!((loss / 325800. - 1.).abs() < 0.03, "{loss}");
}
#[test]
fn invalid_cohort_velocity_cannot_stall_the_mist_integrator() {
    let mut parcel = terrain_hydro::Spray {
        velocity: [0., f64::INFINITY, 1.],
        diameter: 1e-6,
        volume: 1e-12,
        ..Default::default()
    };
    let before = parcel;
    parcel.step(1. / 60.);
    assert_eq!(parcel, before);
}
