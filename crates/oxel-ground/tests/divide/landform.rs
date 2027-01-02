//! Validate actual generated stock and contact heights through the public
//! world API. The cross-section area is from the measured panel trapezoids,
//! independent of the cell width, display normals or camera.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{CELL, Location};

#[test]
fn waterline_and_storage_at_the_anderson_cross_section() {
    let w = open(Scenario::ProvingGround, 42);
    let mut area = 0.;
    let mut peak = 0_f64;
    let mut width = 0.;
    let mut min_level = f64::INFINITY;
    let mut max_level = f64::NEG_INFINITY;
    for j in 73..157 {
        let p = Location::at_cell(56, j).translated([CELL * 0.5, 0., CELL * 0.5]);
        let c = w.sample(p);
        if c.water > 0. {
            area += c.water * CELL;
            width += CELL;
            peak = peak.max(c.water);
            let eta = c.height + c.water;
            min_level = min_level.min(eta);
            max_level = max_level.max(eta);
        }
    }
    eprintln!(
        "observed section area={area} peak={peak} width={width} stage={min_level}..{max_level}"
    );
    assert!((area - 1.745350).abs() < 1e-9);
    assert!((width - 5.06).abs() <= 2. * CELL);
    assert!((peak - 0.61).abs() < 0.025);
    assert!((max_level - min_level).abs() < 1e-12);
}

#[test]
fn landscape_and_track_are_physical_stocks() {
    let w = open(Scenario::ProvingGround, 42);
    let mut max = 0_f64;
    let mut min = 1_f64;
    let mut pack = 0_f64;
    let mut exposed = 0;
    let mut banks = 0;
    let mut thin = 0;
    for iz in -30..180 {
        for ix in -90i32..=90 {
            let (x, z) = (ix as f64 * CELL, iz as f64 * CELL);
            let c = w.sample(Location::new(x, 0., z));
            assert!(
                c.material
                    .into_iter()
                    .all(|v| (0.0..=1.0000001).contains(&v))
            );
            assert!((c.bedrock + c.overburden + c.snow - c.height).abs() < 1e-11);
            if x.abs() < 1.5 && z < 8. {
                min = min.min(c.material[0]);
                max = max.max(c.material[0]);
                pack = pack.max(c.compaction);
            }
            if x.abs() > 4. && c.overburden <= 0.003 {
                exposed += 1;
            }
            if c.snow > 0.04 {
                banks += 1;
            }
            if c.snow > 0.001 && c.snow < 0.029 {
                thin += 1;
            }
        }
    }
    eprintln!(
        "track gravel {min}..{max}, packing {pack} bare {exposed} banks {banks}, thin {thin}"
    );
    assert!(max - min > 0.03 && pack > 0.08);
    assert!(exposed > 20 && banks > 500 && thin > 300);
}

#[test]
fn a_virgin_regional_channel_has_no_slope_in_head() {
    let w = open(Scenario::ProvingGround, 42);
    let stage = 0.455;
    let mut largest = 0_f64;
    for i in (-1120..=1120).step_by(5) {
        for j in (35..245).step_by(5) {
            let p = Location::at_cell(i, j).translated([CELL * 0.5, 0., CELL * 0.5]);
            let c = w.sample(p);
            if c.water > 0. {
                largest = largest.max((c.height + c.water - stage).abs());
            }
        }
    }
    assert!(largest < 1e-11, "unexplained stage departure {largest}");
}

#[test]
fn dry_road_and_saturated_stream_share_a_datum_but_not_surface_wetness() {
    let mut w = open(Scenario::ProvingGround, 42);
    // The bank beside the river, where the pores are full further down.
    let bank = (0..100).map(|j| Location::at_cell(6, j).translated([0.5 * CELL, 0., 0.5 * CELL]));
    let p = bank
        .into_iter()
        .find(|p| {
            let s = w.sample(*p);
            s.water == 0. && s.bedrock < 0.445 && s.height - s.snow > 0.56
        })
        .expect("a bank");
    let opening = w.sample(p);
    eprintln!(
        "bank at {p:?}: {:.6} m over the river, its bed {:.6}, moisture {:.6}",
        opening.height - 0.455,
        opening.bedrock - 0.455,
        opening.moisture
    );
    assert!(
        (0.02..0.9).contains(&opening.moisture),
        "surface {:?}",
        opening.moisture
    );
    // With no traffic or new input the hydro pass must not copy the bulk
    // pore saturation back into the exposed layer.
    for _ in 0..12 {
        w.step(1. / 60., Default::default());
    }
    assert!((w.sample(p).moisture - opening.moisture).abs() < 1e-10);
    let mut flooded = false;
    for j in 80..165 {
        let q = Location::at_cell(110, j).translated([0.5 * CELL, 0., 0.5 * CELL]);
        let s = w.sample(q);
        if s.water > 0.05 && s.overburden > 0.03 {
            assert!((s.moisture - 1.).abs() < 1e-10);
            flooded = true;
        }
    }
    assert!(flooded);
    let inv = w.inventory();
    assert!(inv.water_equivalent_m3().abs() < 1e-9);
}

/// The raw 1 m 3DEP centres are independent of the runtime encoding.
/// Interpolation to the cell-centre lattice and resolved bedforms can
/// change a point by centimetres. Cover and the loaded bed must follow it.
#[test]
fn anderson_valley_is_the_contact_surface_well_off_the_track() {
    let w = open(Scenario::ProvingGround, 42);
    let mut worst = 0_f64;
    for (x, n, h) in [
        (-120., -32., 635.4693),
        (250., 200., 672.12286),
        (-271., 80., 649.17975),
        (0., -320., 657.87756),
        (143., 270., 669.111),
    ] {
        let p = Location::new(x, 0., 16.2 + n);
        let c = w.sample(p);
        let residual = c.height - c.snow - (h - 636.25);
        eprintln!(
            "3DEP {x},{n} bed={:.4} error={residual:.5} h2o={:.3}",
            c.height - c.snow,
            c.water
        );
        assert!((c.bedrock + c.overburden + c.snow - c.height).abs() < 1e-10);
        worst = worst.max(residual.abs());
    }
    assert!(worst < 0.05, "surveyed bare-earth residual {worst} m");
    // A low-lying valley west of the grade is outside the perched pool.
    assert_eq!(w.sample(Location::new(-120., 0., -15.8)).water, 0.);
    // The larger, low-pass 3DEP levels must actually make it into the
    // sampled surface at distances used by the player's extended horizon.
    let mut relief = [f64::INFINITY, f64::NEG_INFINITY];
    for i in -20..21 {
        for j in -20..21 {
            let s = w.sample(Location::new(i as f64 * 1300., 0., j as f64 * 1300.));
            relief = [relief[0].min(s.height), relief[1].max(s.height)];
            assert!(
                s.water < 1.,
                "local trial flooded an unrelated catchment at {i},{j}"
            );
        }
    }
    assert!(relief[1] - relief[0] > 1000., "sampled relief {relief:?}");
}

/// Physical controls on the metre-post map. The exposure and drainage
/// fields are computed from elevations, independently of the snow law.
/// Use all qualifying posts so a single sheltered cell cannot pass it.
#[test]
fn late_snow_and_moisture_follow_measured_shelter_and_channels() {
    const FIELDS: &[u8] = include_bytes!("../../data/divide/field.bin");
    let w = open(Scenario::ProvingGround, 42);
    let mut zones = [[0.; 5]; 6];
    for j in (-200i32..=200).step_by(2) {
        for i in (-200i32..=200).step_by(2) {
            if !(50 * 50..=200 * 200).contains(&(i * i + j * j)) {
                continue;
            }
            let k = 4 * ((j + 280) * 561 + i + 280) as usize;
            let h = (6. * FIELDS[k] as f64 / 255.).powi(2);
            let wind = 1.2 * FIELDS[k + 2] as f64 / 255. - 0.6;
            let dose = 2. * FIELDS[k + 3] as f64 / 255.;
            let c = w.sample(Location::new(i as f64, 0., j as f64 + 16.2));
            assert!((c.height - c.snow - c.overburden - c.bedrock).abs() < 1e-11);
            for (r, occupies) in [
                wind < -0.055,
                wind > 0.095,
                h < 0.10,
                h > 5.,
                dose < 0.8,
                dose > 1.27,
            ]
            .into_iter()
            .enumerate()
            {
                if occupies {
                    let v = &mut zones[r];
                    v[0] += 1.;
                    v[1] += c.snow_swe;
                    v[2] += c.moisture;
                    v[3] += f64::from(c.snow_swe > 0.);
                    v[4] += f64::from(c.overburden <= 0.005);
                }
            }
        }
    }
    for r in &mut zones {
        let area = r[0];
        assert!(area >= 300.);
        for x in &mut r[1..] {
            *x /= area;
        }
    }
    eprintln!("windward, sheltered, wet, high, shadow, sun [n,swe,moisture,ice,rock]={zones:.5?}");
    // Sensitivity controls, not observations of this scene's weather.
    assert!(
        zones[1][1] - zones[0][1] > 0.003,
        "less than 3 mm sheltered SWE excess"
    );
    assert!(
        zones[2][2] - zones[3][2] > 0.30,
        "no channel moisture separation"
    );
    assert!(zones[4][3] - zones[5][3] > 0.25, "weak ablation signature");
    assert!(zones[5][4] > 0.04, "all steep sunward sites are mantled");
}

#[test]
fn the_south_drain_stays_beside_the_loaded_ford_approach() {
    // A continuous graded track should carry both axles until they reach
    // the actual bank. A tributary under a single tyre acts like a ditch.
    for seed in [42, 17, 311] {
        let w = open(Scenario::ProvingGround, seed);
        let mut cross = 0_f64;
        let mut bank = 0_f64;
        for j in -40..56 {
            let z = (j as f64 + 0.5) * CELL;
            let centre = 0.27 * (0.17 * (z + 4.)).sin();
            let grade = |dx| {
                let a = w.sample(Location::new(centre + dx, 0., z));
                a.height - a.snow
            };
            cross = cross.max((grade(-0.84) - grade(0.84)).abs());
            bank = bank.max((grade(0.) - grade(-3.5)).abs());
        }
        eprintln!("seed {seed} approach max side difference {cross:.6} m, bank {bank:.6} m");
        assert!(cross < 0.20, "road crown lost to the side drain");
        assert!(
            bank > 0.25,
            "shoulder grading must not flatten the adjoining bank"
        );
    }
}

#[test]
fn the_field_drive_reaches_the_ford() {
    use oxel_ground::{Controls, TyreKind};
    let mut w = open(Scenario::ProvingGround, 42);
    // First 195 unmodified commands of games/lab/replays/field.json.
    let mut immersed = None;
    for tick in 1..=195 {
        let steering = (165..195).contains(&tick);
        w.step(
            1. / 60.,
            Controls {
                tyre: TyreKind::OffRoad,
                four_wheel_drive: true,
                brake: tick >= 195,
                throttle: if tick >= 195 {
                    0.
                } else if steering {
                    0.4
                } else {
                    1.
                },
                steer: if steering { 0.2 } else { 0. },
                ..Default::default()
            },
        );
        let d = w.diagnostics();
        if d.wet_ns > 0. && immersed.is_none() {
            immersed = Some(tick)
        }
        if matches!(tick, 60 | 120 | 165 | 180 | 195) {
            eprintln!(
                "t{} pose={:.5?} contact impulses {:.5} {:.5}, first water {immersed:?}",
                tick,
                w.pose().position.relative_to(Location::ZERO),
                d.dry_ns,
                d.wet_ns
            );
        }
    }
    let d = w.diagnostics();
    assert!(w.pose().position.relative_to(Location::ZERO)[2] > 12.);
    assert!(d.dry_ns > 0. && d.wet_ns > 0. && d.immersed_contacts > 0);
    let inv = w.inventory();
    assert!((inv.water_equivalent_m3() - d.weather_m3 - d.tide_m3).abs() < 1e-9);
    assert!(inv.minerals_m3.iter().all(|x| x.abs() < 1e-9));
}

/// No hydraulic wall should be needed to keep the test water inside
/// the trial reach. A wet/dry interface must have a dry crest above stage.
#[test]
fn every_trial_shoreline_is_above_the_adjoining_free_surface() {
    let cap = 224;
    let w = open(Scenario::ProvingGround, 42);
    let mut longest = 0_f64;
    let mut faces = 0;
    let mut worst = None;
    let mut previous = vec![(0., 0.); (2 * cap) as usize];
    for j in -cap..cap {
        let mut left = (0., 0.);
        for i in -cap..cap {
            let p = Location::at_cell(i, j).translated([CELL * 0.5, 0., CELL * 0.5]);
            let s = w.sample(p);
            let k = (i + cap) as usize;
            let state = (s.height, s.water);
            for neighbour in [previous[k], left] {
                let (h, depth) = neighbour;
                if (depth > 0.) == (s.water > 0.) {
                    continue;
                }
                faces += 1;
                let gap = if depth > 0. {
                    h + depth - s.height
                } else {
                    s.height + s.water - h
                };
                if gap > longest {
                    longest = gap;
                    worst = Some((i, j, neighbour, state));
                }
            }
            left = state;
            previous[k] = state;
        }
    }
    eprintln!("wet-dry faces {faces} unsupported jump {longest} m at {worst:?}");
    assert!(faces > 10 && longest < 1e-10);
}

#[test]
fn reverse_and_diagonal_grid_requests_match() {
    for scenario in [0, 2, 3] {
        let s = oxel_ground::divide::Surface::new(20261220, scenario);
        for origin in [0, -16, 45_308_000, 1_i128 << 76, -(1_i128 << 76)] {
            for (sx, sz) in [(16, 0), (-16, 16), (16, -16), (-16, -16), (0, -16)] {
                for j in -2..=2 {
                    let a = s.at(origin + j, -origin + j);
                    let b = s.grid(origin + sx, -origin + sz, (j - sx) as f64, (j - sz) as f64);
                    assert_eq!(a, b);
                }
            }
        }
    }
}

/// A box with finer cells asks for columns.
#[test]
fn a_column_holds_the_height_and_the_open_water() {
    use oxel_ground::divide::Divide;
    use oxel_ground::{Cells, Domain};
    for (scenario, z) in [
        (Scenario::DamBreak, 0.),
        (Scenario::ProvingGround, 16.2),
        (Scenario::Rollover, -4.),
    ] {
        let whole = open(scenario, 42);
        let fine = Domain::new_box_of(
            Cells::Halved(1),
            Divide::new(scenario, 42),
            [[-1., z - 1.], [1., z + 1.]],
        );
        for i in -3..=3 {
            let p = Location::new(0., 0., z).translated([i as f64 * CELL, 0., 0.]);
            let c = p.cell;
            let p = Location::at_cell(c[0], c[1]).translated([0.5 * CELL, 0., 0.5 * CELL]);
            let (a, b) = (whole.sample(p), fine.sample(p));
            assert!(
                (a.height - b.height).abs() < 1e-9 && (a.water - b.water).abs() < 1e-9,
                "{scenario:?} {i}: {} {} and {} {}",
                a.height,
                a.water,
                b.height,
                b.water
            );
        }
    }
}

/// A valley that nobody has touched lies still, once the pickup has sunk into the track
/// by a hair. The ford wakes when a wheel gets there.
#[test]
fn the_map_begins_at_rest() {
    let mut w = open(Scenario::ProvingGround, 42);
    let shore = |w: &oxel_ground::Domain| -> Vec<_> {
        let cells = (-200..200)
            .step_by(3)
            .flat_map(|x| (70..160).map(move |z| [x, z]));
        cells
            .map(|[x, z]| {
                let s = w.sample(Location::at_cell(x, z).translated([CELL * 0.5, 0., CELL * 0.5]));
                (s.water, s.moisture, s.height)
            })
            .collect()
    };
    let before = shore(&w);
    let mut last = 0;
    for tick in 1..=600 {
        w.step(
            1. / 60.,
            oxel_ground::Controls {
                brake: true,
                ..Default::default()
            },
        );
        let d = w.diagnostics();
        if d.water_cells > 0 || d.dynamic_tiles > 0 {
            last = tick;
        }
    }
    eprintln!("the last tile came to rest after {last} ticks");
    assert!(last < 300, "something still moves at tick {last}");
    assert!(shore(&w) == before, "the creek or its shore has moved");
}
