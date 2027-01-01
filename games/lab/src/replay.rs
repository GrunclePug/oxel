//! Timed replays measure a completed GPU submission for each input tick.
//! PNG and trace IO are outside the measured frame.
use crate::{
    display::Display,
    drive::STEP,
    field::Field,
    film,
    game::Game,
    looks::LOOKS,
    options::{Event, Options, load_script},
    stage::{Picture, Stage},
    trace,
};
use anyhow::{Result, ensure};
use oxel_ground::{Mesh, systems::clock::Simulation};
use oxel_ground_render::{Meter, offscreen};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

fn output(path: &Path) -> Result<BufWriter<fs::File>> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    Ok(BufWriter::new(fs::File::create(path)?))
}
fn stats(mut x: Vec<f64>) -> Value {
    if x.is_empty() {
        return Value::Null;
    }
    x.sort_unstable_by(f64::total_cmp);
    let pct = |n: usize| x[(x.len() * n).div_ceil(100) - 1];
    json!({"samples":x.len(),"p50":pct(50),"p95":pct(95),"p99":pct(99),"max":x.last(),"mean":x.iter().sum::<f64>()/x.len() as f64})
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}

/// Elevation of the water at a place, or of the land where it is dry.
pub fn surface(world: &oxel_ground::Domain, at: oxel_ground::Location) -> f64 {
    let here = world.sample(at);
    here.height + here.water.max(0.)
}

/// Counts one when a tick begins and one when it ends.
static TICKS: AtomicU32 = AtomicU32::new(0);

/// Waits until one tick has run for that many looks, and says which. It counts looks and
/// not the time, because a measurement next door may freeze this program for minutes.
fn stuck(ticks: &AtomicU32, looks: u32, pause: Duration) -> u32 {
    let (mut last, mut seen) = (0, 0);
    while seen < looks {
        thread::sleep(pause);
        let now = ticks.load(Relaxed);
        seen = if now == last && now % 2 == 1 {
            seen + 1
        } else {
            0
        };
        last = now;
    }
    last / 2
}
/// A world that stands still fails the replay. Whoever waits for it would wait for ever.
fn guard(joined: bool) {
    let longest_s = if joined { 90 } else { 20 };
    thread::spawn(move || {
        let tick = stuck(&TICKS, longest_s, Duration::from_secs(1));
        eprintln!("The world stands still: tick {tick} has not ended in {longest_s} s");
        // The world holds the card and will not let go. Whoever still loads gets to an end.
        crate::memory::rest(Duration::from_secs(5));
        std::process::exit(1);
    });
}

/// Let the hands of the script and the world do one tick, but for the first, which
/// only puts everything in its place.
fn advance(game: &mut Game, field: &mut Field, tick: u32, step: f64, size: [u32; 2]) -> Result<()> {
    TICKS.fetch_add(1, Relaxed);
    game.pilot(if tick == 0 { 0. } else { step });
    let asked = game.commands(size, |p| field.world.sample(p).height);
    field.command(asked);
    let mut elapsed = 0.;
    if tick == 0 {
        field.obey();
    } else if field.step(step) {
        elapsed = step;
    }
    game.watch(field, elapsed);
    game.bystand(&field.world);
    TICKS.fetch_add(1, Relaxed);
    if let Some(error) = &field.report.save_error {
        anyhow::bail!("could not save replay at tick {tick}: {error}");
    }
    Ok(())
}
fn note(
    file: &mut impl Write,
    opts: &Options,
    game: &Game,
    field: &Field,
    mesh: &Mesh,
    tick: u32,
) -> Result<()> {
    let mut row = trace::row(game, &field.world, mesh, tick);
    if let Some(link) = &field.link {
        row["joined"] = link.trace(field.report.remote.as_deref());
    }
    if opts
        .inventory_every
        .is_some_and(|n| tick.is_multiple_of(n) || tick + 1 == opts.frames)
    {
        row["inventory"] = trace::inventory(&field.world);
    }
    if let (Some(woods), Some(seen)) = (&field.woods, &field.report.woods) {
        row["trees"] = trace::trees(woods, seen, &field.world);
    }
    ensure!(
        trace::finite(&row),
        "invalid physical telemetry at frame {tick}"
    );
    writeln!(file, "{row}")?;
    Ok(())
}
/// What a tick took, and how much there was to do in it.
fn effort(field: &Field, tick: u32, physics: f64) -> Value {
    let d = field.world.diagnostics();
    json!({"tick":tick,"step":d.tick,"physics_ms":physics,
        "particles":d.particles,"active_cells":d.active_cells,
        "active_tiles":d.active_tiles,"dynamic_tiles":d.dynamic_tiles,
        "sampling":field.world.sampling(),
        "offscreen_tiles":d.offscreen_tiles,"soil_steps":d.soil_steps,"cut_steps":d.cut_steps,"snow_steps":d.snow_steps,
        "substeps":d.substeps,"water_cells":d.water_cells,"systems_ms":field.took(),"store_wait_ms":field.report.store_wait_ms,
    })
}
/// The same drive without a picture, for a machine whose graphics card is missing
/// or busy. So a script can be tried before anybody films it.
fn blind(opts: &Options, events: &[Event]) -> Result<()> {
    ensure!(
        opts.trace.is_some() || opts.timings.is_some(),
        "a blind replay needs a trace or timings to write"
    );
    let site = opts.site()?;
    let (mut game, mut field) = Game::start(opts, site, None)?;
    let mut log = opts.trace.as_deref().map(output).transpose()?;
    let mut timings = opts.timings.as_deref().map(output).transpose()?;
    let mesh = Mesh::default();
    let even = opts.ticks.map_or(STEP, |n| 1. / n);
    let mut events = events;
    let mut moments = oxel_camera::replay::ticks(opts.frames, even, opts.uneven).peekable();
    if moments.peek().is_none() {
        field.flush_ground()?;
        return Ok(());
    }
    while let Some(moment) = moments.next() {
        let (tick, step) = (moment.number, moment.seconds);
        for e in moment.events(&mut events, |e| f64::from(e.tick) * STEP) {
            game.event(&mut field, e)?;
        }
        let begin = Instant::now();
        advance(&mut game, &mut field, tick, step, opts.size())?;
        if let Some(link) = &field.link {
            link.check()?;
        }
        if let Some(file) = &mut timings {
            writeln!(file, "{}", effort(&field, tick, ms(begin)))?;
        }
        // The final trace should describe the saved terrain. The last
        // read can replace a coarse preview without advancing the clock.
        if moments.peek().is_none() {
            field.flush_ground()?;
        }
        if let Some(file) = &mut log {
            note(file, opts, &game, &field, &mesh, tick)?;
        }
    }
    for file in [&mut log, &mut timings].into_iter().flatten() {
        file.flush()?;
    }
    Ok(())
}

pub fn run(opts: &Options) -> Result<()> {
    let start = Instant::now();
    let joined = opts.join.is_some() || opts.together;
    guard(joined);
    ensure!(
        !joined || !opts.uneven && opts.ticks.is_none_or(|n| n == 60.),
        "joined film uses the host's 60 Hz clock"
    );
    let events = load_script(opts.script.as_deref())?;
    if opts.blind {
        return blind(opts, &events);
    }
    let size = opts.size();
    let gpu = crate::memory::open(&Default::default(), None)?;
    let target = offscreen(&gpu.device, size);
    let target_view = target.create_view(&Default::default());
    let mut display = (!opts.no_hud).then(|| Display::new(&gpu, target.format()));
    let site = opts.site()?;
    let (mut game, mut field) = Game::start(opts, site, None)?;
    let mut mesh = Mesh::default();
    game.desk.traces = gpu.rays;
    game.desk.dlss = gpu.supports_ray_reconstruction().then_some(false);
    let mut stage = if opts.impatient {
        let nursery = oxel_scene_render::plants::Nursery::default();
        let (send, recv) = std::sync::mpsc::channel();
        let ahead = crate::stage::begin(
            (opts.map, field.report.woods.as_ref()),
            game.view().eye(),
            game.desk.picture.woods.far,
            &nursery,
        );
        let _ = send.send(crate::stage::First::new(&field.report, ahead));
        let mut stage = Stage::open(
            &gpu,
            size,
            target.format(),
            (game.desk.look, game.desk.map, opts.base_body),
            (nursery, &recv),
            &crate::making::Steps::default(),
        )?;
        stage.stand(&gpu, Instant::now() + crate::making::PATIENCE);
        stage
    } else {
        Stage::new(&gpu, size, target.format(), &game.desk, opts.base_body)?
    };
    stage.patient = !opts.impatient;
    let capture = opts
        .capture
        .as_ref()
        .map(|dir| oxel_camera::capture::Sequence::new(dir, opts.from, opts.frames - 1, opts.every))
        .transpose()?;
    if opts.timings.is_some() {
        stage.renderer.meter = Meter::start(&gpu)?;
    }
    let mut passes: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    let mut log = opts.trace.as_deref().map(output).transpose()?;
    let mut timings = opts.timings.as_deref().map(output).transpose()?;
    let init = ms(start);
    let mut events = events.as_slice();
    let mut costs = Vec::new();
    let mut swell = oxel_ground::swell::Picture::default();
    let mut when = Instant::now();
    let mut missed = 0u32;
    let step = opts.ticks.map_or(STEP, |n| 1. / n);
    for moment in oxel_camera::replay::ticks(opts.frames, step, false) {
        let tick = moment.number;
        let frame = Instant::now();
        crate::memory::check()?;
        // A script counts sixtieths of a second, whatever the ticks are.
        for e in moment.events(&mut events, |e| f64::from(e.tick) * STEP) {
            game.event(&mut field, e)?;
            if let (Some(display), Some(panel)) = (&mut display, e.panel) {
                display.hud.panel = panel;
            }
            if let (Some(display), Some(words)) = (&mut display, &e.search) {
                display.hud.menu.search(words);
            }
        }
        advance(&mut game, &mut field, tick, step, size)?;
        if let Some(link) = &field.link {
            link.check()?;
        }
        let saved = capture.as_ref().and_then(|shots| shots.path(tick));
        if opts.sparse && saved.is_none() {
            if let Some(file) = &mut log {
                note(file, opts, &game, &field, &mesh, tick)?;
            }
            continue;
        }
        let physics = ms(frame);
        // Smoke and shadows remember a few pictures.
        if tick + 8 < opts.from && log.is_none() && timings.is_none() {
            continue;
        }
        let camera = &game.view();
        let view = field.view();
        if !game.aloft.away() {
            field
                .world
                .mesh(camera.target, view.radius_m, view.detail, &mut mesh);
        }
        let eye = match game.desk.above_water {
            Some(level) => &camera.with_eye_at(surface(&field.world, camera.eye()) + level),
            None => camera,
        };
        let ground = game.aloft.mesh(&mesh);
        let lens = eye.lens(
            ground.anchor,
            size,
            game.floor(eye, |p| field.world.sample(p).height),
        );
        let geometry = ms(frame) - physics;
        let pose = game.pose;
        ensure!(
            pose.position
                .local
                .into_iter()
                .chain(pose.orientation)
                .chain(pose.velocity)
                .chain(pose.angular_velocity)
                .all(f64::is_finite),
            "invalid body at tick {tick}"
        );
        stage.renderer.meter.begin_cpu();
        game.patient = saved.is_some() && !opts.impatient;
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        let foam: Vec<_> = field.world.foam().shown().collect();
        swell.take(field.world.swell());
        let upload = stage.draw(
            &gpu,
            &mut commands,
            &target_view,
            &game.desk,
            Picture {
                report: &field.report,
                crafts: game.in_sight(),
                woods: game.woods.as_ref().filter(|_| !game.aloft.abroad()),
                tree_coats: if game.aloft.abroad() {
                    &[]
                } else {
                    &game.tree_coats
                },
                things: game.things.as_ref().filter(|_| !game.aloft.abroad()),
                pose,
                scene: game.scene(
                    &lens,
                    ground,
                    field.world.particles(),
                    (&foam, &swell),
                    field.world.imprints(),
                ),
                sky: game.light(),
                lately: &game.lately,
                sea: (field.world.wind_sea(), field.world.wind_flow()),
            },
        )?;
        game.desk.visibility = stage.renderer.counts();
        if let Some(active) = &mut game.desk.dlss {
            *active = stage.renderer.reconstructs_rays();
        }
        if let Some(display) = display.as_mut() {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0] as f32, size[1] as f32),
                )),
                time: Some(f64::from(tick) * step),
                ..Default::default()
            };
            let ui = display.ui(input, &mut game, None);
            display.paint(&gpu, commands, &target_view, size, ui);
        } else {
            // Also those that nobody sees: smoke, rain and shadows remember a few
            // pictures, and what is drawn once was drawn in one of them.
            let commands = commands.finish();
            stage.renderer.meter.lap("finish");
            gpu.queue.submit([commands]);
        }
        stage.renderer.meter.lap("submit");
        gpu.wait()?;
        stage.renderer.meter.end_cpu("wait");
        let total = ms(frame);
        ensure!(
            oxel_ground_render::valid_particles(field.world.particles()),
            "invalid airborne parcel at tick {tick}"
        );
        let draw = total - physics - geometry;
        costs.push([physics, geometry, draw, total]);
        if opts.impatient {
            thread::sleep(Duration::from_secs_f64(step).saturating_sub(frame.elapsed()));
        }
        if tick >= opts.warmup && total > 1000. * step {
            missed += 1;
        }
        if let Some(file) = &mut timings {
            let mut draw_cpu_ms = BTreeMap::new();
            for &(label, elapsed) in stage.renderer.meter.cpu_ms() {
                *draw_cpu_ms.entry(label).or_insert(0.) += elapsed;
            }
            let gpu_ms: BTreeMap<_, _> = stage.renderer.meter.read(&gpu)?.into_iter().collect();
            if tick >= opts.warmup {
                for (pass, ms) in &gpu_ms {
                    passes.entry(pass).or_default().push(*ms);
                }
            }
            let mut row = effort(&field, tick, physics);
            let amount = |a: oxel_ground_render::Amount| [a.pieces, a.triangles];
            let counts = |c: oxel_ground_render::Count| json!({"drawn":amount(c.drawn),"outside":amount(c.outside),"hidden":amount(c.hidden),"enclosed":c.enclosed});
            let visibility = stage.renderer.counts();
            row["visibility"] =
                json!({"eye":counts(visibility.eye),"shadow":counts(visibility.shadow)});
            for (key, value) in [
                ("draw_cpu_ms", json!(draw_cpu_ms)),
                ("gpu_ms", json!(gpu_ms)),
                ("mesh_ms", json!(geometry)),
                ("draw_ms", json!(draw)),
                ("frame_ms", json!(total)),
                ("vertices", json!(mesh.vertices.len())),
                ("pieces", json!(mesh.pieces.len())),
                ("vertex_upload", json!(upload.vertices)),
                ("mesh_writes", json!(upload.writes)),
            ] {
                row[key] = value;
            }
            writeln!(file, "{row}")?;
        }
        if let Some(file) = &mut log {
            note(file, opts, &game, &field, &mesh, tick)?;
        }
        if let Some(path) = saved {
            gpu.screenshot(&target)?.save(path)?;
        }
        if when.elapsed().as_secs() >= 30 {
            for file in [&mut log, &mut timings].into_iter().flatten() {
                file.flush()?;
            }
            eprintln!(
                "frame {tick}/{} at {:.3} s",
                opts.frames,
                field.world.diagnostics().time
            );
            when = Instant::now();
        }
    }
    field.flush_ground()?;
    for file in [&mut log, &mut timings].into_iter().flatten() {
        file.flush()?;
    }
    let warm = |i: usize| {
        stats(
            costs
                .iter()
                .skip(opts.warmup as usize)
                .map(|x| x[i])
                .collect(),
        )
    };
    let info = gpu.adapter.get_info();
    let pose = field.world.pose();
    let diag = field.world.diagnostics();
    let metrics = json!({"map":opts.map.key,"look":LOOKS[game.desk.look],"scenario":site.key,
        "seed":opts.seed,"size":size,"quality":game.desk.drawing.quality,"frames":opts.frames,"warmup":opts.warmup,
        "renderer":info.name,"driver":info.driver_info,"backend":format!("{:?}",info.backend),
        "init_ms":init,"first_ms":costs[0][3],"frame_ms":warm(3),"physics_ms":warm(0),"mesh_ms":warm(1),
        "draw_ms":warm(2),"above_16_67_ms":missed,"time":diag.time,"speed":diag.speed,"position":pose.position.relative_to(game.anchor),
        "orientation":pose.orientation,"active_tiles":diag.active_tiles,"offscreen_tiles":diag.offscreen_tiles,
        "vertices":mesh.vertices.len(),"triangles":mesh.pieces.iter().map(|p|128*p.quarters.count_ones()).sum::<u32>(),"particles":diag.particles,
        "dry_ns":diag.dry_ns,"wet_ns":diag.wet_ns,"tick":diag.tick});
    let mut metrics = metrics;
    metrics["gpu_ms"] = passes
        .into_iter()
        .map(|(pass, ms)| (pass.to_owned(), stats(ms)))
        .collect();
    metrics["inventory"] = trace::inventory(&field.world);
    if let (Some(woods), Some(seen)) = (&field.woods, &field.report.woods) {
        metrics["trees"] = trace::trees(woods, seen, &field.world);
    }
    ensure!(
        trace::finite(&metrics["inventory"]),
        "invalid end-of-run inventory"
    );
    if let Some(path) = &opts.metrics {
        let mut file = output(path)?;
        serde_json::to_writer_pretty(&mut file, &metrics)?;
        file.flush()?;
    }
    println!("{metrics}");
    if opts.film.film.is_some() {
        film::at_the_end(&gpu, opts, &field, &game)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terrain_film_reopens_both_digs_from_the_returning_camera() -> Result<()> {
        use clap::Parser;
        let dir = tempfile::tempdir()?;
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("replays/terrain.json");
        let events = load_script(Some(&script))?;
        let mut opts = Options::parse_from(["test", "--headless", "--map", "grounds"]);
        for saved in [false, true] {
            opts.store = saved.then(|| dir.path().to_owned());
            let (mut game, mut field) = Game::start(&opts, opts.site()?, None)?;
            let mut first = None;
            let mut restarts = Vec::new();
            // Play the brush strokes at their actual duration. Between shots only
            // advance the camera, so this test needs neither a GPU nor a full film.
            for (i, event) in events.iter().enumerate() {
                game.event(&mut field, event)?;
                if event.probes.is_some() {
                    let heights: Vec<_> = game
                        .probes
                        .iter()
                        .map(|&p| field.world.sample(p).height)
                        .collect();
                    first = Some((game.view().eye(), game.view().target, heights));
                }
                if let Some(fly) = &event.fly {
                    game.pilot(fly.seconds);
                    let eye = game.view().eye();
                    let (start, dig, _) = first.as_ref().unwrap();
                    let [x, _, z] = eye.relative_to(*start);
                    let ray =
                        glam::DVec3::from_array(game.view().target.relative_to(eye)).normalize();
                    let aim = glam::DVec3::from_array(dig.relative_to(eye));
                    assert!(aim.dot(ray) > 0. && aim.cross(ray).length() < 0.001);
                    assert!((x.hypot(z) - if fly.to[1] > 100. { 2000. } else { 0. }).abs() < 1e-6);
                }
                if event.restart {
                    let (eye, _, original) = first.take().unwrap();
                    assert_eq!(eye, game.view().eye());
                    for (&p, before) in game.probes.iter().zip(original) {
                        let depth = before - field.world.sample(p).height;
                        assert!(
                            if saved {
                                depth > 0.05
                            } else {
                                depth.abs() < 1e-6
                            },
                            "{} at {p:?}: depth {depth} with store {saved}",
                            game.desk.map.key
                        );
                    }
                    restarts.push(game.desk.map.key);
                }
                if let Some(Some(b)) = &event.brush {
                    let duration = events[i + 1].tick - event.tick;
                    let brush = oxel_ground::Brush {
                        tool: crate::options::find(crate::options::TOOLS, &b.tool)?,
                        radius: b.radius.unwrap(),
                        strength: b.strength.unwrap(),
                        ..Default::default()
                    };
                    field.world.brush(
                        game.anchor.translated(b.point),
                        brush,
                        STEP * f64::from(duration),
                    );
                }
                if let Some(place) = &event.place {
                    let (map, site) = place.find()?;
                    assert!(game.desk.reset.is_none());
                    assert!(field.report.map == map && field.report.site == site);
                }
            }
            assert_eq!(restarts, ["grounds", "lake"]);
        }
        Ok(())
    }

    #[test]
    fn warm_measurements_never_invent_samples() {
        assert_eq!(stats(vec![]), Value::Null);
        let report = stats((1..=100).rev().map(f64::from).collect());
        assert_eq!(report["p95"], 95.);
        assert_eq!(report["p99"], 99.);
    }
    #[test]
    fn a_tick_that_never_ends_is_seen() {
        let ticks = AtomicU32::new(0);
        let found = thread::scope(|s| {
            let guard = s.spawn(|| stuck(&ticks, 5, Duration::from_millis(20)));
            // Three that end, with a rest after each that is longer than the guard waits.
            for _ in 0..3 {
                ticks.fetch_add(1, Relaxed);
                ticks.fetch_add(1, Relaxed);
                thread::sleep(Duration::from_millis(200));
            }
            assert!(!guard.is_finished());
            ticks.fetch_add(1, Relaxed);
            guard.join().unwrap()
        });
        assert_eq!(found, 3);
    }
}
