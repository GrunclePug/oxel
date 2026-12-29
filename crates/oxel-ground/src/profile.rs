//! Opt-in timing instrumentation. Avoid per-vertex clocks during normal play.
use crate::{divide::Scenario, *};
use std::time::Instant;
#[test]
#[ignore = "CPU dynamics profile of the submerged ramp trajectory"]
fn profile_flood() {
    let mut w = crate::divide::open(Scenario::Rollover, 42);
    for tick in 0..720 {
        if tick == 570 {
            w.rescue();
        }
        let controls = Controls {
            throttle: match tick {
                0..=103 => 1.,
                598..=676 => 0.5,
                _ => 0.,
            },
            brake: tick >= 677,
            tyre: TyreKind::OffRoad,
            ..Default::default()
        };
        let start = Instant::now();
        w.step(1. / 60., controls);
        let all = start.elapsed();
        if tick % 60 == 59 {
            let (pos, fast) = w
                .bed
                .map
                .patches
                .iter()
                .filter(|p| p.active)
                .flat_map(|p| p.data.iter().enumerate().map(|(i, v)| (p.point(i), v)))
                .max_by(|(_, a), (_, b)| {
                    a.layer
                        .courant_rate(CELL)
                        .total_cmp(&b.layer.courant_rate(CELL))
                })
                .unwrap();
            let u = fast.layer.velocity;
            eprintln!(
                "fast at {:.3?} h={:.3e}, bed={:.4}, u={:.3?}, cover={:.3}, water={:.3}, time={:.2?}",
                pos.relative_to(Location::ZERO),
                fast.layer.depth(),
                fast.layer.bed,
                u,
                fast.asphalt,
                fast.env.water.depth,
                fast.layer.travel
            );
            let mut wet = [0; 4];
            let mut loose = 0;
            let mut live = [0; 4];
            let mut active = 0;
            for p in w.bed.map.patches.iter().filter(|p| p.active) {
                if p.wet {
                    wet[p.level] += p.data.len();
                }
                if p.soil_active {
                    loose += p.data.len();
                }
                active += p
                    .data
                    .iter()
                    .filter(|c| c.layer.velocity != [0.; 2])
                    .count();
                live[p.level] += p.data.iter().filter(|s| s.env.water.depth > 0.).count();
            }
            let time = w.graph().look(&w.tick.dynamics).durations;
            let other = all.saturating_sub(time.iter().sum());
            eprintln!(
                "{tick} {all:.2?} plan/soil/water/apply/sources {time:.2?} rig+etc {other:.2?} mobile {active}/{loose} wet cells {live:?}/{wet:?}, substeps {}/{}",
                w.diagnostics().soil_steps,
                w.diagnostics().substeps
            );
        }
    }
}

#[test]
#[ignore = "Release profiling of a proving-ground drive and the coast"]
fn profile_field() {
    let coast = std::env::var_os("PROFILE_COAST").is_some();
    let long = std::env::var_os("PROFILE_LONG").is_some();
    let park = std::env::var("PROFILE_PARK")
        .ok()
        .map_or(0, |s| s.parse::<usize>().unwrap());
    let (s, n) = if long {
        (Scenario::ProvingGround, 724 + park)
    } else if coast {
        (Scenario::SandcastleCoast, 720)
    } else {
        (Scenario::ProvingGround, 361)
    };
    let mut w = crate::divide::open(s, 42);
    let mut mesh = Mesh::default();
    let mut obs = w.pose().position.translated([0., 0.38, 0.]);
    let mut costs = Vec::new();
    for tick in 0..n {
        let phase = if coast { 0 } else { tick };
        let ctrl = if long {
            let tick = tick + 1;
            Controls {
                tyre: if tick < 42 {
                    TyreKind::AllTerrain
                } else {
                    TyreKind::OffRoad
                },
                throttle: f64::from((56..661).contains(&tick)),
                brake: tick >= 667,
                four_wheel_drive: true,
                ..Default::default()
            }
        } else {
            Controls {
                tyre: if coast {
                    TyreKind::AllTerrain
                } else {
                    TyreKind::OffRoad
                },
                throttle: if phase < 165 {
                    1.
                } else if phase < 195 {
                    0.4
                } else {
                    0.
                },
                steer: if (165..195).contains(&phase) { 0.2 } else { 0. },
                brake: phase >= 195,
                ..Default::default()
            }
        };
        let t = Instant::now();
        w.step(1. / 60., ctrl);
        let step = t.elapsed();
        let p = w.pose();
        let mut d = p.position.relative_to(obs);
        d[0] += p.velocity[0] * 8.4 * 0.009;
        d[1] += 0.38;
        d[2] += p.velocity[2] * 8.4 * 0.009;
        obs = obs.translated(d.map(|x| x * (1. - (-22_f64 / 60.).exp())));
        let t = Instant::now();
        w.mesh(obs, 1500., 2, &mut mesh);
        let mesh_time = t.elapsed();
        let m = &w.bed.map;
        let pinned = m.patches.iter().filter(|p| p.forcing_site).count();
        let n = m
            .patches
            .iter()
            .filter(|p| p.wet)
            .map(|p| p.data.len())
            .sum::<usize>();
        let hits = w.diagnostics().spray_hits;
        let row: Vec<_> = phases(&w)
            .into_iter()
            .chain([step, mesh_time, step + mesh_time].map(|v| v.as_secs_f64() * 1000.))
            .collect();
        if tick % 30 == 0 {
            eprintln!(
                "t {tick} n={n} pins={pinned} particles={} hits={hits} {row:.2?}",
                w.particles().len()
            );
            if long {
                let d = w.diagnostics();
                eprintln!(
                    "drive xyz={:.6?} cells={} offscreen={} substeps water/mineral/snow={}/{}/{} snow moved={:e}",
                    p.position.relative_to(Location::ZERO),
                    d.active_cells,
                    d.offscreen_tiles,
                    d.substeps,
                    d.soil_steps,
                    d.snow_steps,
                    d.moved_snow_m3
                );
            }
        }
        if long && tick >= 509 {
            let range = if tick < 629 {
                "late"
            } else if tick < 724 {
                "brake"
            } else {
                "park"
            };
            eprintln!("{range} {} {row:.4?}", tick + 1);
        }
        if tick > 29 {
            costs.push(row);
        }
    }
    eprintln!(
        "ms: plan truck rebase particles grid build mineral prepare transfer source step mesh combined"
    );
    for pct in [50, 95, 99] {
        let values: Vec<_> = (0..costs[0].len())
            .map(|i| {
                let mut v: Vec<_> = costs.iter().map(|x| x[i]).collect();
                v.sort_by(f64::total_cmp);
                v[pct * v.len() / 100]
            })
            .collect();
        eprintln!("p{pct} {values:.3?}");
    }
}

/// What the last tick spent, in milliseconds: detail, pickup, detail for the
/// pickup, thrown, and all the rest. Then the parts of that rest.
fn phases(w: &Domain) -> Vec<f64> {
    let systems = w.graph().systems();
    let ms = |i: usize| systems[i].advance_us.unwrap_or_default() / 1000.;
    let rest = (4..systems.len()).map(ms).sum();
    let parts = w
        .graph()
        .look(&w.tick.dynamics)
        .durations
        .map(|d| d.as_secs_f64() * 1000.);
    (0..4).map(ms).chain([rest]).chain(parts).collect()
}

/// One JSON line per tick of a full-throttle drive with its mesh, for the
/// phases of a slow tick. `PROFILE_TICKS` is the length and `PROFILE_OUT` the file.
#[test]
#[ignore = "Release profiling of whole ticks at full throttle"]
fn profile_drive() {
    use std::io::Write;
    let var = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let ticks: usize = var("PROFILE_TICKS", "1500").parse().unwrap();
    let mut out =
        std::io::BufWriter::new(std::fs::File::create(var("PROFILE_OUT", "/dev/null")).unwrap());
    let mut w = crate::divide::open(Scenario::ProvingGround, 42);
    let mut mesh = Mesh::default();
    let mut patch = MeshPatch::default();
    for tick in 0..ticks {
        if tick % 1200 == 1199 {
            w.rescue();
        }
        let steer = [0., -0.12, 0.05, -0.05, 0.12][(tick / 240) % 5];
        let start = Instant::now();
        w.step(
            1. / 60.,
            Controls {
                throttle: 1.,
                steer,
                ..Default::default()
            },
        );
        let step = start.elapsed();
        let at = w.pose().position;
        let begin = Instant::now();
        w.look(at, 1800., 2, &mut mesh);
        let share = begin.elapsed();
        mesh.draw();
        let built = begin.elapsed();
        mesh.write_patch(&mut patch);
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.;
        let phases = phases(&w);
        let d = w.diagnostics();
        writeln!(out,"{{\"tick\":{tick},\"step\":{:.4},\"share\":{:.4},\"mesh\":{:.4},\"write\":{:.4},\"phases\":{phases:.4?},\"active\":{},\"cells\":{},\"dynamic\":{},\"substeps\":{},\"soil_steps\":{},\"snow_steps\":{},\"particles\":{},\"speed\":{:.3},\"refreshed\":{},\"leaves\":{},\"sliding\":{},\"records\":{}}}",
            ms(step),ms(share),ms(built),ms(begin.elapsed()-built),d.active_tiles,d.active_cells,d.dynamic_tiles,d.substeps,d.soil_steps,d.snow_steps,
            w.particles().len(),d.speed,d.refreshed_cells,w.bed.map.leaves.len(),w.bed.map.leaves.iter().filter(|l|l.moves()).count(),w.bed.map.reliefs.len()).unwrap();
    }
    let p = w.pose().position.relative_to(Location::ZERO);
    eprintln!("ends at {p:?} with {:?}", w.inventory());
}

/// Mean milliseconds of every system in the graph while driving, wading and
/// standing still. `look` is what the tick then waits for its picture. `PROFILE_TICKS` sets the length, `PROFILE_MAPS`
/// the maps.
#[test]
#[ignore = "Release profiling of the systems of a tick"]
fn profile_systems() {
    let ticks: usize = std::env::var("PROFILE_TICKS").map_or(900, |t| t.parse().unwrap());
    let pool = |[x, z]: [f64; 2]| Column {
        height: 0.05 * (0.3 * x).sin() * (0.2 * z).cos(),
        soil: [0., 0.3, 0.3, 0.],
        water_level: (x.hypot(z) < 60.).then_some(0.08),
        ..Default::default()
    };
    let wanted = std::env::var("PROFILE_MAPS").ok();
    for (name, mut w) in [
        ("divide", crate::divide::open(Scenario::ProvingGround, 42)),
        ("pool", Domain::new_with_pickup(pool)),
    ] {
        if wanted.as_ref().is_some_and(|m| !m.contains(name)) {
            continue;
        }
        for (what, throttle, length) in [("drive", 0.7, ticks), ("rest", 0., ticks)] {
            let mut sums = std::collections::BTreeMap::<String, f64>::new();
            let steer = if name == "pool" { 0.6 } else { 0.1 };
            let (mut mesh, mut solved) = (Mesh::default(), 0);
            for tick in 0..length {
                let last = 2 * tick >= length;
                w.step(
                    1. / 60.,
                    Controls {
                        throttle,
                        brake: throttle == 0.,
                        steer,
                        ..Default::default()
                    },
                );
                if last {
                    solved += w.diagnostics().water_cells;
                }
                if last {
                    for s in w.graph().systems() {
                        *sums.entry(s.name).or_default() += s.advance_us.unwrap_or_default();
                    }
                }
                let taken = Instant::now();
                w.look(w.pose().position, 1800., 2, &mut mesh);
                if last {
                    *sums.entry("look".into()).or_default() += taken.elapsed().as_secs_f64() * 1e6;
                }
                mesh.draw();
            }
            let n = (length - length / 2) as f64 * 1000.;
            let all = sums.values().sum::<f64>() / n;
            let water = sums["water"] * 1000. / solved.max(1) as f64;
            let mut rows: Vec<_> = sums.into_iter().map(|(k, v)| (v / n, k)).collect();
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            let d = w.diagnostics();
            eprint!(
                "{name:7}{what:6}{all:7.3} ms, {} tiles, {} moving, {} put away, {water:.0} ns per cell of water |",
                d.active_tiles,
                d.dynamic_tiles,
                w.residency().1
            );
            for (ms, name) in rows.iter().take(11) {
                eprint!(" {name} {ms:.3}");
            }
            eprintln!();
        }
    }
}

/// What a tick and its picture pay for the tables of all tiles that ever
/// changed, in a small world and in a large one.
#[test]
#[ignore = "Release timing of the tables of a long drive"]
fn profile_tables() {
    for side in [20_i128, 200] {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let mut mesh = Mesh::default();
        for tick in 0..200 {
            w.step(
                1. / 60.,
                Controls {
                    throttle: 0.5,
                    ..Default::default()
                },
            );
            // Tiles far away that were driven over long ago.
            for i in 0..side * side / 200 {
                let n = tick * (side * side / 200) + i;
                let key = [1000 + n % side, 1000 + n / side];
                w.bed.map.stamps.lock().unwrap().remember(key, 1);
                let mut tile = atlas::Patch::new(key, &w.bed.map.site, 0);
                (
                    tile.data[0].env.snow_depth,
                    tile.data[0].env.snow_swe,
                    tile.altered,
                ) = (0.1, 0.015, true);
                let kept =
                    crate::archive::Archive::encode(&mut tile, &w.bed.map.site, 0, w.bed.map.now);
                if let Some(kept) = kept {
                    w.bed.map.dormant.insert(key, kept);
                }
            }
            w.mesh(w.pose().position, 1800., 2, &mut mesh);
        }
        let mut times = vec![];
        for _ in 0..200 {
            let start = Instant::now();
            w.step(
                1. / 60.,
                Controls {
                    throttle: 0.5,
                    ..Default::default()
                },
            );
            let step = start.elapsed();
            let start = Instant::now();
            w.look(w.pose().position, 1800., 2, &mut mesh);
            times.push((step, start.elapsed()));
            mesh.draw();
        }
        let mean =
            |v: Vec<std::time::Duration>| v.iter().sum::<std::time::Duration>() / v.len() as u32;
        eprintln!(
            "{:6} tiles: tick {:.2?}, look {:.2?}",
            side * side,
            mean(times.iter().map(|t| t.0).collect()),
            mean(times.iter().map(|t| t.1).collect())
        );
    }
}
