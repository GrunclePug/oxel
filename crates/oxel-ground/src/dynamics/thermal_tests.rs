//! Fine-column references for cut cells. Transport is stopped while measuring
//! local sources, so no pressure gradient transports water into a dry bank.
use super::*;
use crate::atlas::SIDE;
use crate::divide::Scenario;
use crate::{ground::GroundCell, site::Site};
use oxel_systems::GRAVITY;

fn column_sources(
    level: usize,
    forcing: Forcing,
    initial: impl Fn(usize, usize) -> GroundCell,
) -> Atlas {
    let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
    let k = m.ensure([0; 2], 0);
    let t = &mut m.patches[k];
    for (i, c) in t.data.iter_mut().enumerate() {
        *c = initial(i % SIDE, i / SIDE);
        c.sync();
    }
    t.touch(2);
    t.wet = true;
    t.adapt(level);
    let mut solver = Dynamics::default();
    solver.network.build(&mut m);
    solver.sources(
        &mut m,
        Environment {
            forcing,
            ..Default::default()
        },
        1.,
        &mut Diagnostics::default(),
    );
    m
}

#[test]
fn an_open_tile_retires_submicron_runoff_without_losing_water() {
    for hz in [30., 60., 144.] {
        let mut map = Atlas::new(Site::new(std::sync::Arc::new(|_: [f64; 2]| {
            crate::Column::default()
        })));
        let k = map.ensure([0; 2], 0);
        let tile = &mut map.patches[k];
        let depth = 0.4e-6;
        tile.data[0].env.water.depth = depth;
        tile.touch(2);
        tile.wet = true;
        tile.draining = true;
        tile.received_drain = true;
        tile.film.mark(0);
        let mut diagnostic = Diagnostics::default();
        Dynamics::default().sources(&mut map, Environment::default(), 1. / hz, &mut diagnostic);
        let tile = &map.patches[k];
        assert_eq!(tile.data[0].env.water.depth, depth);
        assert!(
            !tile.draining && !tile.film.any(),
            "submicron runoff stayed awake at {hz} Hz"
        );
        assert_eq!(diagnostic.dynamic_tiles, 0);
    }
}

#[test]
fn a_fully_thawed_patch_has_no_residual_subgrid_sill() {
    for level in 1..=3 {
        let m = column_sources(
            level,
            Forcing {
                solar_wm2: 2e7,
                ..Default::default()
            },
            |x, z| {
                let mut c = GroundCell::default();
                if (x + z) % 4 == 0 {
                    c.env.snow_depth = 0.2;
                    c.env.snow_swe = 0.03;
                }
                c
            },
        );
        let t = &m.patches[0];
        let shape = t.shapes.last().unwrap();
        for i in 0..t.data.len() {
            let c = &t.data[i];
            assert_eq!(c.env.snow_swe, 0.);
            let dx = t.spacing();
            let speed = shape.wave_rate(i, 0.005, 0., dx);
            assert!(
                (speed - 2. * (GRAVITY * 0.005).sqrt() / dx).abs() < 1e-12,
                "level {level} ghost bank rate {speed}"
            );
            for h in shape.split(i, 0.005) {
                assert!((h - 0.005).abs() < 1e-14);
            }
        }
    }
}

#[test]
fn a_virgin_regional_bank_stays_out_of_the_delta_archive() {
    let site = Site::divide(Scenario::DamBreak, 42);
    let mut m = Atlas::new(site.clone());
    for x in 6..26 {
        for z in 6..10 {
            m.ensure([x, z], 2);
        }
    }
    let mut solver = Dynamics::default();
    solver.network.build(&mut m);
    let forcing = Forcing {
        heat_transfer_wm2k: 10.,
        air_temp_c: site.temperature(),
        ..Default::default()
    };
    solver.sources(
        &mut m,
        Environment {
            forcing,
            ..Default::default()
        },
        1. / 60.,
        &mut Diagnostics::default(),
    );
    let changed = m.patches.iter().filter(|t| t.altered).count();
    assert_eq!(
        changed, 0,
        "an untouched river should stay reconstructible from its key"
    );
}

#[test]
fn retained_melt_leaves_the_flow_graph_until_the_first_possible_drop() {
    let f = Forcing {
        air_temp_c: 5.,
        heat_transfer_wm2k: 10.,
        ..Default::default()
    };
    let mut m = column_sources(2, f, |x, _| {
        let mut c = GroundCell::default();
        c.env.snow_depth = 0.10;
        c.env.snow_swe = 0.015;
        c.env.snow_temp_c = if x % 2 == 0 { -3. } else { 0. };
        c
    });
    let far = Location::at_cell(1 << 82, -(1 << 83));
    let melt = m.full([1, 0]).env;
    assert!(melt.snow_liquid > 0. && melt.water.depth == 0.);
    m.activate(far, far);
    assert!(
        !m.ids.contains_key(&[0, 0]),
        "snow holding all its melt still needs hydraulic faces"
    );
    m.ensure([0, 0], 0);
    assert_eq!(m.full([1, 0]).env, melt);
}

#[test]
fn a_warming_snowpack_over_damp_soil_is_held_by_sampling() {
    let f = Forcing {
        air_temp_c: 5.,
        heat_transfer_wm2k: 10.,
        ..Default::default()
    };
    let cell = |x: usize, _| {
        let mut c = GroundCell::default();
        c.layer.soil = [0., 0.2, 0.2, 0.];
        c.sync();
        c.env.pore_water = 0.5 * c.env.pore_capacity();
        c.layer.moisture = c.surface_moisture(&Default::default());
        c.env.snow_depth = 0.10;
        c.env.snow_swe = 0.015;
        c.env.snow_temp_c = if x.is_multiple_of(2) { -3. } else { 0. };
        c
    };
    let mut m = column_sources(2, f, cell);
    let far = Location::at_cell(1 << 82, -(1 << 83));
    let before = m.full([1, 0]);
    assert!(
        before.env.snow_liquid > 0. && before.env.pore_water > 0. && before.env.water.depth == 0.
    );
    m.activate(far, far);
    assert!(
        !m.ids.contains_key(&[0, 0]),
        "retaining snow over damp soil should retire into heat sampling"
    );
    // Advance 1.5 s at 30, 60 and 144 Hz and match an always-active tile.
    let mut direct = column_sources(2, f, cell);
    let mut solver = Dynamics {
        asks: Asks::All,
        ..Default::default()
    };
    solver.network.build(&mut direct);
    for step in 0..90 {
        let now = Forcing {
            time_s: (step + 1) as f64 / 60.,
            ..f
        };
        direct.prepare_climate(now, 1. / 60.);
        solver.sources(
            &mut direct,
            Environment {
                forcing: now,
                ..Default::default()
            },
            1. / 60.,
            &mut Diagnostics::default(),
        );
    }
    let want = direct.full([1, 0]);
    for hz in [30, 60, 144] {
        let mut sampled = column_sources(2, f, cell);
        sampled.activate(far, far);
        assert!(!sampled.ids.contains_key(&[0, 0]));
        let dt = 1. / hz as f64;
        for _ in 0..(hz * 3 / 2) {
            sampled.prepare_climate(f, dt);
            sampled.end_climate(f, dt);
        }
        sampled.ensure([0, 0], 0);
        let got = sampled.full([1, 0]);
        assert!((got.env.snow_swe - want.env.snow_swe).abs() < 1e-12);
        assert!((got.env.snow_liquid - want.env.snow_liquid).abs() < 1e-12);
        assert_eq!(got.env.pore_water, want.env.pore_water);
        assert_eq!(got.layer.moisture, want.layer.moisture);
    }
}

#[test]
fn a_dry_cold_pack_keeps_cooling_without_a_remote_flux_graph() {
    let f = Forcing {
        heat_transfer_wm2k: 10.,
        air_temp_c: -21.,
        ..Default::default()
    };
    let mut m = column_sources(2, f, |x, _| {
        let mut c = GroundCell::default();
        c.env.snow_depth = 0.10;
        c.env.snow_swe = 0.015;
        c.env.snow_temp_c = if x % 2 == 0 { -4. } else { 0. };
        c
    });
    let far = crate::Location::at_cell(1 << 82, -(1 << 83));
    m.activate(far, far);
    assert!(
        !m.ids.contains_key(&[0, 0]),
        "dry heat exchange kept a remote flux graph alive"
    );
    let mut solver = Dynamics::default();
    let mut d = Diagnostics::default();
    let steps = 12;
    for _ in 0..steps {
        solver.network.build(&mut m);
        solver.sources(
            &mut m,
            Environment {
                forcing: f,
                truck: far,
                ..Default::default()
            },
            1.,
            &mut d,
        );
    }
    m.ensure([0, 0], 0);
    for x in 0..=1 {
        let t0 = if x == 0 { -4. } else { 0. };
        let expected = -21. + (t0 + 21.) * (-10. / 31500. * f64::from(steps + 1)).exp();
        let c = m.full([x, 0]).env;
        // Putting it away once rounds it to 1/65536 degree.
        assert!(
            (c.snow_temp_c - expected).abs() < 1e-5,
            "T={}, expected {expected}",
            c.snow_temp_c
        );
        assert_eq!(c.snow_swe, 0.015);
    }
}

#[test]
fn dry_enthalpy_follows_the_clock_through_rebases_step_and_air_changes() {
    use crate::Location;
    let driver = Location::at_cell(1 << 85, -(1 << 86));
    for retain in [false, true] {
        let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let i = m.ensure([0, 0], 0);
        let t = &mut m.patches[i];
        let c = &mut t.data[0];
        c.env.snow_swe = 0.00011;
        c.env.snow_depth = c.env.snow_swe / 0.15;
        c.env.snow_temp_c = -1.6;
        c.sync();
        let mut control = c.env;
        t.touch(3);
        t.thermal = true;
        // The law itself, without the turns of the tiles.
        let mut solver = Dynamics {
            asks: Asks::All,
            ..Default::default()
        };
        let mut d = Diagnostics::default();
        let mut paused = 0;
        let mut first = 0;
        for k in 1..=145 {
            let dt = if k < 43 { 1. / 60. } else { 1. / 90. };
            let f = Forcing {
                heat_transfer_wm2k: 10.,
                air_temp_c: if k < 30 { -8. } else { 35. },
                ..Default::default()
            };
            if k == 30 {
                m.temperature_changed(true);
            }
            m.begin_climate(f);
            let eye = if retain && k % 13 < 7 {
                Location::ZERO
            } else {
                driver
            };
            m.activate(driver, eye);
            if m.ids.get(&[0, 0]).is_none_or(|&id| !m.patches[id].active) {
                paused += 1;
            }
            solver.network.build(&mut m);
            solver.sources(
                &mut m,
                Environment {
                    forcing: f,
                    truck: driver,
                    ..Default::default()
                },
                dt,
                &mut d,
            );
            oxel_hydro::advance_column(&mut control, f, dt);
            let e = m.full([0, 0]).env;
            if control.snow_liquid > 0. && first == 0 {
                first = k;
            }
            // Every rest rounds to 1/65536 degree, as much cold as melts 5e-12 m.
            assert!(
                (e.snow_temp_c - control.snow_temp_c).abs() < 3e-5,
                "T at {k}"
            );
            assert!((e.snow_swe - control.snow_swe).abs() < 5e-11, "SWE at {k}");
            assert!(
                (e.snow_liquid - control.snow_liquid).abs() < 5e-11,
                "retention at {k}"
            );
        }
        assert!(
            paused > 70 && first > 70,
            "slept {paused} ticks, first melt {first}"
        );
    }
}

/// Rain on sand with a pool, on snow, and on a slope of dirt. A tile exchanges what
/// piled up in a quarter of a second at once. Nothing gets lost by that, and what is in
/// the ground, on it and in the snow is the same as in small steps but for one turn.
#[test]
fn a_tile_that_waits_for_its_turn_loses_nothing() {
    let forcing = Forcing {
        rain_mps: 20e-3 / 3600.,
        air_temp_c: 8.,
        heat_transfer_wm2k: 25.,
        ..Default::default()
    };
    let ground = |x: usize, z: usize| {
        let mut c = GroundCell::default();
        c.layer.soil = [0., 0., 0.3, 0.];
        c.layer.bed = 0.01 * (z as f64);
        if x < 6 {
            c.env.snow_swe = 0.004;
            c.env.snow_depth = 0.02;
            c.env.snow_temp_c = -0.3;
        } else if x > 11 {
            c.env.water.depth = 0.05;
        }
        c
    };
    for level in 0..=2 {
        for dt in [1. / 60., 1. / 144.] {
            let [turns, steps] = [Asks::Few, Asks::All].map(|asks| {
                let mut m = column_sources(level, forcing, ground);
                let mut solver = Dynamics {
                    asks,
                    ..Default::default()
                };
                let mut d = Diagnostics::default();
                let mut exchanges = 0;
                for _ in 0..(6. / dt) as usize {
                    solver.network.build(&mut m);
                    solver.sources(
                        &mut m,
                        Environment {
                            forcing,
                            ..Default::default()
                        },
                        dt,
                        &mut d,
                    );
                    m.now += dt;
                    exchanges += usize::from(m.patches[0].pace.waits == 0.);
                }
                let e = m.patches[0].data.iter().map(|c| c.env).collect::<Vec<_>>();
                let area = m.patches[0].area();
                let sum = |of: fn(&oxel_hydro::Column) -> f64| e.iter().map(of).sum::<f64>() * area;
                let stocks = [
                    sum(|e| e.water.depth),
                    sum(|e| e.pore_water),
                    sum(|e| e.snow_swe),
                    sum(|e| e.snow_liquid),
                ];
                (stocks, d.weather_m3, exchanges)
            });
            println!("level {level}, step {dt:.4}: {turns:?} and {steps:?}");
            assert!(
                turns.2 * 2 < steps.2,
                "{} turns in {} steps",
                turns.2,
                steps.2
            );
            // What fell in one turn on 5 m².
            let turn = forcing.rain_mps * EXCHANGE * crate::atlas::TILE.powi(2);
            assert!(
                (turns.1 - steps.1).abs() < 1.01 * turn,
                "{} m³ of rain, not {}",
                turns.1,
                steps.1
            );
            for (k, (a, b)) in turns.0.into_iter().zip(steps.0).enumerate() {
                assert!(
                    (a - b).abs() < 0.02 * b + 2. * turn,
                    "stock {k}: {a} m³, not {b}"
                );
            }
            // Both started alike, and each books its own rain.
            let all =
                |(stocks, rain, _): &([f64; 4], f64, usize)| stocks.iter().sum::<f64>() - rain;
            assert!(
                (all(&turns) - all(&steps)).abs() < 1e-12,
                "water was lost or won"
            );
        }
    }
}

/// Dry snow has its turn once a second, and then it is as warm as if it had been
/// asked in every tick. A change of the weather ends the wait of all.
#[test]
fn snow_that_only_warms_catches_up_exactly() {
    use crate::Controls;
    let air = |tick: usize| if tick < 200 { -3. } else { -9. };
    let mut worlds = [Asks::Few, Asks::All].map(|asks| {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let dynamics = w.tick.dynamics.clone();
        w.tick.graph.edit(&dynamics).asks = asks;
        w
    });
    let mut asked = [0; 2];
    // How many kelvins the snow lies apart at most, when, where, and how much of it there is:
    // dry and left alone, dry, wet once.
    let mut apart = [(0f64, 0, [0; 2], 0.); 3];
    let mut wetted = std::collections::HashSet::new();
    // Since which tick each world has each tile, and how often they differed in that.
    let mut since = [(); 2].map(|_| std::collections::HashMap::new());
    let mut late = 0;
    for tick in 0..400 {
        for (w, asked) in worlds.iter_mut().zip(&mut asked) {
            w.set_weather(0., air(tick), false);
            w.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Controls::default()
                },
            );
            *asked += w
                .bed
                .map
                .patches
                .iter()
                .filter(|t| t.conducting && t.pace.waits == 0.)
                .count();
        }
        let wet = |c: &GroundCell| {
            c.env.water.depth != 0.
                || c.env.snow_liquid != 0.
                || c.env.pore_water != 0.
                || c.env.stress_pa != 0.
        };
        for t in worlds.iter().flat_map(|w| &w.bed.map.patches) {
            if !wetted.contains(&t.key) && t.data.iter().any(wet) {
                wetted.insert(t.key);
            }
        }
        for (w, since) in worlds.iter().zip(&mut since) {
            since.retain(|key, _| w.bed.map.ids.contains_key(key));
            for key in w.bed.map.ids.keys() {
                since.entry(*key).or_insert(tick);
            }
        }
        let [a, b] = &worlds;
        let mut warmed = 0;
        for s in a.bed.map.patches.iter().filter(|s| s.pace.waits == 0.) {
            // Beside water the two worlds may differ in when a tile becomes coarse.
            let Some(t) = b.bed.map.ids.get(&s.key).map(|&k| &b.bed.map.patches[k]) else {
                continue;
            };
            if s.level != t.level {
                continue;
            }
            // A wave can bring one in earlier in one of them, and there its snow has
            // cooled for longer.
            if since[0][&s.key] != since[1][&s.key] {
                late += 1;
                continue;
            }
            // Ground that was put away came back in steps, each world at its own time. And
            // what a wheel presses while it waits, it warms as it lies afterwards.
            let touched = s.saved.is_some() || t.saved.is_some() || s.awake > 0.;
            // On wet ground and in wet snow the laws depend a little on the length of a step,
            // and what they left there stays when it has frozen. Less than a millimetre of
            // it counts for its share.
            let damp = wetted.contains(&s.key);
            let kind = if damp { 2 } else { usize::from(touched) };
            for (x, y) in s.data.iter().zip(&t.data[..]) {
                let share = if damp {
                    (x.env.snow_swe / 1e-3).min(1.)
                } else {
                    1.
                };
                let here = share * (x.env.snow_temp_c - y.env.snow_temp_c).abs();
                if here > apart[kind].0 {
                    apart[kind] = (here, tick, s.key, x.env.snow_swe);
                }
                warmed += usize::from(!damp && y.env.snow_swe > 0. && y.env.snow_temp_c != -2.);
            }
        }
        assert!(
            tick != 200 || warmed > 5_000,
            "all caught up when the air changed, not {warmed} cells"
        );
        if tick == 200 {
            println!("{warmed} cells of dry snow, {} wet tiles", wetted.len());
        }
    }
    println!("{apart:?}, asked {asked:?}, {late} times another age");
    assert!(late < 200, "{late} times a tile was older in one world");
    assert!(
        apart[0].0 < 1e-12 && apart[1].0 < 1e-4 && apart[2].0 < 0.05,
        "K, tick, tile and snow: {apart:?}"
    );
    // Where the ground below is wet, the snow has its turn four times a second.
    assert!(asked[0] * 3 < asked[1], "{asked:?} times a tile was warmed");
}

/// Water that drips on ground at rest, as it does behind a truck that came out of a
/// ford. It makes no wave, so the tile only takes it in when its turn comes. Each drop
/// is there all the same, in whatever steps the time runs.
#[test]
fn drips_wait_for_the_turn_of_their_tile() {
    use crate::Location;
    let ground = |_: [f64; 2]| crate::Column {
        soil: [0., 0., 0.5, 0.],
        moisture: 0.1,
        ..Default::default()
    };
    let (seconds, a_second, volume) = (4, 15, 2e-6);
    for rate in [15, 60, 240] {
        let dt = 1. / f64::from(rate);
        let [turns, steps] = [Asks::Few, Asks::All].map(|asks| {
            let mut w = crate::Domain::new_empty(ground);
            let dynamics = w.tick.dynamics.clone();
            w.tick.graph.edit(&dynamics).asks = asks;
            (0..rate).for_each(|_| w.step_empty(dt, Location::ZERO));
            let key = crate::atlas::tile(Location::new(1.1, 0., 1.1).cell);
            let before = w.inventory();
            let mut asked = 0;
            for tick in 0..rate * seconds {
                if tick % (rate / a_second) == 0 {
                    let k = (tick / (rate / a_second)) as usize;
                    let position = [0.6 + 0.1 * (k % 8) as f64, 0.05, 0.6 + 0.1 * (k / 8) as f64];
                    let cargo = std::array::from_fn(|j| if j == 5 { 0.01 * volume } else { 0. });
                    let drop = oxel_hydro::Spray {
                        position,
                        velocity: [0., -1., 0.],
                        volume,
                        diameter: 0.004,
                        cargo,
                        ..Default::default()
                    };
                    assert!(w.bed.debris.splash(w.bed.origin, drop));
                }
                w.step_empty(dt, Location::ZERO);
                let t = &w.bed.map.patches[w.bed.map.ids[&key]];
                assert!(t.awake <= 0., "a drip woke the tile in tick {tick}");
                asked += usize::from(t.pace.waits == 0. && t.pace.holds.is_none_or(|h| !h.settled));
                // What the tile says that it holds is what lies in its cells.
                let known: f64 = w
                    .bed
                    .map
                    .patches
                    .iter()
                    .filter_map(|t| t.pace.holds)
                    .map(|h| h.sums[0])
                    .sum();
                let cells = w.bed.map.patches.iter().filter(|t| t.pace.holds.is_some());
                let there: f64 = cells
                    .map(|t| {
                        t.data
                            .iter()
                            .map(|c| c.env.water.depth + c.env.pore_water + c.env.snow_liquid)
                            .sum::<f64>()
                            * t.area()
                    })
                    .sum();
                assert!(
                    (known - there).abs() < 1e-12,
                    "tick {tick}: {known} m³ known, {there} m³ there"
                );
            }
            let after = w.inventory();
            let came = after.water_equivalent_m3() - before.water_equivalent_m3();
            let sank = after.pore_m3 - before.pore_m3;
            (came, sank, asked as f64 / f64::from(seconds))
        });
        let fell = volume * f64::from(seconds * a_second);
        println!(
            "{rate} Hz: came, sank and turns a second {turns:?}, in every step {steps:?}, of {fell} m³"
        );
        for (came, ..) in [turns, steps] {
            assert!((came - fell).abs() < 1e-3 * fell, "{came} m³ of {fell}");
        }
        assert!((turns.0 - steps.0).abs() < 1e-12, "water was lost or won");
        // The last drops still wait.
        let turn = EXCHANGE * f64::from(a_second) * volume;
        assert!(
            (turns.1 - steps.1).abs() < 1.01 * turn,
            "{} m³ sank in, not {}",
            turns.1,
            steps.1
        );
        assert!(turns.2 < 8., "{} turns a second at {rate} Hz", turns.2);
    }
}

/// A wide plain of one soil in a cloudburst of 40 mm in an hour.
fn plain(soil: [f64; 4], moisture: f64, snow: bool, asks: Asks) -> crate::Domain {
    let ground = move |_: [f64; 2]| crate::Column {
        soil,
        moisture,
        ..Default::default()
    };
    let mut w = crate::Domain::new_empty(ground);
    let dynamics = w.tick.dynamics.clone();
    w.tick.graph.edit(&dynamics).asks = asks;
    w.set_weather(40e-3 / 3600., if snow { -4. } else { 8. }, snow);
    w
}

/// Rain falls around whoever drives, on ground that slept until then. It gets as much as it
/// would in small steps, and all water is there in the end.
#[test]
fn land_that_slept_gets_all_of_its_rain() {
    use crate::Location;
    for rate in [15., 60.] {
        let worlds = [Asks::Few, Asks::All].map(|asks| {
            let mut w = plain([0., 0., 0.4, 0.], 0.2, false, asks);
            let stock = |w: &crate::Domain| w.inventory().water_equivalent_m3();
            let there = |x: f64| Location::new(x, 0., 0.);
            let wet = |w: &crate::Domain, x: f64| w.soil_at(there(x)).wetted;
            for _ in 0..(2. * rate) as usize {
                w.step_empty(1. / rate, there(0.));
            }
            // Beyond the rain it is as dry as before, and nobody works on it.
            let (first, fallen) = (stock(&w), w.diagnostics().weather_m3);
            assert_eq!(wet(&w, 36.), [0.; 2]);
            for tick in 0..(10. * rate) as usize {
                w.step_empty(1. / rate, there(3. * tick as f64 / rate));
            }
            for _ in 0..(5. * rate) as usize {
                w.step_empty(1. / rate, there(30.));
            }
            let fell = w.diagnostics().weather_m3 - fallen;
            assert!(
                (stock(&w) - first - fell).abs() < 1e-9,
                "{} m³ more, but {fell} fell",
                stock(&w) - first
            );
            let places = [0., 10., 20., 30., 40.].map(|x| {
                let c = w.bed.map.full(there(x).cell);
                1e3 * (c.env.water.depth + c.env.pore_water)
            });
            (fell, places)
        });
        let [turns, steps] = worlds;
        println!(
            "{rate} steps a second: {:.6} and {:.6} m³ fell, mm of water on the way {:.4?} and {:.4?}",
            turns.0, steps.0, turns.1, steps.1
        );
        // One turn of 40 mm an hour, in mm, and on the 27 m by 27 m where it falls.
        let turn = 40. / 3600. * EXCHANGE.max(1. / rate);
        assert!((turns.0 - steps.0).abs() < 1e-3 * turn * 27. * 27.);
        for (a, b) in turns.1.into_iter().zip(steps.1) {
            assert!((a - b).abs() < 1.1 * turn, "{a} mm of water, not {b}");
        }
    }
}
