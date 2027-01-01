//! Dormancy is a physical state. These controls vary only the lifetime
//! of an observer's cache, including overlap *before* the truck departs.
use oxel_ground::divide::{Divide, Scenario, open};
use oxel_ground::{Brush, CELL, Controls, Domain, Location, Material, Tool};

const DT: f64 = 1. / 60.;
/// A tile works out what air, snow, water and soil exchange once in so many seconds.
const TURN: f64 = 0.25;
/// Where new snow starts at 0 °C.
fn mild(scenario: Scenario) -> Domain {
    Domain::new_with_pickup(Divide::new(scenario, 42).in_air(8.))
}
fn far() -> Location {
    Location::at_cell(1 << 82, -(1 << 83))
}
fn camera() -> Location {
    Location::at_cell(-(1 << 91), 1 << 92)
}
fn advance(w: &mut Domain) {
    w.step(
        DT,
        Controls {
            brake: true,
            ..Default::default()
        },
    );
}

/// Ground is rounded once when it is put away. Its total stays, but the ice and
/// the water of one cell can change by up to this many metres.
const STEP: f64 = 1. / 65536.;

fn check_balance(w: &Domain) {
    let d = w.diagnostics();
    assert_eq!(d.cut_steps, 0, "something ran too fast");
    let inv = w.inventory();
    let error = inv.water_equivalent_m3() - d.edit_water_m3 - d.weather_m3 - d.tide_m3;
    assert!(error.abs() < 1e-8, "water residual {error:?}");
    for (m, edit) in inv.minerals_m3.into_iter().zip(d.edit_minerals_m3) {
        assert!((m - edit).abs() < 1e-8, "mineral {m} vs {edit}");
    }
}

#[test]
fn a_guard_retained_before_departure_has_the_same_wave_clock_as_an_evicted_one() {
    let setup = |p| {
        let mut w = open(Scenario::DamBreak, 42);
        w.set_observer(p);
        w.relocate(far(), 0.);
        w
    };
    let mut near = setup(Location::new(0., 0., 4.));
    let mut away = setup(camera());
    let mut first = None;
    let mut peak = 0f64;
    for k in 1..=150 {
        advance(&mut near);
        advance(&mut away);
        let graph = |w: &Domain| {
            let d = w.diagnostics();
            (d.dynamic_tiles, d.active_tiles, d.active_cells)
        };
        let (a, b) = (graph(&near), graph(&away));
        if a != b {
            first.get_or_insert((k, a, b));
        }
        peak = peak.max(away.sample(Location::new(0., 0., 4.)).flow[1]);
    }
    let (mut pitch, mut depth, mut speed) = (0, 0f64, 0f64);
    for i in -54..=54 {
        for j in -44..=46 {
            let p = Location::new(i as f64 * 4. * CELL, 0., j as f64 * 4. * CELL);
            let (a, b) = (near.sample(p), away.sample(p));
            pitch += usize::from(near.active_pitch(p) != away.active_pitch(p));
            depth = depth.max((a.water - b.water).abs());
            speed = speed
                .max((a.flow[0] - b.flow[0]).abs())
                .max((a.flow[1] - b.flow[1]).abs());
        }
    }
    eprintln!(
        "gate peak={peak} m/s graph={first:?}, 9919 gauges: pitch={pitch}, max dh={depth}, max du={speed}"
    );
    for w in [&near, &away] {
        check_balance(w);
    }
    assert!(peak > 1.);
    assert_eq!((first, pitch, depth, speed), (None, 0, 0., 0.));
}

#[test]
fn a_pour_cannot_inherit_elapsed_time_from_the_old_truck_footprint() {
    let setup = |p| {
        let mut w = open(Scenario::Rollover, 42);
        w.set_observer(p);
        w.relocate(far(), 0.);
        w
    };
    let mut watched = setup(Location::new(0., 0., 11.25));
    let mut away = setup(camera());
    let mut first = None;
    let mut peak = 0f64;
    for k in 0..300 {
        for w in [&mut watched, &mut away] {
            if k < 16 {
                w.brush(
                    Location::new(0., 0., -11.25),
                    Brush {
                        tool: Tool::PourWater,
                        radius: 2.5,
                        strength: 12.,
                        ..Default::default()
                    },
                    DT,
                );
            }
            if k == 260 {
                w.follow();
            }
            advance(w);
        }
        if watched.diagnostics().active_cells != away.diagnostics().active_cells {
            first.get_or_insert(k);
        }
        for z in [9., 11.25, 13.5] {
            let p = Location::new(0., 0., z);
            peak = peak.max((watched.sample(p).water - away.sample(p).water).abs());
        }
    }
    eprintln!("pour first {first:?}, max dh={peak}");
    for w in [&watched, &away] {
        check_balance(w);
    }
    assert_eq!((first, peak), (None, 0.));
}

#[test]
fn a_parked_release_leaves_the_separate_regional_water_table_at_rest() {
    let mut w = open(Scenario::DamBreak, 42);
    let gauges = [-25., 25.].map(|x| Location::new(x, 0., 18.));
    let initial = gauges.map(|p| w.sample(p).water);
    let mut peak = 0f64;
    for _ in 0..660 {
        advance(&mut w);
        for (p, h) in gauges.into_iter().zip(initial) {
            let q = w.sample(p);
            peak = peak
                .max((q.water - h).abs())
                .max(q.flow[0].hypot(q.flow[1]));
        }
    }
    check_balance(&w);
    eprintln!(
        "regional water={initial:?} change={peak}, active={}",
        w.diagnostics().active_tiles
    );
    assert!(initial.iter().all(|d| *d > 0.01));
    assert!(peak < 1e-10, "a second, unforced river started flowing");
}

#[test]
fn warming_a_deposited_pack_continues_beyond_the_mechanical_wake() {
    let p = Location::new(0., 0., -8.);
    let mut w = mild(Scenario::Rollover);
    w.set_observer(camera());
    w.relocate(far(), 0.);
    w.set_weather(0., 25., false);
    w.release_column(p, 0.8, 0.2, Material::Snow);
    let mut series = vec![w.sample(p).snow_swe];
    for i in 1u32..=600 {
        advance(&mut w);
        if [300, 360, 600].contains(&i) {
            series.push(w.sample(p).snow_swe);
        }
    }
    check_balance(&w);
    eprintln!("SWE at 0, 5, 6 and 10 s {series:?}");
    assert!((series[0] - 0.03).abs() < 1e-12);
    assert!(series[2] - series[3] > 2.9e-6);
}

#[test]
#[ignore = "Thirty seconds, including a moving gate and quiescent neighbouring catchments"]
fn parked_regional_water_stays_level_over_thirty_seconds() {
    let start = std::time::Instant::now();
    let mut w = open(Scenario::DamBreak, 42);
    let g: Vec<_> = (-50i32..=50)
        .filter(|x| x.abs() >= 9)
        .flat_map(|x| (10..=26).map(move |z| Location::new(x as f64, 0., z as f64)))
        .collect();
    let initial: Vec<_> = g.iter().map(|&p| w.sample(p).water).collect();
    let mut peak = 0f64;
    let mut dh = 0f64;
    let mut gate = 0f64;
    let mut history = Vec::new();
    let mut worst = None;
    for i in 1..=1800 {
        advance(&mut w);
        gate = gate.max(w.sample(Location::new(0., 0., 4.)).flow[1]);
        if i % 60 != 0 {
            continue;
        }
        for (&p, &h) in g.iter().zip(&initial) {
            let q = w.sample(p);
            dh = dh.max((q.water - h).abs());
            let speed = q.flow[0].hypot(q.flow[1]);
            if speed > peak {
                worst = Some((i, p));
                peak = speed;
            }
        }
        if i % 300 == 0 {
            let lateral = (1..100)
                .rev()
                .find(|&i| {
                    w.active_pitch(Location::new(i as f64 * 2.25, 0., 18.))
                        .is_some()
                })
                .unwrap_or(0);
            let d = w.diagnostics();
            history.push((lateral, d.active_tiles, d.active_cells));
            check_balance(&w);
        }
    }
    eprintln!(
        "{:.2}s gate={gate}, max dh={dh} du={peak} where={worst:?}, lateral and active counts={history:?}",
        start.elapsed().as_secs_f64()
    );
    assert!(gate > 1.);
    assert!(dh < 1e-9 && peak < 1e-9);
}

#[test]
fn dormant_snow_restarts_thaws_and_refreezes_on_the_atmospheric_clock() {
    // At the flat centre neither gravity nor runoff is involved. The
    // retained-liquid limit greatly exceeds this 10 s heat input.
    let p = Location::new(0., 0., -8.);
    let driver = Location::at_cell(1 << 80, -(1 << 80));
    for (initial, changed) in [(25., -25.), (0., 25.), (0., 0.)] {
        let setup = |observer| {
            let mut w = mild(Scenario::Rollover);
            w.relocate(driver, 0.);
            w.set_observer(observer);
            w.set_weather(0., initial, false);
            w.release_column(p, 0.8, 0.2, Material::Snow);
            w
        };
        let mut near = setup(p);
        let mut away = setup(camera());
        let mut worst = 0f64;
        let mut rounded = 0.;
        let mut samples = Vec::new();
        for i in 1u32..=600 {
            for w in [&mut near, &mut away] {
                if i == 361 {
                    w.set_weather(0., changed, false);
                }
                advance(w);
            }
            let q = away.sample(p);
            let heat = (i.min(360) as f64 * initial + i.saturating_sub(360u32) as f64 * changed)
                * 10.
                * DT;
            let expected = 0.030 - heat.max(0.) / (334000. * 1000.);
            if i <= 360 && initial <= 0. {
                rounded = q.snow_swe - expected;
                assert!(rounded.abs() < STEP);
            }
            // It melts in turns, and when the air changes the turn that is due has the new one.
            let late = q.snow_swe - expected - rounded;
            assert!(
                (-1e-10..250. * (TURN + DT) / 334e6).contains(&late),
                "{late} m at tick {i}"
            );
            worst = worst.max(late.abs());
            assert_eq!(near.sample(p).snow_swe, q.snow_swe);
            assert_eq!(near.active_pitch(p), away.active_pitch(p));
            if i % 120 == 0 {
                samples.push((i, q.snow_swe, away.active_pitch(p)));
            }
        }
        eprintln!("{initial}->{changed} C: {samples:?} peak SWE error {worst} m");
        for w in [&near, &away] {
            check_balance(w);
        }
    }
}

#[test]
fn an_inlet_continues_forcing_after_both_centres_leave() {
    let p = Location::new(20.17, 0., 0.);
    let setup = |observer| {
        let mut w = open(Scenario::SandcastleCoast, 42);
        w.set_observer(observer);
        w.set_weather(0., 16., true);
        w.relocate(far(), 0.);
        w
    };
    let mut near = setup(p);
    let mut away = setup(camera());
    let mut start = 0.;
    for i in 1..=360 {
        for w in [&mut near, &mut away] {
            advance(w);
        }
        assert_eq!(near.diagnostics().tide_m3, away.diagnostics().tide_m3);
        assert_eq!(near.active_pitch(p), away.active_pitch(p));
        let a = near.sample(p);
        let b = away.sample(p);
        assert_eq!((a.water, a.flow), (b.water, b.flow));
        if i == 120 {
            start = away.diagnostics().tide_m3;
        }
    }
    eprintln!(
        "inlet at 2 and 6 seconds {start} {}",
        away.diagnostics().tide_m3
    );
    assert!(start > 0. && away.diagnostics().tide_m3 > start);
    for w in [&near, &away] {
        check_balance(w);
    }
}

#[test]
fn sub_repose_snow_restarts_equally_in_archive_and_cache() {
    let p = Location::new(0., 0., -8.);
    let setup = |eye| {
        let mut w = mild(Scenario::Rollover);
        w.relocate(far(), 0.);
        w.set_observer(eye);
        w.set_weather(0., 0., false);
        w.release_column(p, 0.8, 0.1, Material::Snow);
        for _ in 0..360 {
            advance(&mut w);
        }
        w
    };
    let mut near = setup(p);
    let mut away = setup(camera());
    assert!(away.residency().1 > 0);
    let ice = away.sample(p).snow_swe;
    for w in [&mut near, &mut away] {
        assert_eq!(w.active_pitch(p), None);
        assert_eq!(w.sample(p).snow_swe, ice);
        assert!((ice - 0.015).abs() < STEP);
        w.set_weather(0., 25., false);
    }
    assert_eq!(
        near.active_pitch(p),
        away.active_pitch(p),
        "set_weather changed pitch by cache residence"
    );
    for t in 1..=240 {
        for w in [&mut near, &mut away] {
            advance(w);
        }
        assert_eq!(near.active_pitch(p), away.active_pitch(p));
        assert_eq!(near.sample(p).snow_swe, away.sample(p).snow_swe);
        let melts = |seconds: f64| 250. * seconds / 334e6;
        let late = away.sample(p).snow_swe - (ice - melts(t as f64 * DT));
        assert!(
            (-1e-12..melts(TURN)).contains(&late),
            "{late} m of ice are left too long"
        );
        // Until its first drop the pack melts by itself, without the solver.
        assert!(away.diagnostics().offscreen_tiles > 0 || away.sampling().held > 0);
    }
    for w in [&near, &away] {
        check_balance(w);
    }
}

#[test]
fn a_one_cell_thaw_keeps_its_receiver_until_the_runoff_can_flow() {
    // Last cell of a patch. Melt from a film cannot leave through
    // the east face until a receiver exists, even if it is at rest.
    let p = Location::new(-0.5 * CELL, 0., -56.5 * CELL);
    let east = p.translated([CELL, 0., 0.]);
    let mut w = mild(Scenario::Rollover);
    w.set_observer(camera());
    w.relocate(far(), 0.);
    w.set_weather(0., 25., false);
    w.release_column(p, 0.06, 32e-6, Material::Snow);
    let mut seen_ice = false;
    let mut last = 0;
    for tick in 1..=300 {
        advance(&mut w);
        let q = w.sample(p);
        if q.snow_swe > 0. {
            seen_ice = true;
            last = tick;
        }
        if [180, 192, 210, 219, 220, 221, 222, 240, 300].contains(&tick) {
            eprintln!(
                "thin {tick} ice={:.12e} h={:.12e} east={:.12e} pitch={:?}/{:?}",
                q.snow_swe,
                q.water,
                w.sample(east).water,
                w.active_pitch(p),
                w.active_pitch(east)
            );
        }
    }
    // Disk area, not the surrounding 9/64 m square, sets the ice stock.
    let count = (0.15 * 32e-6 * std::f64::consts::PI * 0.06f64.powi(2) / CELL.powi(2) * 334e6
        / (250. * DT))
        .ceil() as i32;
    assert!(
        seen_ice && last + 1 >= count && f64::from(last + 1 - count) * DT < TURN,
        "last frozen tick {last}, burn-through at {count}"
    );
    assert_eq!(w.sample(p).snow_swe, 0.);
    assert!(w.active_pitch(p).is_some() && w.active_pitch(east).is_some());
    assert!(w.sample(east).water > 0.);
    check_balance(&w);
}

#[test]
#[ignore = "CPU profile of a 1200-step proving-ground drive at ambient, cold and warm air"]
fn profile_thermal_drive() {
    use oxel_ground::TyreKind;
    use std::time::Instant;
    // 724-step throttle-and-brake drive sequence,
    // followed by a stationary interval with the brakes still applied.
    let air = std::env::var("DRIVE_AIR_C")
        .unwrap_or_else(|_| "25".into())
        .parse::<f64>()
        .unwrap();
    let mut w = open(Scenario::ProvingGround, 42);
    w.set_weather(0., air, false);
    let mut samples = Vec::new();
    let mut peak_error = 0f64;
    for tick in 1..=1200 {
        let ctrl = Controls {
            tyre: if tick < 42 {
                TyreKind::AllTerrain
            } else {
                TyreKind::OffRoad
            },
            throttle: f64::from((56..661).contains(&tick)),
            brake: tick >= 667,
            four_wheel_drive: true,
            ..Default::default()
        };
        let t = Instant::now();
        w.step(DT, ctrl);
        let ms = t.elapsed().as_secs_f64() * 1000.;
        let d = w.diagnostics();
        assert!(d.is_finite(), "nonfinite diagnostics at {tick}");
        if tick % 60 == 0 || tick == 724 {
            let error =
                (w.inventory().water_equivalent_m3() - d.edit_water_m3 - d.weather_m3 - d.tide_m3)
                    .abs();
            peak_error = peak_error.max(error);
            check_balance(&w);
        }
        if tick >= 31 {
            samples.push((
                ms,
                d.active_tiles,
                d.active_cells,
                d.dynamic_tiles,
                d.offscreen_tiles,
            ));
        }
        if [509, 629, 724, 900, 1200].contains(&tick) {
            let mut times = samples.iter().map(|v| v.0).collect::<Vec<_>>();
            times.sort_by(f64::total_cmp);
            let (_, a, c, r, o) = samples[samples.len() - 1];
            let p = w.pose().position.relative_to(Location::ZERO);
            let (_, cold, bytes) = w.residency();
            eprintln!(
                "DRIVE,{air},{tick},{},{:.5},{:.5},{a},{c},{r},{o},{cold},{bytes},{:.9},{:.9},{:.9},{peak_error:.3e}",
                samples.len(),
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                p[0],
                p[1],
                p[2]
            );
            samples.clear();
        }
    }
}

#[test]
fn dormant_dry_pack_wakes_before_the_first_warm_phase_step() {
    // At 1.3 mm the cold content of this pack delays onset by about
    // three seconds. The settled footprint has no material in motion.
    let p = Location::new(0., 0., -8.);
    let setup = |eye| {
        let mut w = open(Scenario::Rollover, 42);
        w.set_observer(eye);
        w.relocate(far(), 0.);
        w.set_weather(0., -2., false);
        w.release_column(p, 0.8, 0.0013, Material::Snow);
        w
    };
    let mut near = setup(p);
    let mut away = setup(camera());
    for _ in 0..360 {
        advance(&mut near);
        advance(&mut away);
    }
    assert_eq!(near.active_pitch(p), None);
    assert_eq!(away.active_pitch(p), None);
    let stored = away.sample(p);
    assert!((stored.snow_swe - 0.0013 * 0.15).abs() < STEP);
    let mut reference = oxel_hydro::Column {
        snow_swe: stored.snow_swe,
        snow_depth: stored.snow,
        snow_temp_c: -2.,
        ..Default::default()
    };
    for w in [&mut near, &mut away] {
        w.set_weather(0., 25., false);
    }
    assert_eq!(near.active_pitch(p), away.active_pitch(p));
    let mut first = None;
    for k in 1..=300 {
        oxel_hydro::advance_column(
            &mut reference,
            oxel_hydro::Forcing {
                heat_transfer_wm2k: 10.,
                air_temp_c: 25.,
                ..Default::default()
            },
            DT,
        );
        if reference.snow_liquid > 0. {
            first.get_or_insert(k);
        }
        advance(&mut near);
        advance(&mut away);
        assert_eq!(near.active_pitch(p), away.active_pitch(p), "at step {k}");
        let observed = away.sample(p).snow_swe;
        assert_eq!(near.sample(p).snow_swe, observed);
        let late = observed - reference.snow_swe;
        assert!(
            (-1e-13..250. * TURN / 334e6).contains(&late),
            "after {k} warm steps observed {observed}, continuously forced {}",
            reference.snow_swe
        );
    }
    eprintln!("cold-start first melt on warm step {first:?}");
    // The cold that has to be overcome grows with the ice.
    let first = f64::from(first.unwrap()) * 0.0013 * 0.15 / stored.snow_swe;
    assert!((187.5..191.5).contains(&first));
    for w in [&near, &away] {
        check_balance(w);
    }
}

#[test]
fn a_thawed_cell_finishes_infiltrating_after_the_ice_disappears() {
    let p = Location::new(0., 0., -8.);
    let mut w = open(Scenario::Rollover, 42);
    w.relocate(far(), 0.);
    w.set_observer(camera());
    w.set_weather(0., 0., false);
    w.brush(
        p,
        Brush {
            tool: Tool::PourSoil,
            material: Material::Mud,
            radius: 3.,
            strength: 10.,
            moisture: 0.05,
        },
        0.05,
    );
    // Dry mud drinks the melt at once, so wet it first.
    w.brush(
        p,
        Brush {
            tool: Tool::PourWater,
            radius: 1.5,
            strength: 0.4,
            ..Default::default()
        },
        0.05,
    );
    // Use a thin pack to cross the phase boundary in under six seconds.
    w.release_column(p, 0.4, 0.00004, Material::Snow);
    for _ in 0..360 {
        advance(&mut w);
    }
    let ice = w.sample(p).snow_swe;
    assert!(ice > 0. && (ice - 0.00004 * 0.15).abs() < STEP);
    w.set_weather(0., 35., false);
    let mut at_thaw = None;
    for k in 1..=605 {
        advance(&mut w);
        let q = w.sample(p);
        if at_thaw.is_none() && q.snow_swe == 0. {
            // The film is too thin to show everywhere, so ask for the water itself.
            at_thaw = Some((k, q.liquid, q.moisture));
        }
    }
    let (k, h, theta) = at_thaw.unwrap();
    let q = w.sample(p);
    eprintln!(
        "mud thaw at {k}, h {h} -> {}, surface {theta} -> {}, pitch {:?}",
        q.liquid,
        q.moisture,
        w.active_pitch(p)
    );
    let count = (ice * 334e6 / (350. * DT)).ceil();
    assert!(
        (f64::from(k) - count).abs() * DT < TURN,
        "thawed at tick {k}, not {count}"
    );
    // Ksat=0.03 cm/h in the pure mud. At 60 Hz the post-thaw steps
    // consume 1.39 nm each, and more where the mud still pulls.
    let loss = 0.03 / 360000. * DT * (605 - k) as f64;
    assert!(h > 0. && w.active_pitch(p).is_some());
    assert!(h - q.liquid >= loss * 0.99 && q.moisture > theta);
    check_balance(&w);
}

#[test]
fn a_draining_film_preserves_cross_edge_transfer_after_mechanical_sleep() {
    let p = Location::new(-0.5 * CELL, 0., -56.5 * CELL);
    let run = |driver| {
        let mut w = open(Scenario::Rollover, 42);
        w.set_observer(camera());
        w.relocate(driver, 0.);
        w.set_weather(0., 25., false);
        w.release_column(p, 0.06, 32e-6, Material::Snow);
        let mut rows = Vec::new();
        for tick in 1..=300 {
            advance(&mut w);
            if [180, 192, 221, 222, 240, 300].contains(&tick) {
                let mut across = 0.;
                let mut total = 0.;
                let mut wet = 0;
                let mut support = 0.;
                // Exactly six-by-six tiles on the pavement. Bounded by a
                // dry ring so the eastern inventory is net face transfer.
                for z in -112..-16 {
                    for x in -48..48 {
                        let c = Location::at_cell(x, z).translated([CELL / 2., 0., CELL / 2.]);
                        let h = w.sample(c).water;
                        if x == -48 || x == 47 || z == -112 || z == -17 {
                            assert_eq!(h, 0.);
                        }
                        total += h * CELL * CELL;
                        if x >= 0 {
                            across += h * CELL * CELL;
                            wet += usize::from(h > 0.);
                            if x < 8 && (-64..-56).contains(&z) {
                                support += h / 64.;
                            }
                        }
                    }
                }
                let east = p.translated([CELL, 0., 0.]);
                let h = w.sample(east).water;
                eprintln!(
                    "FILM,{tick},{:?},{:?},{h:.15e},{support:.15e},{across:.15e},{total:.15e},{wet}",
                    w.active_pitch(p),
                    w.active_pitch(east)
                );
                rows.push((h, across, total));
            }
        }
        check_balance(&w);
        rows
    };
    let remote = run(far());
    let fine = run(p.translated([0., 0., -4.5]));
    for (a, b) in remote.iter().zip(&fine) {
        assert!((a.2 - b.2).abs() < 1e-14);
        assert!(
            (a.1 / b.1 - 1.).abs() < 0.01,
            "net flow discrepancy: {a:?}, control {b:?}"
        );
        assert!(
            (a.0 / b.0 - 1.).abs() < 0.01,
            "discrepancy on first receiver: {a:?}, control {b:?}"
        );
    }
}

// Continuous control and retreating driver get precisely the same heat
// impulses. The change to a longer step occurs on the frame the deposit
// would first leave the truck's last ring. The origin has no earlier
// dormant intervals that could trigger a clock flush on its own.
#[test]
fn a_step_size_change_as_snow_leaves_the_window_cannot_skip_thaw() {
    let mut retreat = open(Scenario::Rollover, 42);
    let mut parked = open(Scenario::Rollover, 42);
    let [tx, tz] = retreat.pose().position.cell.map(|q| q >> 4);
    let p =
        Location::at_cell(tx * 16 + 8, (tz + 9) * 16 + 8).translated([CELL * 0.5, 0., CELL * 0.5]);
    let brake = Controls {
        brake: true,
        ..Default::default()
    };
    for w in [&mut retreat, &mut parked] {
        w.set_weather(0., -20., false);
        w.release_column(p, 0.4, 0.01, Material::Snow);
        for _ in 0..360 {
            w.step(DT, brake);
        }
        w.set_weather(0., 25., false);
        assert!(w.active_pitch(p).is_some());
    }
    // Putting the deposit away moves ice between its cells and none out of its
    // tile. Every cell gets the same heat, so the mean tells what was missed.
    let mean = |w: &Domain| {
        let corner = Location::at_cell(p.cell[0] & !15, p.cell[1] & !15);
        let cell = |i: i32| {
            corner.translated([
                ((i % 16) as f64 + 0.5) * CELL,
                0.,
                ((i / 16) as f64 + 0.5) * CELL,
            ])
        };
        (0..256).map(|i| w.sample(cell(i)).snow_swe).sum::<f64>() / 256.
    };
    let initial = mean(&parked);
    let snowy = |w: &Domain| {
        let corner = Location::at_cell(p.cell[0] & !15, p.cell[1] & !15);
        let lies = |i: &i32| {
            let at = [
                ((i % 16) as f64 + 0.5) * CELL,
                0.,
                ((i / 16) as f64 + 0.5) * CELL,
            ];
            w.sample(corner.translated(at)).snow_swe > 0.
        };
        (0..256).filter(lies).count() as f64 / 256.
    };
    let share = snowy(&parked);
    let mut retired = None;
    let mut changed = None;
    let mut thaw = None;
    let mut worst = 0f64;
    for tick in 1..=821 {
        let state = retreat.pose();
        let z = state.position;
        let to_edge = (z.cell[1] & 15) as f64 * CELL + z.local[2];
        let on_start = z.cell[1] >> 4 == tz;
        if changed.is_none()
            && on_start
            && state.velocity[2] < -0.5
            && to_edge + state.velocity[2] * DT < 0.
        {
            changed = Some(tick);
        }
        let dt = if changed.is_some() { DT } else { DT / 4. };
        retreat.step(
            dt,
            Controls {
                throttle: if on_start { -0.6 } else { 0. },
                brake: !on_start,
                four_wheel_drive: true,
                ..Default::default()
            },
        );
        parked.step(dt, brake);
        if retreat.active_pitch(p).is_none() {
            retired.get_or_insert(tick);
        }
        let reference = mean(&parked);
        if reference < initial {
            thaw.get_or_insert(tick);
        }
        worst = worst.max((mean(&retreat) - reference).abs());
    }
    eprintln!("changed={changed:?} retired={retired:?} thaw={thaw:?} max dSWE={worst:e}");
    assert!(changed.is_some() && retired.is_some() && thaw.is_some());
    assert!(retired.unwrap() < thaw.unwrap());
    // The parked world still has the tile in its solver, which gives it its heat once in a
    // turn. The other melts it evenly, so they are never further apart than one turn.
    let turn = share * 250. * TURN / 334e6;
    assert!(
        worst < turn,
        "variable-step thaw missed {worst:e} m of {turn:e}"
    );
    check_balance(&retreat);
    check_balance(&parked);
}

#[test]
fn meltwater_crosses_corners_and_prewetted_faces_at_its_source_resolution() {
    // The near driver holds the whole puddle at the original pitch.
    // The boundary of this 6x6 tile budget remains dry throughout.
    for (z, dormant, wet) in [(-49, false, false), (-64, true, false), (-57, true, true)] {
        let p = Location::at_cell(-1, z).translated([CELL / 2., 0., CELL / 2.]);
        let direction = if wet {
            0
        } else if z == -49 {
            1
        } else {
            -1
        };
        let receiver = p.translated([CELL, 0., direction as f64 * CELL]);
        let run = |driver| {
            let mut w = open(Scenario::Rollover, 42);
            w.set_observer(camera());
            // Water that nobody is near stops for good once it hardly moves, so the
            // film has to come to rest unseen in both.
            w.relocate(if wet { far() } else { driver }, 0.);
            w.set_weather(0., if dormant { 0. } else { 25. }, false);
            if wet {
                w.brush(
                    p,
                    Brush {
                        tool: Tool::PourWater,
                        radius: 0.06,
                        strength: 1e-4,
                        ..Default::default()
                    },
                    DT,
                );
                advance(&mut w);
            }
            w.release_column(p, 0.06, 32e-6, Material::Snow);
            if dormant {
                for _ in 0..300 {
                    advance(&mut w);
                }
                if wet || driver == far() {
                    assert_eq!(w.active_pitch(p), None);
                }
                if wet {
                    // More than the snow holds, so there is a film under the ice.
                    assert!(w.sample(p).water > 0. && w.sample(p).snow_swe > 0.);
                    w.relocate(driver, 0.);
                }
                w.set_weather(0., 25., false);
            }
            let mut rows = Vec::new();
            for tick in 1..=300 {
                advance(&mut w);
                if wet && tick == 1 {
                    assert_eq!(
                        (w.active_pitch(p), w.active_pitch(receiver)),
                        (Some(CELL), Some(CELL))
                    );
                }
                if ![180, 192, 221, 222, 240, 300].contains(&tick) {
                    continue;
                }
                let mut across = 0.;
                for x in 0..48 {
                    for j in -112..-16 {
                        let c = Location::at_cell(x, j).translated([CELL / 2., 0., CELL / 2.]);
                        let h = w.sample(c).water;
                        if x == 47 || j == -112 || j == -17 {
                            assert_eq!(h, 0.);
                        }
                        if wet || (j - z) * direction > 0 {
                            across += h * CELL * CELL;
                        }
                    }
                }
                check_balance(&w);
                rows.push((
                    across,
                    w.sample(receiver).water,
                    w.active_pitch(receiver),
                    w.active_pitch(p),
                ));
            }
            rows
        };
        let control = run(p.translated([0., 0., -4.5]));
        let remote = run(far());
        for (control, remote) in control.into_iter().zip(remote) {
            eprintln!(
                "melt cell [-1,{z}] dormancy={dormant} prewet={wet} fine={control:?} remote={remote:?}"
            );
            assert!(control.0 > 0. && control.1 > 0.);
            assert!(
                (remote.0 / control.0 - 1.).abs() < 0.01
                    && (remote.1 / control.1 - 1.).abs() < 0.01
            );
            assert_eq!((remote.2, remote.3), (Some(CELL), Some(CELL)));
        }
    }
}

// One pre-wetted donor. Its cold neighbour, if present, contributes no
// free water during this experiment. A 6 and an 8 tile offset exercise
// the already-loaded L2 and L3 paths before the first warm hydraulic pass.
fn wet_restart(dry_pack: bool) {
    let cell = |i, j| Location::at_cell(i, j).translated([CELL / 2., 0., CELL / 2.]);
    let p = cell(-1, -57);
    let east = cell(0, -57);
    let run = |driver| {
        let mut w = open(Scenario::Rollover, 42);
        w.set_observer(camera());
        w.relocate(far(), 0.);
        if dry_pack {
            w.set_weather(0., -10., false);
            w.release_column(cell(-10, -57), 0.5, 0.05, Material::Snow);
            for _ in 0..300 {
                advance(&mut w);
            }
        }
        w.set_weather(0., 0., false);
        w.brush(
            p,
            Brush {
                tool: Tool::PourWater,
                radius: 0.06,
                strength: 1e-4,
                ..Default::default()
            },
            DT,
        );
        advance(&mut w);
        // Too thin to keep its own melt water from the start on.
        w.release_column(p, 0.06, 0.00005, Material::Snow);
        for _ in 0..300 {
            advance(&mut w);
        }
        assert_eq!(w.active_pitch(p), None);
        w.relocate(driver, 0.);
        let before = w.active_pitch(p);
        w.set_weather(0., 25., false);
        let start = [w.active_pitch(p), w.active_pitch(east)];
        let mut early = 0.;
        for t in 1..=300 {
            advance(&mut w);
            if t == 100 {
                early = w.sample(east).water;
            }
        }
        let mut across = 0.;
        for i in 0..48 {
            for j in -112..-16 {
                across += w.sample(cell(i, j)).water * CELL * CELL;
            }
        }
        check_balance(&w);
        let samples = [early, w.sample(east).water, across];
        eprintln!(
            "dry={dry_pack} before={before:?}, initial={start:?}, h100,h300,V300={samples:?}"
        );
        (start, samples)
    };
    let fine = run(p.translated([0., 0., -4.5])).1;
    assert!(fine.into_iter().all(|x| x > 0.));
    let drivers = if dry_pack {
        vec![far()]
    } else {
        vec![Location::at_cell(-104, -56), Location::at_cell(-136, -56)]
    };
    for (support, samples) in drivers.into_iter().map(run) {
        for (got, want) in samples.into_iter().zip(fine) {
            assert!((got / want - 1.).abs() < 0.01, "{got:e} against {want:e}");
        }
        assert_eq!(support, [Some(CELL); 2]);
    }
}

#[test]
fn a_wet_melt_source_restarts_inside_the_already_active_coarse_rings() {
    wet_restart(false)
}

#[test]
fn a_wet_melt_source_is_independent_of_a_second_cold_dry_deposit() {
    wet_restart(true)
}

#[test]
fn a_prewetted_receiver_keeps_draining_after_the_last_ice_pulse() {
    // Dry soil would absorb this pulse. Use bare rock and enough snow for the
    // thaw to leave the receiver well above the one-micrometre rest threshold.
    let cell = |i, j| Location::at_cell(i, j).translated([CELL / 2., 0., CELL / 2.]);
    let p = cell(15, 42);
    let east = cell(16, 42);
    let two = cell(17, 42);
    let run = |driver| {
        let mut w = open(Scenario::Rollover, 42);
        w.set_observer(camera());
        w.relocate(far(), 0.);
        w.set_weather(0., 0., false);
        w.brush(
            east,
            Brush {
                tool: Tool::PourWater,
                radius: 0.06,
                strength: 4e-4,
                ..Default::default()
            },
            DT,
        );
        w.release_column(p, 0.06, 0.000768, Material::Snow);
        for _ in 0..360 {
            advance(&mut w);
        }
        assert_eq!(w.active_pitch(p), None);
        assert_eq!(w.active_pitch(east), None);
        assert!(w.sample(p).snow_swe > 0. && w.sample(east).water > 0.);
        w.relocate(driver, 0.);
        w.set_weather(0., 35., false);
        let thaw = (1..=9000)
            .find(|_| {
                advance(&mut w);
                w.sample(p).snow_swe == 0.
            })
            .expect("the pulse should finish melting");
        assert!(w.sample(p).water > 0.);
        let mut runoff = [[0.; 2]; 2];
        for (steps, gauge) in [60, 240].into_iter().zip(&mut runoff) {
            for _ in 0..steps {
                advance(&mut w);
            }
            *gauge = [w.sample(east).water, w.sample(two).water];
            eprintln!("thaw {thaw}, receiver and downstream depths {gauge:?} m");
            assert_eq!(w.active_pitch(east), Some(CELL));
        }
        check_balance(&w);
        assert!(runoff[1][1] > runoff[0][1], "downstream depths {runoff:?}");
        (thaw, runoff)
    };
    let (fine_thaw, fine) = run(p.translated([-2., 0., 0.]));
    let (remote_thaw, remote) = run(far());
    assert_eq!(remote_thaw, fine_thaw);
    for (got, want) in remote.into_iter().flatten().zip(fine.into_iter().flatten()) {
        assert!(
            got > 2e-6 && want > 2e-6,
            "runoff depths {got:e} vs {want:e}"
        );
        assert!((got / want - 1.).abs() < 0.01, "{got:e} vs {want:e}");
    }
}

#[test]
fn a_scheduled_thaw_preserves_a_neighbouring_drop_on_restart() {
    let centre = |i, j| Location::at_cell(i, j).translated([CELL * 0.5, 0., CELL * 0.5]);
    let snow = centre(-1, -57);
    let drop = centre(-2, -57);
    let dry = centre(-3, -58);
    let mut left = vec![];
    // Water added before the first weather tick is already moving
    // when the clock is installed. Waiting one tick first exercises
    // the genuinely dormant path and a subsequent due-time restart.
    for (eye, delay) in [
        (snow, false),
        (camera(), false),
        (snow, true),
        (camera(), true),
    ] {
        let mut w = open(Scenario::Rollover, 42);
        w.set_observer(eye);
        w.relocate(far(), 0.);
        w.set_weather(0., -2., false);
        w.release_column(snow, 0.06, 0.003, Material::Snow);
        for _ in 0..300 {
            advance(&mut w);
        }
        w.set_weather(0., 25., false);
        if delay {
            advance(&mut w);
        }
        w.brush(
            drop,
            Brush {
                tool: Tool::PourWater,
                radius: 0.06,
                strength: 5e-4,
                ..Default::default()
            },
            DT,
        );
        let mut asleep = false;
        let mut restarted = false;
        for t in 1..=500 {
            let before = w.sample(drop).water;
            let spread = w.sample(dry).water;
            advance(&mut w);
            if w.active_pitch(snow).is_none() {
                asleep = true;
            } else if asleep && !restarted {
                restarted = true;
                let after = w.sample(drop).water;
                let next = w.sample(dry).water;
                eprintln!(
                    "thaw {t}, drop {before:e} -> {after:e}, neighbour {spread:e} -> {next:e}"
                );
                assert!(before > 0. && after > before * 0.99 && next <= spread + before * 0.001);
                assert_eq!(w.active_pitch(drop), Some(CELL));
            }
        }
        if delay {
            assert!(restarted);
        } else {
            assert!(!asleep);
            left.push(w.sample(drop).water);
        }
        check_balance(&w);
    }
    // Water that never came to rest stands there the same, whoever looks.
    assert!(left[0] > 1e-6 && left[0] == left[1], "{left:?}");
}

#[test]
fn a_full_coarse_volume_of_meltwater_keeps_its_fine_receiving_faces() {
    let cell = |i, j| Location::at_cell(i, j).translated([CELL / 2., 0., CELL / 2.]);
    for soil in [false, true] {
        let run = |driver| {
            let mut w = open(Scenario::Rollover, 42);
            w.set_observer(camera());
            w.relocate(driver, 0.);
            w.set_weather(0., 0., false);
            if soil {
                // A millimetre of soaked mud. The melt fills what is left of its
                // pores, and the rest of it runs off.
                for i in -6..=-1 {
                    for j in -61..=-54 {
                        w.brush(
                            cell(i, j),
                            Brush {
                                tool: Tool::PourSoil,
                                material: Material::Mud,
                                radius: 0.06,
                                strength: 0.12,
                                moisture: 1.,
                            },
                            DT,
                        );
                    }
                }
            }
            let snow = if soil { 290e-6 } else { 32e-6 };
            for i in -4..=-1 {
                for j in -59..=-56 {
                    w.release_column(cell(i, j), 0.06, snow, Material::Snow);
                }
            }
            for _ in 0..300 {
                advance(&mut w);
            }
            w.set_weather(0., if soil { 35. } else { 25. }, false);
            let steps = if soil { 1500 } else { 450 };
            for _ in 0..steps {
                advance(&mut w);
            }
            let mut gauge = [w.sample(cell(0, -57)).water, 0., 0.];
            for i in 0..32 {
                for j in -75..-40 {
                    let v = w.sample(cell(i, j)).water * CELL * CELL;
                    gauge[1] += v;
                    if i >= 1 {
                        gauge[2] += v;
                    }
                }
            }
            eprintln!("soil={soil} h(0),V(i>=0),V(i>=1)={gauge:?}");
            check_balance(&w);
            gauge
        };
        let fine = run(cell(-1, -57).translated([0., 0., -4.5]));
        for (got, want) in run(far()).into_iter().zip(fine) {
            assert!(
                want > 0. && (got / want - 1.).abs() < 0.01,
                "{got:e} vs {want:e}"
            );
        }
    }
}
