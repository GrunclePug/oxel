use oxel_hydro::{BULK_KG_M3, Column, Forcing, GRAIN_KG_M3, advance_column};

fn near(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 4e-12 + (a.abs() + b.abs()) * 2e-12,
        "{a} vs {b}"
    );
}

fn minerals(c: &Column) -> [f64; 4] {
    std::array::from_fn(|j| c.soil[j] + c.water.cargo[4 + 3 * j..7 + 3 * j].iter().sum::<f64>())
}

#[test]
fn retained_melt_stops_at_the_shrinking_capacity() {
    // Both limits bind in this sweep, from airy snow to nearly solid ice.
    for swe in [0.015, 0.04, 0.085, 0.09] {
        let mut pack = Column {
            snow_swe: swe,
            snow_depth: 0.10,
            snow_pressed_m: 0.007,
            snow_liquid: 0.0001,
            ..Default::default()
        };
        let room = pack.melt_room();
        assert!(room > 0.);
        let before = pack.water_equivalent();
        let mut edge = pack;
        let last = room.next_up();
        edge.retain_melt(last);
        assert_eq!(edge.snow_liquid, pack.snow_liquid + last);
        assert_eq!(edge.snow_swe, pack.snow_swe - last);
        near(edge.water_equivalent(), before);
        let mut full = pack;
        let heat = |metres| Forcing {
            solar_wm2: metres * oxel_hydro::MELT_J_M3,
            ..Default::default()
        };
        let melt = 0.999 * room;
        pack.retain_melt(melt);
        let e = advance_column(&mut full, heat(melt), 1.);
        near(e.melt_m, melt);
        near(e.heat_j_m2, melt * oxel_hydro::MELT_J_M3);
        near(pack.snow_depth, full.snow_depth);
        near(pack.snow_pressed_m, full.snow_pressed_m);
        near(pack.snow_liquid, full.snow_liquid);
        near(pack.snow_swe, full.snow_swe);
        near(pack.water_equivalent(), before);
        assert_eq!(full.water.depth, 0.);
        advance_column(&mut full, heat(0.002 * room), 1.);
        assert!(full.water.depth > 0.);
        near(full.water_equivalent(), before);
    }
}

#[test]
fn compaction_expels_exact_excess_pore_volume() {
    let mut c = Column {
        soil: [0., 0.8, 0., 0.],
        ..Default::default()
    };
    c.pore_water = c.pore_capacity();
    let old = c.water_equivalent();
    c.compaction = 1.;
    advance_column(&mut c, Forcing::default(), 0.1);
    near(c.water.depth, 0.8 * 0.0625);
    near(c.pore_water, c.pore_capacity());
    near(c.water_equivalent(), old);
    near(BULK_KG_M3[1], 1590.);
}

#[test]
fn pore_drainage_of_a_shallow_film_preserves_its_solids() {
    let mut c = Column {
        soil: [0., 0.12, 0., 0.],
        ..Default::default()
    };
    c.water.depth = 1e-7;
    c.water.vx = 0.23;
    c.suspend(1, 2e-9);
    let stock = c.water_equivalent();
    let e = advance_column(&mut c, Forcing::default(), 0.1);
    near(c.water_equivalent(), stock);
    near(c.water.depth, 0.);
    near(e.infiltration_m, 1e-7);
    near(c.soil[1], 0.12 + 2e-9);
    near(e.bed_impulse_ns_m2[0], 1000. * stock * 0.23);
    assert_eq!(c.water.cargo, [0.; 16]);
}

#[test]
fn heat_snowfall_rain_refreeze_and_complete_thaw_close_the_ledgers() {
    let mut c = Column {
        snow_depth: 0.18,
        snow_swe: 0.027,
        snow_temp_c: -9.,
        ..Default::default()
    };
    let heat = |col: &Column| {
        1000.
            * (col.snow_swe * 2100. * col.snow_temp_c
                + (col.water.depth + col.snow_liquid) * 334000.)
    };
    let mut frozen = 0.;
    let mut melted = 0.;
    for tick in 0..200 {
        let setup = Forcing {
            air_temp_c: if tick < 80 { -8. } else { 6. },
            heat_transfer_wm2k: 10.,
            snowfall_mps: if tick < 10 { 1e-6 } else { 0. },
            rain_mps: if (15..50).contains(&tick) { 1e-6 } else { 0. },
            solar_wm2: if tick < 80 { 0. } else { 600. },
            ..Default::default()
        };
        let mass = c.water_equivalent();
        let h = heat(&c);
        let e = advance_column(&mut c, setup, 180.);
        let input = 1000.
            * 180.
            * (334000. * setup.rain_mps + 2100. * setup.air_temp_c.min(0.) * setup.snowfall_mps);
        near(c.water_equivalent(), mass + e.precipitation_m);
        near(heat(&c), h + input + e.heat_j_m2 - e.unused_heat_j_m2);
        assert!(c.snow_temp_c <= 0. && c.snow_liquid >= 0. && c.water.depth >= 0.);
        frozen += e.refreeze_m;
        melted += e.melt_m;
    }
    assert!(frozen > 0. && melted > 0.027);
    assert_eq!(c.snow_depth, 0.);
    assert_eq!(c.snow_liquid, 0.);
}
#[test]
fn winnowing_and_settling_conserve_all_minerals_in_a_mixed_gravel_bed() {
    let mut c = Column {
        soil: [0.2, 0.06, 0.01, 0.04],
        ..Default::default()
    };
    c.water.depth = 0.14;
    c.water.vx = 0.67;
    let h = c.water_equivalent();
    let old = minerals(&c);
    let e = advance_column(&mut c, Forcing::default(), 0.05);
    assert_eq!(e.soil_to_water_m[0], 0.);
    assert!(e.soil_to_water_m[1..].iter().all(|s| *s > 0.));
    c.water.vx = 0.;
    let load = c.water.cargo;
    let k = |i| -> f64 {
        (0..4)
            .map(|j| load[4 + 3 * j + i] * BULK_KG_M3[j] / GRAIN_KG_M3)
            .sum()
    };
    for i in 0..3 {
        near(k(i), load[1 + i]);
    }
    advance_column(&mut c, Forcing::default(), 8.);
    assert!(c.water.cargo[1] / load[1] < c.water.cargo[2] / load[2]);
    assert!(c.water.cargo[2] / load[2] < c.water.cargo[3] / load[3]);
    for (actual, initial) in minerals(&c).into_iter().zip(old) {
        near(actual, initial);
    }
    near(h, c.water_equivalent());
}

#[test]
fn mixed_area_parcel_round_trip_preserves_water_each_lane_and_momentum() {
    let mut a = Column::default();
    let mut b = Column::default();
    a.water.depth = 0.24;
    a.water.vx = 0.85;
    a.water.vz = -2.;
    for j in 0..4 {
        a.suspend(j, 0.001 * (1 + j) as f64);
    }
    let initial = a.water;
    let p = a.lift(0.125, 0.001);
    b.land(2., p);
    let q = b.lift(2., 1.);
    a.land(0.125, q);
    near(b.water.depth, 0.);
    near(a.water.depth, initial.depth);
    near(a.water.vx, initial.vx);
    near(a.water.vz, initial.vz);
    for j in 0..16 {
        near(a.water.cargo[j], initial.cargo[j]);
    }
}

#[test]
fn moisture_increases_by_real_pore_filling_without_replacing_bound_water() {
    let mut c = Column {
        soil: [0., 0.25, 0., 0.],
        ..Default::default()
    };
    let cap = c.pore_capacity();
    c.water.depth = 0.25 * cap;
    let e = advance_column(&mut c, Forcing::default(), 3600.);
    near(c.wetness_after(0.2, &e), 0.4);
    c.water.depth = cap;
    let e = advance_column(&mut c, Forcing::default(), 36000.);
    near(c.wetness_after(0.4, &e), 1.);
    near(c.pore_water, cap);
}

/// Loose river sand 1.2 m deep, 8 % water, in a rain of 100 mm/h. In the full-scale
/// slope of Moriwaki and others (2004) the first water stood on the bed after
/// 6300 s. Lee and others (2021) had to let 0.29 mm/s through that sand to
/// reproduce it, which is what sand with 38 % of gravel does here.
#[test]
fn rain_wets_sand_from_above_and_stands_on_the_rock_hours_later() {
    let rain = Forcing {
        rain_mps: 0.1 / 3600.,
        ..Default::default()
    };
    let mut c = Column {
        soil: [0.38 * 1.2, 0.62 * 1.2, 0., 0.],
        damp: 0.25,
        ..Default::default()
    };
    let mut reached = f64::INFINITY;
    for second in 0..3 * 3600 {
        advance_column(&mut c, rain, 1.);
        c.percolate(1.);
        let stock = c.water.depth + c.pore_water;
        near(stock, rain.rain_mps * f64::from(second + 1));
        let [depth, full] = c.wetted();
        assert!(depth <= 1.2 && (0. ..=1.).contains(&full) && c.soak <= c.pore_water);
        if c.ground_water() > 0.01 && reached.is_infinite() {
            reached = f64::from(second);
        }
    }
    assert!((5000. ..8000.).contains(&reached), "{reached} s");
    // The rain stops, and what is left hanging in the pores comes to rest.
    let still = (0..7 * 86400).position(|_| !c.percolate(1.));
    assert!(
        still.is_some_and(|s| s > 600),
        "{still:?} s, {} m still sinks",
        c.soak
    );
    assert!(
        c.soak < 0.02 && c.ground_water() > 0.7,
        "{} {}",
        c.soak,
        c.ground_water()
    );
}

#[test]
fn a_subnormal_discharge_cannot_poison_a_coarse_cell() {
    let mut c = Column::default();
    let p = oxel_hydro::Spray {
        volume: f64::from_bits(1),
        velocity: [0.5, -1., 0.25],
        ..Default::default()
    };
    c.land(4., p);
    assert!(c.water.vx.is_finite() && c.water.vz.is_finite() && c.water.cargo[0].is_finite());
}

#[test]
fn equilibrium_at_each_class_matches_the_direct_formula() {
    use oxel_hydro::{BED_DRAG_CF, equilibrium_fraction, fall_speed, torn_off};
    for (j, critical, grading) in [
        (0, 7.16, [1., 0., 0.]),
        (1, 0.168, [0.95, 0.04, 0.01]),
        (2, 0.25, [0.4, 0.4, 0.2]),
        (3, 0.48, [0.05, 0.55, 0.4]),
    ] {
        for excess in [1e-7, 0.01, 0.3, 2.] {
            let threshold = (critical / (1000. * BED_DRAG_CF)).sqrt();
            let speed = threshold + excess;
            let mut c = Column::default();
            c.soil[j] = 0.15;
            c.water.depth = 0.31;
            c.pore_water = c.pore_capacity();
            c.stress_pa = speed * speed * 1000. * BED_DRAG_CF;
            let dt = 0.016;
            advance_column(&mut c, Forcing::default(), dt);
            let mut wants = [0.; 3];
            for (k, d) in [0.00025, 0.000056, 0.000008].into_iter().enumerate() {
                wants[k] = 0.31
                    * equilibrium_fraction(d, 0.31, speed, threshold)
                    * grading[k]
                    * GRAIN_KG_M3
                    / BULK_KG_M3[j]
                    * -(-fall_speed(d, 1e-6) * dt / 0.31).exp_m1();
            }
            // The bed gives so much at most.
            let stress = speed * speed * 1000. * BED_DRAG_CF;
            let most = torn_off(stress)[j] * dt / BULK_KG_M3[j];
            let share = (most / wants.iter().sum::<f64>()).min(1.);
            for (k, wanted) in wants.into_iter().enumerate() {
                let expected = wanted * share;
                let actual = c.water.cargo[4 + 3 * j + k];
                assert!(
                    (expected - actual).abs() < 1e-18 + 2e-13 * expected,
                    "{actual} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn winnowing_a_saturated_bed_releases_displaced_pores_in_the_same_step() {
    let mut c = Column {
        soil: [0., 0.005, 0., 0.],
        ..Default::default()
    };
    c.water.depth = 0.125;
    c.water.vx = 2.;
    c.pore_water = c.pore_capacity();
    c.stress_pa = 20.;
    let initial = c.water_equivalent();
    let before = c.water.depth * c.water.vx;
    let e = advance_column(&mut c, Forcing::default(), 1. / 60.);
    assert!(e.soil_to_water_m[1] > 0.);
    near(c.pore_water, c.pore_capacity());
    near(initial, c.water_equivalent());
    near(
        (before - c.water.depth * c.water.vx) * 1000.,
        e.bed_impulse_ns_m2[0],
    );
}

#[test]
fn saturation_records_negative_infiltration_and_full_wetness() {
    let mut c = Column {
        soil: [0., 0.8, 0., 0.],
        compaction: 1.,
        pore_water: 0.29,
        ..Default::default()
    };
    let before = c.pore_water;
    let e = advance_column(&mut c, Forcing::default(), 1. / 60.);
    near(e.infiltration_m, c.pore_water - before);
    near(e.infiltration_m, -c.water.depth);
    near(c.wetness_after(0.8, &e), 1.);
}

#[test]
fn partial_freezing_excludes_grains_to_the_bed_at_close_packing() {
    let mut c = Column {
        soil: [0., 0.1, 0., 0.05],
        // Too dense to soak anything up.
        snow_swe: 0.2,
        snow_depth: 0.2 * 1000. / 916.9,
        snow_temp_c: -15.,
        ..Default::default()
    };
    c.water.depth = 0.02;
    c.suspend(3, 0.015);
    let before = minerals(&c);
    let h = c.water_equivalent();
    let e = advance_column(
        &mut c,
        Forcing {
            air_temp_c: -10.,
            heat_transfer_wm2k: 15.,
            ..Default::default()
        },
        1. / 240.,
    );
    let frac = c.sediment()[1..].iter().sum::<f64>();
    assert!(
        c.water.depth > 0. && e.refreeze_m > 0.018 && (0.59999999..=0.60000001).contains(&frac),
        "{frac}"
    );
    for (x, y) in before.into_iter().zip(minerals(&c)) {
        near(x, y);
    }
    near(c.water_equivalent(), h);
    near(c.soil[3], 0.05 - e.soil_to_water_m[3]);
}

#[test]
fn tiny_lifts_do_not_create_water_or_cargo_on_a_fine_lattice() {
    let mut c = Column::default();
    c.water.depth = 2.;
    c.suspend(1, 0.1);
    let first = c;
    for _ in 0..10000 {
        let p = c.lift(64., 5e-15);
        assert_eq!(p.volume, 0.);
        assert_eq!(p.cargo, [0.; 16]);
    }
    assert_eq!(c, first);
}

#[test]
fn total_thaw_has_no_negative_leftover_heat() {
    let mut c = Column {
        snow_swe: 1e-12,
        snow_depth: 1e-12 * 1000. / 150.,
        ..Default::default()
    };
    let e = advance_column(
        &mut c,
        Forcing {
            solar_wm2: 0.010_02,
            ..Default::default()
        },
        1. / 30.,
    );
    assert!(e.unused_heat_j_m2 >= 0.);
}

#[test]
fn thaw_to_the_last_bit_of_ice_stays_at_the_melting_point() {
    for swe in [0.011_f64, 1e-8, 1e-10, 1e-14] {
        for i in 1..=16 {
            let heat = f64::from_bits((swe * 334e6).to_bits() - i);
            let mut c = Column {
                snow_swe: swe,
                snow_depth: swe * 1000. / 150.,
                ..Default::default()
            };
            let e = advance_column(
                &mut c,
                Forcing {
                    solar_wm2: heat,
                    ..Default::default()
                },
                1.,
            );
            assert_eq!(c.snow_temp_c, 0., "swe {swe} heat {heat} + {i} ULP");
            assert!(e.unused_heat_j_m2 >= 0.);
            near(c.water_equivalent(), swe);
        }
    }
}

#[test]
fn expelled_pores_stay_wet_when_sediment_settles_on_the_same_tick() {
    let mut c = Column {
        soil: [0., 0.8, 0., 0.],
        compaction: 1.,
        pore_water: 0.29,
        ..Default::default()
    };
    c.water.depth = 0.1;
    c.suspend(1, 0.01);
    let e = advance_column(&mut c, Forcing::default(), 1. / 60.);
    assert!(e.infiltration_m < 0. && e.soil_to_water_m[1] < 0.);
    let saturation = c.pore_water / c.pore_capacity();
    assert!(saturation > 0.99 && saturation < 1.);
    assert!(c.wetness_after(0.8, &e) >= saturation);
}

#[test]
fn snow_phase_switches_exchange_moving_water_without_a_momentum_source() {
    let mut c = Column {
        snow_swe: 0.018,
        snow_liquid: 0.0003,
        snow_depth: 0.10,
        snow_temp_c: -10.,
        snow_velocity: [1., -0.5],
        ..Default::default()
    };
    c.water.depth = 0.01;
    c.water.vx = -2.;
    c.water.vz = 1.;
    let momentum = |c: &Column| {
        [c.water.vx, c.water.vz]
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                1000. * (v * c.water.depth + c.snow_velocity[i] * (c.snow_swe + c.snow_liquid))
            })
            .collect::<Vec<_>>()
    };
    for f in [
        Forcing::default(),
        Forcing {
            snowfall_mps: 0.02,
            ..Default::default()
        },
        Forcing {
            solar_wm2: 5e8,
            ..Default::default()
        },
    ] {
        let p0 = momentum(&c);
        let e = advance_column(&mut c, f, 1. / 30.);
        let p1 = momentum(&c);
        for i in 0..2 {
            assert!((p0[i] - p1[i] - e.bed_impulse_ns_m2[i]).abs() < 1e-11);
        }
        if e.refreeze_m > 0. {
            assert!(c.snow_velocity[0] < 1. && c.snow_velocity[1] > -0.5);
        }
    }
    assert_eq!(c.snow_swe, 0.);
    assert_eq!(c.snow_velocity, [0.; 2]);
    assert!(c.water.depth > 0.028);
}

#[test]
fn the_contact_slice_does_not_expose_a_buried_water_table() {
    use oxel_hydro::Exchange;
    let mut c = Column {
        soil: [0., 0.8, 0., 0.],
        ..Default::default()
    };
    let cap = c.pore_capacity();
    let idle = Exchange::default();
    c.pore_water = 0.62 * cap;
    // With a uniformly porous layer, the upper quarter is dry.
    near(c.wetness_after_surface(0.18, &idle, 0.25), 0.18);
    near(c.wetness_after_surface(0.18, &idle, 1.), 0.62);
    near(c.wetness_after_surface(0.18, &idle, 0.), 0.18);
    // The next pulse enters through the surface, filling 10% of the
    // exposed pore space and 2.5% of the complete column.
    let pulse = Exchange {
        infiltration_m: 0.025 * cap,
        ..Default::default()
    };
    c.pore_water += pulse.infiltration_m;
    near(c.wetness_after_surface(0.18, &pulse, 0.25), 0.262);
    c.pore_water = cap * 0.9;
    near(c.wetness_after_surface(0.18, &idle, 0.25), 0.6);
    let out = Exchange {
        infiltration_m: -0.1 * cap,
        ..Default::default()
    };
    near(c.wetness_after_surface(0.18, &out, 0.25), 0.6);
    for e in [idle, pulse, out] {
        assert_eq!(
            c.wetness_after_surface(0.9, &e, 1.),
            c.wetness_after(0.9, &e)
        );
    }
    c.pore_water = cap;
    near(c.wetness_after_surface(0.9, &out, 0.01), 1.);
}

#[test]
fn a_thin_layer_leaves_some_of_the_bumps_below() {
    use oxel_hydro::ROCK_ROUGH;
    let rock = Column {
        bare_rough: ROCK_ROUGH,
        ..Column::default()
    };
    let under = |mud: f64, snow: f64| {
        Column {
            soil: [0., 0., 0., mud],
            snow_depth: snow,
            ..rock
        }
        .roughness()
    };
    assert_eq!(under(0., 0.), ROCK_ROUGH);
    // 6 cm bury the bumps of this rock.
    assert!((0.5..0.6).contains(&(under(0.03, 0.) / ROCK_ROUGH)));
    assert_eq!(under(0.06, 0.), under(0.6, 0.));
    // Snow of 1 mm is not as rough as a glacier, snow of 1 m is.
    let mud = under(0.6, 0.);
    assert!(under(0.6, 1e-3) < mud && under(0.6, 1.) > 5. * ROCK_ROUGH);
}

#[test]
fn a_fast_flow_planes_the_dunes_off() {
    let cf = |speed: f64, depth: f64| {
        let mut c = Column {
            soil: [0., 1., 0., 0.],
            ..Column::default()
        };
        c.water.depth = depth;
        c.water.vz = speed;
        oxel_hydro::bed_drag(depth, c.roughness())
    };
    // Gilbert's sand, over dunes and over a flat bed.
    assert!((0.0060..0.0072).contains(&cf(0.44, 0.058)));
    assert!((0.0027..0.0036).contains(&cf(0.93, 0.083)));
}

/// Clean water that runs over mud as a thin film at walking pace does not turn to soup. It
/// may tear off what a real bed gives at that stress, which is grams in a second.
#[test]
fn a_film_takes_no_more_mud_than_the_bed_gives() {
    use oxel_hydro::exchange_column;
    for soil in [[0., 0., 0., 0.5], [0., 0., 0.5, 0.]] {
        for steps in [15, 60, 240] {
            let speed: f64 = 0.43;
            let mut c = Column {
                soil,
                ..Column::default()
            };
            c.water.depth = 1e-3;
            c.pore_water = c.pore_capacity();
            let mut torn = 0.;
            for _ in 0..steps {
                // The current makes the stress on the bed.
                c.water.vx = speed;
                let e = exchange_column(&mut c, Forcing::default(), 1. / f64::from(steps));
                torn += (e.soil_to_water_m.iter().zip(BULK_KG_M3))
                    .map(|(m, rho)| m * rho)
                    .sum::<f64>();
            }
            // Of a millimetre of water that is 25 g in a litre.
            let grams = 1e3 * torn;
            assert!(grams > 0.1, "{soil:?}: {grams} g/m² in {steps} steps");
            assert!(grams < 25., "{soil:?}: {grams} g/m² in {steps} steps");
        }
    }
}

/// Freshwater flocs of clay and silt sink at 0.3 to 2 mm/s (Winterwerp 1998, Soulsby and
/// others 2013). So a puddle clears in minutes, and a lake takes hours.
#[test]
fn clay_sinks_as_flocs() {
    let [sand, silt, clay] = oxel_hydro::settling();
    assert!((3e-4..2e-3).contains(&clay), "{clay} m/s");
    assert!(sand > silt && silt > clay);
    let mut c = Column {
        soil: [0., 0., 0., 0.5],
        ..Column::default()
    };
    c.water.depth = 0.25;
    c.pore_water = c.pore_capacity();
    c.water.cargo[4 + 9 + 2] = 1e-4;
    for _ in 0..15 * 60 {
        advance_column(&mut c, Forcing::default(), 1.);
    }
    let left = c.water.cargo[4 + 9 + 2] / 1e-4;
    assert!(
        (0.01..0.12).contains(&left),
        "{left} is left after 15 minutes"
    );
}

#[test]
fn mud_scour_and_settling_roundtrip_leaves_no_depth_step() {
    let mut c = Column {
        soil: [0., 0., 0., 0.4],
        ..Default::default()
    };
    c.water.bed = c.soil[3];
    c.water.depth = 0.5;
    c.pore_water = c.pore_capacity();
    let head0 = c.head();
    let water0 = c.water_equivalent();
    let bed0 = c.water.bed;
    // Scour mud into suspension under strong bed stress (20 s at 15 Pa).
    for _ in 0..200 {
        c.stress_pa = 15.;
        advance_column(&mut c, Forcing::default(), 0.1);
    }
    let scoured = bed0 - c.water.bed;
    assert!(scoured > 1e-4, "expected mud scour > 0.1 mm, got {scoured}");
    assert!(c.water.cargo[13..16].iter().sum::<f64>() > 1e-4);
    near(c.water_equivalent(), water0);
    // Calm water: let the suspended mud settle back onto the bed.
    c.stress_pa = 0.;
    for _ in 0..3600 {
        advance_column(&mut c, Forcing::default(), 1.);
    }
    near(c.water_equivalent(), water0);
    assert!(
        (c.water.bed - bed0).abs() < 1e-5,
        "bed returned to {} vs {bed0}",
        c.water.bed
    );
    assert!(
        (c.head() - head0).abs() < 1e-5,
        "water surface returned to {} vs {head0}",
        c.head()
    );
    assert!(
        (c.pore_water - c.pore_capacity()).abs() < 1e-6,
        "settled mud stayed unsaturated: {} / {}",
        c.pore_water,
        c.pore_capacity()
    );
}
