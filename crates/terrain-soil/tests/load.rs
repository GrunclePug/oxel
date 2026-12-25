use terrain_soil::native::{Layer, Load};

fn contact(impulse: [f64; 2]) -> Load {
    Load {
        pressure: 50000.,
        width: 0.35,
        length: 0.30,
        dt: 1. / 60.,
        impulse,
        ..Default::default()
    }
}

#[test]
fn residual_grains_carry_only_their_share_of_force() {
    // Remnant mineral coating far below a monolayer that still owns mass.
    let mut a = Layer {
        bed: -0.6191343707355641,
        soil: [3.46e-31, 4.05e-22, 1.375e-21, 1.916e-22],
        rut: 2.19e-5,
        ..Default::default()
    };
    let area = (9. / 64f64).powi(2);
    let before = a.soil;
    let result = a.press(
        Load {
            target_sinkage: Some(0.),
            ..contact([13., -15.])
        },
        area,
    );
    for (k, v) in before.into_iter().enumerate() {
        assert!(((a.soil[k] + result.displaced[k] / area) / v - 1.).abs() < 1e-12);
    }
    assert!(a.courant_rate(9. / 64.) < 1e4, "{:?}", a.velocity);
}

#[test]
fn braking_impulse_and_substrate_friction_both_arrest_sliding() {
    for impulse in [-40., -100.] {
        let mut a = Layer {
            velocity: [2., 0.],
            soil: [0., 0.3, 0., 0.],
            ..Default::default()
        };
        a.press(contact([impulse, 0.]), 0.1);
        assert!(
            (0.0..0.5).contains(&a.velocity[0]),
            "J {impulse}, got {:?}",
            a.velocity
        );
    }
}

#[test]
fn positive_excess_shear_entrains_without_doing_more_work_than_the_tread() {
    for dt in [1. / 30., 1. / 60., 1. / 120., 1. / 240.] {
        for thickness in [1e-28, 1e-9, 1e-6, 0.0003, 0.001, 0.004, 0.1, 0.4] {
            let area = 0.012;
            let mut a = Layer {
                soil: [0., thickness, 0., 0.],
                ..Default::default()
            };
            let m = a.mass_per_area() * area;
            let speed = 0.6;
            let j = 0.95 * 50000. * dt * area;
            let load = Load {
                dt,
                target_sinkage: Some(0.),
                ..contact([0.6 * j, -0.8 * j])
            };
            let r = a.press_slipping(load, area, speed);
            let v = a.velocity[0].hypot(a.velocity[1]);
            assert!(v > 0. && v <= speed + 1e-13, "v={v} h={thickness} dt={dt}");
            assert!(0.5 * m * v * v <= j * speed);
            assert_eq!(a.soil[1], thickness);
            for k in 0..2 {
                assert!((r.bed_impulse[k] + r.mobile_impulse[k] - load.impulse[k]).abs() < 1e-14);
                assert!((r.mobile_impulse[k] / m - a.velocity[k]).abs() < 1e-14);
            }
        }
    }
}

#[test]
fn invalid_input_does_not_contaminate_the_next_contact() {
    let mut a = Layer {
        soil: [0., 0.25, 0., 0.],
        ..Default::default()
    };
    let mut load = contact([1., 0.]);
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let initial = a;
        a.press_slipping(load, 0.02, invalid);
        a.press_slipping(load, invalid, 5.);
        load.impulse[0] = invalid;
        a.press_slipping(load, 0.02, 5.);
        load.impulse[0] = 1.;
        assert_eq!(a, initial);
    }
}

#[test]
fn wet_bed_shear_tracks_texture_and_overburden_shielding() {
    let p = 45e3;
    let bare = Layer {
        moisture: 1.,
        ..Default::default()
    };
    for (properties, mu) in [([0., 0.], 0.22), ([1., 0.], 0.65), ([1., 1.], 0.2308681911)] {
        let force = bare.strength_with_bed(p, 0.35, properties);
        assert!((force.shear_pa / p - mu).abs() < 1e-12);
        assert_eq!((force.sinkage, force.rolling), (0., 0.));
    }
    for depth in [0.0001, 0.001, 0.012, 0.8] {
        let thin = Layer {
            soil: [0., depth, 0., 0.],
            ..bare
        };
        let mineral = thin.strength(p, 0.35);
        let supported = thin.strength_with_bed(p, 0.35, [1., 0.]);
        let exposed =
            (-depth * 1590. * 1.5 / (terrain_soil::native::measured::QUARTZ_DENSITY * 0.004)).exp();
        assert!(
            (supported.shear_pa - (0.65 * p * exposed + mineral.shear_pa * (1. - exposed))).abs()
                < 1e-9
        );
        assert_eq!(supported.sinkage, mineral.sinkage);
        if depth > 0.1 {
            assert_eq!(supported, mineral);
        }
    }
}

#[test]
fn invalid_substrate_fractions_cannot_contaminate_the_vehicle() {
    for substrate in [[f64::NAN, 0.], [1., f64::INFINITY]] {
        let layer = Layer::default();
        let s = layer.strength_with_bed(45000., 0.35, substrate);
        assert!(s.shear_pa.is_finite());
    }
}

#[test]
fn an_ulp_of_velocity_cannot_break_the_plate_shear_limit() {
    let dt = 1. / 60.;
    for (moisture, traction) in [(0., 0.58), (0.44, 0.70)] {
        for v in [0., 1e-100, 1e-10, 1e-6] {
            let mut layer = Layer {
                soil: [0., 0.3, 0., 0.],
                moisture,
                velocity: [v, 0.],
                ..Default::default()
            };
            let load = Load {
                pressure: 45000.,
                width: 0.35,
                length: 0.3,
                dt,
                impulse: [traction * 45000. * dt, 0.],
                ..Default::default()
            };
            layer.press_slipping(load, 1., 2.);
            assert_eq!(layer.velocity, [0.; 2], "moisture {moisture} velocity {v}");
        }
    }
}

fn platen() -> Layer {
    Layer {
        soil: [0., 0.3, 0., 0.],
        ..Default::default()
    }
}

#[test]
fn stationary_patch_keeps_its_area_at_equilibrium() {
    // A tyre pressing the same 5% of a cell for five seconds cannot
    // eventually load the other 95% by repeated integration.
    for hz in [30, 60, 120, 240] {
        let area = 0.18;
        let input = Load {
            dt: 1. / hz as f64,
            ..contact([0.; 2])
        };
        let mut a = platen();
        let target = a.strength(input.pressure, input.width).sinkage;
        let f = 0.05;
        let mut displaced = 0.;
        for _ in 0..5 * hz {
            let r = a.press_covered(input, area, 0., f);
            displaced += r.displaced[1];
        }
        assert!(
            (a.rut - f * target).abs() < 1e-12,
            "{hz} {} {}",
            a.rut,
            f * target
        );
        assert!((a.confinement - f * input.pressure).abs() < 1e-8);
        assert!((a.soil[1] * area + displaced - 0.3 * area).abs() < 1e-14);
    }
}

#[test]
fn fractional_footprint_respects_local_stress_and_delivered_impulse() {
    let area = 0.02;
    let mut full = platen();
    let input = Load {
        exposure: 0.07,
        target_sinkage: Some(0.045),
        ..contact([13., -5.])
    };
    let reference = full.press_slipping(input, area, 5.);
    assert!(full.velocity[0] > 0.);
    for f in [1e-6, 0.05, 0.35, 1.] {
        let mut a = platen();
        let patch = Load {
            impulse: input.impulse.map(|j| f * j),
            ..input
        };
        let result = a.press_covered(patch, area, 5., f);
        assert!((a.rut - full.rut * f).abs() < 1e-14);
        assert!((a.confinement - full.confinement * f).abs() < 1e-10);
        assert_eq!(a.passes, input.exposure);
        for k in 0..2 {
            // The unloaded remainder keeps its mass. The full patch
            // loses more loose soil, so compare extensive momenta.
            assert!((result.mobile_impulse[k] - f * reference.mobile_impulse[k]).abs() < 1e-14);
            assert!(
                (a.velocity[k] * a.mass_per_area() - f * full.velocity[k] * full.mass_per_area())
                    .abs()
                    < 1e-11
            );
            assert!(
                (result.mobile_impulse[k] + result.bed_impulse[k] - patch.impulse[k]).abs() < 1e-14
            );
        }
        if f == 1. {
            assert_eq!(reference, result);
            assert_eq!(a, full);
        }
    }
}

#[test]
fn vanishing_or_invalid_coverage_has_no_effect() {
    for f in [0., -0.1, f64::NAN, f64::INFINITY] {
        let mut a = platen();
        a.press_covered(contact([1., 2.]), 0.18, 3., f);
        assert_eq!(a, platen());
    }
}

#[test]
fn velocity_return_cannot_touch_the_unloaded_part() {
    let f = 0.05;
    for (h, vx, j) in [
        (1e-4, 0., 13.),
        (0.005, 2., 0.),
        (0.05, 2., 0.),
        (0.01, -1., 18.),
    ] {
        let mut full = Layer {
            soil: [0., h, 0., 0.],
            velocity: [vx, 0.],
            ..Default::default()
        };
        let mut partial = full;
        let load = Load {
            target_sinkage: Some(0.),
            ..contact([j, 0.])
        };
        full.press_slipping(load, 0.02, 0.6);
        partial.press_covered(
            Load {
                impulse: [j * f, 0.],
                ..load
            },
            0.02,
            0.6,
            f,
        );
        let expected = (1. - f) * vx + f * full.velocity[0];
        assert!(
            (partial.velocity[0] - expected).abs() < 1e-12,
            "h={h},got {} expected {expected}",
            partial.velocity[0]
        );
    }
}

#[test]
fn contact_does_not_use_outside_pores_or_displace_the_unloaded_bed() {
    for (h, sinkage) in [(0.01, 0.05), (0.30, 0.04), (0.30, 0.01)] {
        for f in [0.05, 0.25, 0.95] {
            let mut full = Layer {
                soil: [0., h, 0., 0.],
                ..Default::default()
            };
            let mut patch = full;
            let load = Load {
                target_sinkage: Some(sinkage),
                ..contact([0.; 2])
            };
            let (mut out, mut part) = (0., 0.);
            for _ in 0..300 {
                out += full.press_slipping(load, 0.02, 0.6).displaced[1];
                part += patch.press_covered(load, 0.02, 0.6, f).displaced[1];
            }
            assert!(
                (patch.rut - full.rut * f).abs() < 1e-12,
                "h={h},got {} expected {}",
                patch.rut,
                f * full.rut
            );
            assert!(patch.compaction <= f + 1e-12, "got {}", patch.compaction);
            assert!(
                (part - out * f).abs() < 1e-12,
                "h={h} got {part} expected {}",
                out * f
            );
            assert!((patch.loose_depth() * 0.02 + part - h * 0.02).abs() < 1e-12);
        }
    }
}

#[test]
fn only_mud_with_full_pores_gives_way_before_the_tyre() {
    let ground = |soil, moisture| Layer {
        soil,
        moisture,
        ..Default::default()
    };
    let depth = |layer: Layer| layer.slurry_yield(46_000., 0.34);
    let wet = depth(ground([0., 0., 0., 0.8], 1.));
    assert!(
        (0.05..0.5).contains(&wet),
        "saturated mud gives way by {wet} m"
    );
    assert!(depth(ground([0., 0., 0., 0.8], 0.7)) < wet);
    assert!(depth(ground([0., 0., 0.4, 0.4], 1.)) < wet);
    assert_eq!(depth(ground([0., 0., 0., 0.8], 0.4)), 0.);
    assert_eq!(depth(ground([0., 0.8, 0., 0.], 1.)), 0.);
    // It cannot sink below the rock, and an old rut is not dug twice.
    assert!(depth(ground([0., 0., 0., 0.03], 1.)) <= 0.03);
    assert!(
        depth(Layer {
            rut: 0.05,
            ..ground([0., 0., 0., 0.8], 1.)
        }) < wet
    );
}

/// Ten wheels, each one patch long, over the same place.
#[test]
fn a_rut_grows_with_the_root_of_its_wheels_whatever_the_step() {
    let first = 0.02;
    let ruts = |f: f64, steps: i32| {
        let mut bed = platen();
        let load = Load {
            exposure: f / f64::from(steps),
            target_sinkage: Some(first),
            dt: 0.1 / f64::from(steps),
            ..contact([0.; 2])
        };
        [(); 10].map(|_| {
            for _ in 0..steps {
                bed.press_covered(load, 0.02, 0., f);
            }
            bed.rut
        })
    };
    // Half a wheel more counts between the first and the next.
    for (wheel, rut) in (1..).zip(ruts(1., 400)) {
        let expected = first * f64::from(wheel).sqrt();
        assert!((rut / expected - 1.).abs() < 0.07, "{rut} for {expected}");
    }
    for f in [1., 0.6, 0.2] {
        let exact = ruts(f, 400);
        for steps in [1, 3, 20] {
            for (rut, exact) in ruts(f, steps).into_iter().zip(exact) {
                assert!(
                    (rut / exact - 1.).abs() < 0.06,
                    "{steps}: {rut} for {exact}"
                );
            }
        }
    }
}
