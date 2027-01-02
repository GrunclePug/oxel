//! The pickup makes the ruts. A vehicle-free world then moves the simulation
//! centre at 300 m/s and cuts a shallow, identifiable mark every 10 m.
//! Only the terrain passes between worlds.
use oxel_ground::{
    Brush, CELL, Column, Controls, Domain, IMPRINT_TEXELS, Location, REVEAL_S, Texel, Tool,
};
use oxel_soil::Layer;
use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

const DT: f64 = 1. / 60.;
const STEP_M: usize = 5;

fn ground(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0.35, 0., 0.],
        moisture: 0.15,
        steepest: 0.,
        ..Default::default()
    }
}

fn open(world: &mut Domain, path: &Path) -> io::Result<()> {
    assert!(!world.store_enabled());
    assert!(world.open_slot(path, 77, 42, 1, 2_000_000_000)?.is_none());
    assert!(world.store_enabled());
    Ok(())
}

#[derive(Clone, Copy)]
struct Mark {
    at: Location,
    layer: Layer,
}

impl Mark {
    fn read(world: &Domain, at: Location) -> Self {
        assert_eq!(world.active_pitch(at), Some(CELL), "inactive at {at:?}");
        Self {
            at,
            layer: world.soil_at(at).layer,
        }
    }

    fn check(&self, world: &Domain) {
        let found = Self::read(world, self.at).layer;
        // One archive step for each mineral stock and the wheel labels.
        assert!(
            found
                .soil
                .iter()
                .zip(self.layer.soil)
                .all(|(a, b)| (a - b).abs() < 1. / 32768.)
                && (found.rut - self.layer.rut).abs() <= 1. / 2048.
                && (found.passes - self.layer.passes).abs() <= 1. / 8.
                && (found.compaction - self.layer.compaction).abs() <= 1. / 512.,
            "at {:?}, expected {:?}, got {found:?}",
            self.at,
            self.layer
        );
    }
}

fn wheel_ruts(path: &Path) -> io::Result<[Mark; 4]> {
    let mut world = Domain::new_with_pickup(ground);
    open(&mut world, path)?;
    let start = world.pose().position;
    for tick in 0..90 {
        let brake = tick >= 60;
        world.step(
            DT,
            Controls {
                throttle: if brake { 0. } else { 0.65 },
                brake,
                ..Default::default()
            },
        );
    }
    let truck = world.pose();
    assert!(
        truck.position.relative_to(start)[2] > 0.1,
        "stationary pickup"
    );
    let ruts = truck.wheels.map(|wheel| {
        assert!(wheel.load > 0., "unloaded wheel {wheel:?}");
        let mark = Mark::read(&world, wheel.point);
        assert!(
            mark.layer.rut > 0.001,
            "no rut under wheel, {:?}",
            mark.layer
        );
        mark
    });
    world.close_store()?;
    assert!(!world.store_enabled());
    Ok(ruts)
}

#[test]
fn a_drive_keeps_every_tread_texel_when_the_map_reopens() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    for hz in [30, 60, 144] {
        let path = dir.path().join(hz.to_string());
        let mut world = Domain::new_with_pickup(ground);
        open(&mut world, &path)?;
        let start = world.pose().position;
        for _ in 0..hz {
            world.step(
                1. / f64::from(hz),
                Controls {
                    throttle: 0.65,
                    ..Default::default()
                },
            );
        }
        assert!(world.pose().position.relative_to(start)[2] > 0.1);
        let prints = |world: &Domain| {
            let mut tiles = Vec::new();
            let im = world.imprints();
            for key in im.changed_since(0) {
                let mut texels = vec![Texel::default(); (16 * IMPRINT_TEXELS).pow(2)];
                if im.read(key, &mut texels) {
                    let mut veil = [[0; 4]; 256];
                    im.veil(key, &mut veil);
                    tiles.push((key, texels, veil));
                }
            }
            tiles
        };
        let before = prints(&world);
        let touched = before
            .iter()
            .flat_map(|(_, t, _)| t)
            .filter(|&&t| t != Texel::default())
            .count();
        assert!(touched > 1000);
        drop(world);
        let mut resumed = Domain::new_empty(ground);
        open(&mut resumed, &path)?;
        let after = prints(&resumed);
        eprintln!(
            "{hz} Hz: {touched} touched texels in {} tiles, {} tiles on return",
            before.len(),
            after.len()
        );
        assert_eq!(before.len(), after.len());
        for ((key, a, veil), (other, b, cover)) in before.iter().zip(&after) {
            assert_eq!(key, other);
            assert!(a == b, "tread changed in {key:?} at {hz} Hz");
            assert!(veil == cover, "cover changed in {key:?} at {hz} Hz");
        }
    }
    Ok(())
}

fn cut(world: &mut Domain, at: Location, strength: f64) -> Mark {
    let before = Mark::read(world, at);
    world.brush(
        at,
        Brush {
            tool: Tool::Excavate,
            radius: 0.42,
            strength,
            ..Default::default()
        },
        DT,
    );
    let mark = Mark::read(world, at);
    assert!(
        before.layer.height() - mark.layer.height() > 0.005,
        "missed {at:?}"
    );
    mark
}

fn memory(world: &Domain, travelled_m: usize) {
    let (hot, dormant, bytes) = world.residency();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let rss = status
        .lines()
        .find(|s| s.starts_with("VmRSS:"))
        .unwrap_or("VmRSS unavailable");
    eprintln!("travelled={travelled_m}m hot={hot} dormant={dormant} dormant_bytes={bytes} {rss}");
}

fn times(leg: &str, ticks: &mut [Duration]) {
    ticks.sort_unstable();
    let n = ticks.len();
    let percentile = |p: usize| ticks[(n * p).div_ceil(100) - 1];
    let median = percentile(50);
    let max = percentile(100);
    let over = ticks
        .iter()
        .filter(|&&t| t > median + Duration::from_millis(1))
        .count();
    eprintln!(
        "{leg} step_empty n={n} p50={median:?} p95={:?} p99={:?} max={max:?} max-p50={:?} over_p50_plus_1ms={over}",
        percentile(95),
        percentile(99),
        max - median
    );
}

fn settle_reveal(world: &mut Domain, at: Location) {
    // Waking tiles act on their step-8 preview until REVEAL_S of elapsed
    // simulated time so physics stays independent of disk timing. Advance past
    // REVEAL_S at `at` and keep stepping while background reads drain (with
    // zero disk waits) before checking exact saved cells.
    let steps = (REVEAL_S / DT).ceil() as usize + 1;
    for _ in 0..steps {
        world.step_empty(DT, at);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while world.loading().pending_reads > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
        world.step_empty(DT, at);
    }
}

fn trip(metres: usize, report: bool, disk: bool) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("ground");
    let ruts = wheel_ruts(&path)?;
    let mut world = Domain::new_empty(ground);
    open(&mut world, &path)?;
    // Both runs depart with the very same four wheel marks.
    if !disk {
        world.close_store()?;
    }
    for rut in &ruts {
        rut.check(&world);
    }

    // Stop marking outside the final centre's 21 m active radius.
    let mark_here = |m: usize| m > 0 && m.is_multiple_of(10) && m + 30 <= metres;
    let start_bytes = std::fs::metadata(&path)?.len();
    let before = world.loading();
    let mut handoffs = Vec::with_capacity(2 * metres / STEP_M);
    let mut activation = Vec::with_capacity(2 * metres / STEP_M);
    let mut marks = Vec::with_capacity(metres / 10);
    let mut ticks = Vec::with_capacity(2 * metres / STEP_M);
    let centre = |m: usize| Location::new(0., 0., m as f64);
    if report {
        memory(&world, 0);
    }
    for m in (STEP_M..=metres).step_by(STEP_M) {
        let a = world.loading();
        let start = Instant::now();
        world.step_empty(DT, centre(m));
        ticks.push(start.elapsed());
        let b = world.loading();
        activation.push(b.activation_time - a.activation_time);
        handoffs.push((b.load_time - a.load_time) + (b.save_time - a.save_time));
        if mark_here(m) {
            let at = centre(m).translated([1., 0., 0.]);
            marks.push(cut(&mut world, at, 0.8 + 0.05 * ((m / 10) % 11) as f64));
        }
        if report && m.is_multiple_of(500) {
            memory(&world, m);
        }
    }
    // Excavation keeps the surrounding tiles awake for three seconds.
    // Wait at the turnaround until the last cut has retired too.
    for _ in 0..60 {
        if marks.iter().all(|m| world.active_pitch(m.at).is_none()) {
            break;
        }
        world.step_empty(1. / 15., centre(metres));
    }
    for mark in ruts.iter().chain(&marks) {
        assert_eq!(
            world.active_pitch(mark.at),
            None,
            "still active at {:?}",
            mark.at
        );
    }

    let (_, dormant, bytes) = world.residency();
    if disk {
        assert_eq!((dormant, bytes), (0, 0), "retained in the dormant atlas");
    } else {
        assert!(dormant > 0 && bytes > 0);
    }
    for m in (0..metres).step_by(STEP_M).rev() {
        let a = world.loading();
        let start = Instant::now();
        world.step_empty(DT, centre(m));
        ticks.push(start.elapsed());
        let b = world.loading();
        activation.push(b.activation_time - a.activation_time);
        handoffs.push((b.load_time - a.load_time) + (b.save_time - a.save_time));
        if mark_here(m) {
            if disk {
                settle_reveal(&mut world, centre(m));
            }
            marks[m / 10 - 1].check(&world);
        }
        if report && m.is_multiple_of(500) {
            memory(&world, 2 * metres - m);
        }
    }
    if disk {
        settle_reveal(&mut world, centre(0));
    }
    for rut in &ruts {
        rut.check(&world);
    }
    let after = world.loading();
    assert_eq!(before.waits, after.waits, "disk waits while driving");
    if report {
        eprintln!(
            "store at turn-in {after:?}, driving waits={}",
            after.waits - before.waits
        );
        times("store handoff", &mut handoffs);
        times("whole activation", &mut activation);
    }
    if disk {
        world.flush_store()?;
        if report {
            let size = std::fs::metadata(&path)?.len();
            let seconds = ticks.len() as f64 * DT;
            let per_hour = size.saturating_sub(start_bytes) as f64 * 3600. / seconds;
            eprintln!(
                "drive file before={start_bytes} after={size} moving_seconds={seconds:.2} extrapolated_bytes_per_hour={per_hour:.0}"
            );
        }
        // This last change is active and newer than the most recent explicit flush.
        let last = cut(&mut world, Location::new(-3., 0., 0.), 1.);
        drop(world);

        let mut reopened = Domain::new_empty(ground);
        open(&mut reopened, &path)?;
        last.check(&reopened);
        for rut in &ruts {
            rut.check(&reopened);
        }
        for mark in &marks {
            settle_reveal(&mut reopened, mark.at);
            mark.check(&reopened);
        }
        reopened.close_store()?;
        if report {
            eprintln!("file bytes={}", std::fs::metadata(&path)?.len());
        }
    }
    if report {
        eprintln!(
            "disk={disk}, {} wheel ruts, {} cuts verified",
            ruts.len(),
            marks.len()
        );
        eprintln!("wheel rut depths in metres {:?}", ruts.map(|m| m.layer.rut));
        let (out, back) = ticks.split_at_mut(metres / STEP_M);
        times("out", out);
        times("back", back);
        times("both", &mut ticks);
    }
    Ok(())
}

#[test]
fn ruts_and_excavations_survive_return_and_restart() -> io::Result<()> {
    trip(100, false, true)
}

/// All 2,000 moving ticks, including the first in each direction. Excludes
/// pickup preparation, excavation, turnaround, probes, flush and cold restart.
#[test]
#[ignore = "5 km out and 5 km back, run in release with --ignored --nocapture"]
fn five_km_out_and_back_at_300_m_per_s() -> io::Result<()> {
    trip(5_000, true, true)
}

#[test]
fn a_box_uses_the_actual_mean_of_its_authored_fine_ground() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("fine");
    let make = || {
        Domain::new_box_of(
            oxel_ground::Cells::Halved(1),
            |[x, _]: [f64; 2]| Column {
                soil: [0., if x < 0.1 { 0.1 } else { 0.3 }, 0., 0.],
                ..Default::default()
            },
            [[-1., -1.], [1., 1.]],
        )
    };
    let mut first = make();
    open(&mut first, &path)?;
    let at = Location::new(0.32, 0., 0.32);
    first.brush(
        at,
        Brush {
            tool: Tool::Excavate,
            radius: 0.2,
            ..Default::default()
        },
        DT,
    );
    let amounts = first.inventory();
    assert!(amounts.minerals_m3[1] < 0.);
    let sample = first.soil_at(at).layer;
    drop(first);
    let mut other = make();
    open(&mut other, &path)?;
    assert_eq!(other.inventory(), amounts);
    assert_eq!(other.soil_at(at).layer, sample);
    Ok(())
}

/// The same moving ticks and edits with the in-memory archive.
#[test]
#[ignore = "reference for the 5 km out and back drive"]
fn five_km_in_memory_at_300_m_per_s() -> io::Result<()> {
    trip(5_000, true, false)
}

#[test]
fn excavated_ground_changes_a_distant_mesh_after_restart() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cut");
    // Off the coarse lattice and across a signed tile seam, 2 km from the eye.
    let at = Location::at_cell(-14224, 19);
    let mut w = Domain::new_empty(ground);
    let original = w.physics_cell(at.cell);
    open(&mut w, &path)?;
    w.step_empty(DT, at);
    let shown = |w: &Domain, mesh: &mut oxel_ground::Mesh| {
        w.mesh(Location::ZERO, 2400., 0, mesh);
        let [x, _, z] = at.relative_to(mesh.anchor);
        mesh.triangles()
            .into_iter()
            .flatten()
            .filter(|v| (x - f64::from(v.position[0])).hypot(z - f64::from(v.position[2])) < 150.)
            .map(|v| f64::from(original.env.water.bed as f32) - f64::from(v.position[1]))
            .fold(0., f64::max)
    };
    let mut mesh = oxel_ground::Mesh::default();
    assert_eq!(shown(&w, &mut mesh), 0.);
    let mark = cut(&mut w, at, 3.);
    let live = shown(&w, &mut mesh);
    assert!(live > 0., "the distant mesh missed a live edit");
    w.flush_store()?;
    let before = w.inventory();
    drop(w);

    let mut w = Domain::new_empty(ground);
    let mut reopened = oxel_ground::Mesh::default();
    assert_eq!(shown(&w, &mut reopened), 0.);
    open(&mut w, &path)?;
    assert_eq!(w.active_pitch(at), None);
    let coarse = w.physics_cell(at.cell);
    assert!(coarse.env.water.bed < original.env.water.bed);
    assert!(coarse.env.water.bed > mark.layer.height());
    let depth = shown(&w, &mut reopened);
    assert!(depth > 0., "the coarse grid missed the hole");
    assert_eq!(depth, live);
    eprintln!("2 km distant vertex lowered by {depth:.9} m, active and reopened");
    assert_eq!(w.active_pitch(at), None);
    assert_eq!(w.inventory(), before);
    w.step_empty(DT, at);
    w.flush_store()?;
    mark.check(&w);
    drop(w);

    // A visible-scale fixture at the same off-grid location. Each row
    // comes from the server's replacement path, before any of it retires.
    let path = dir.path().join("crater");
    let mut w = Domain::new_empty(ground);
    open(&mut w, &path)?;
    let radius = 200_i128;
    let mut row = Vec::new();
    for z in -radius..=radius {
        row.clear();
        for x in -radius..=radius {
            let depth = 12. * (1. - (x * x + z * z) as f64 / (radius * radius) as f64);
            if depth > 0. {
                let key = [at.cell[0] + x, at.cell[1] + z];
                let mut cell = w.generated_cell(key);
                cell.layer.bed -= depth;
                cell.sync();
                row.push((key, cell));
            }
        }
        assert!(w.replace_cells(&row));
    }
    let live = shown(&w, &mut mesh);
    assert!(
        live > 0.1,
        "the 56 m crater lowered the mesh by only {live} m"
    );
    w.flush_store()?;
    drop(w);
    let mut w = Domain::new_empty(ground);
    open(&mut w, &path)?;
    assert_eq!(w.active_pitch(at), None);
    assert_eq!(shown(&w, &mut mesh), live);
    eprintln!("56 m crater at 2 km lowered the mesh by {live:.6} m, active and reopened");
    Ok(())
}

#[test]
fn five_minutes_away_from_a_flood() -> io::Result<()> {
    flood(0.)?;
    flood(0.1)
}

fn flood(slope: f64) -> io::Result<()> {
    // A finite flume on an open map. The driver leaves with the leading
    // edge still inside the first tile. Nobody holds the channel open.
    let dir = tempfile::tempdir()?;
    let mut world = Domain::new_empty(move |[x, z]: [f64; 2]| Column {
        height: if (0. ..9.).contains(&x) && (0. ..2.25).contains(&z) {
            -slope * x
        } else {
            2.
        },
        hardness: 1.,
        ..Default::default()
    });
    open(&mut world, &dir.path().join("flood"))?;
    let at = |x| Location::new(x, 0., 1.125);
    let dt = oxel_ground::LONGEST_TICK;
    let tap = Brush {
        tool: Tool::PourWater,
        radius: 1.,
        strength: 2.,
        ..Brush::default()
    };
    for _ in 0..4 {
        world.brush(at(1.125), tap, dt);
        world.step_empty(dt, at(1.125));
    }
    let water = world.inventory().water_equivalent_m3();
    let gauge = at(8.);
    assert!(water > 0.9 && world.sample(gauge).liquid == 0.);
    let mut crest = 0_f64;
    for _ in 0..(300. / dt).round() as usize {
        world.step_empty(dt, at(300.));
        if world.active_pitch(gauge).is_some() {
            crest = crest.max(world.sample(gauge).liquid);
        }
    }
    assert!(crest > 0.05, "no flood reached the far end: {crest}");
    assert_eq!(world.active_pitch(gauge), None);
    assert_eq!(world.diagnostics().water_cells, 0);
    world.flush_store()?;
    // The third tile straddles the shore of the pool on the slope.
    let gauges = [at(1.125), at(3.375), at(5.625), at(7.875), gauge];
    let stored = gauges.map(|p| world.sample(p).liquid);
    let mean = water / (9. * 2.25);
    world.step_empty(dt, at(1.125));
    world.flush_store()?;
    for (p, depth) in gauges.into_iter().zip(stored) {
        if slope == 0. {
            assert!((depth - mean).abs() < 0.002, "depth {depth} at {p:?}");
        }
        let back = world.sample(p).liquid;
        assert!((back - depth).abs() < 0.002, "{depth} to {back} at {p:?}");
    }
    assert!((world.inventory().water_equivalent_m3() - water).abs() < 1e-10);
    world.close_store()
}

#[test]
fn a_lower_limit_protects_the_previous_save_and_keeps_playing() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let mut world = Domain::new_empty(ground);
    open(&mut world, &path)?;
    let saved = cut(&mut world, Location::ZERO, 1.);
    world.flush_store()?;
    let before = std::fs::metadata(&path)?.len();
    world.set_store_limit(before - 1)?;
    let later = cut(&mut world, Location::new(3., 0., 0.), 1.);
    assert!(world.flush_store().is_err());
    assert!(world.store_error().is_some());
    assert!(world.loading().pending_writes > 0);
    later.check(&world);
    drop(world);
    assert!(std::fs::metadata(&path)?.len() <= before);
    let mut restored = Domain::new_empty(ground);
    open(&mut restored, &path)?;
    saved.check(&restored);
    assert_ne!(Mark::read(&restored, later.at).layer, later.layer);
    Ok(())
}

/// File length is lumpy because redb reserves space in pages. Measure two
/// minutes of continuous walking and a new excavation once per second.
#[test]
#[ignore = "disk growth per simulated hour"]
fn terrain_growth() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    for digging in [false, true] {
        let path = dir.path().join(if digging { "cuts" } else { "walk" });
        let mut world = Domain::new_empty(ground);
        open(&mut world, &path)?;
        let before = std::fs::metadata(&path)?.len();
        let mut marks = vec![];
        for second in 0..120 {
            for frame in 1..=15 {
                let time = f64::from(second) + f64::from(frame) / 15.;
                let at = Location::new(0., 0., 2. * time);
                world.step_empty(1. / 15., at);
                if digging && frame == 15 {
                    marks.push(cut(&mut world, at, 1.));
                }
            }
        }
        world.flush_store()?;
        drop(world);
        let after = std::fs::metadata(&path)?.len();
        eprintln!(
            "walked 240 m in 120 s, cuts={}, before={before}, after={after}, extrapolated bytes/h={}",
            marks.len(),
            after.saturating_sub(before) * 30
        );
        if !digging {
            assert!(after <= before);
        }
        let mut restored = Domain::new_empty(ground);
        open(&mut restored, &path)?;
        for mark in &marks {
            settle_reveal(&mut restored, mark.at);
            assert!(restored.sample(mark.at).height < ground([0., 0.]).height - 0.001);
        }
    }
    Ok(())
}

/// Measure `late_reads` and step timing on Divide (ProvingGround, seed 42)
/// above 60 km/h on both a fresh slot and a reopened (used) slot.
#[test]
#[ignore = "Divide >60 km/h fresh/used store timing and late_reads measurement"]
fn divide_fresh_and_used_above_60_kmh() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("divide");
    let dt = 1. / 60.;
    let ticks = 1200usize; // 20 s simulated time
    for label in ["fresh", "used"] {
        let mut world = oxel_ground::divide::open(oxel_ground::divide::Scenario::ProvingGround, 42);
        open(&mut world, &path)?;
        let before = world.loading();
        let start = world.pose().position;
        let mut step_ms = Vec::with_capacity(ticks);
        let mut detail_ticks = Vec::with_capacity(ticks);
        let mut max_kmh = 0f64;
        let mut above_60 = 0usize;
        for tick in 0..ticks {
            let la = world.loading();
            let t0 = Instant::now();
            world.step(
                dt,
                Controls {
                    throttle: 1.0,
                    four_wheel_drive: true,
                    ..Default::default()
                },
            );
            let ms = t0.elapsed().as_secs_f64() * 1000.;
            let lb = world.loading();
            step_ms.push(ms);
            detail_ticks.push((
                tick,
                ms,
                (lb.load_time - la.load_time).as_secs_f64() * 1000.,
                (lb.save_time - la.save_time).as_secs_f64() * 1000.,
                (lb.activation_time - la.activation_time).as_secs_f64() * 1000.,
                lb.completed - la.completed,
            ));
            let kmh = world.diagnostics().speed * 3.6;
            max_kmh = max_kmh.max(kmh);
            if kmh >= 60. {
                above_60 += 1;
            }
        }
        detail_ticks.sort_by(|a, b| b.1.total_cmp(&a.1));
        for &(t, ms, load, save, act, done) in detail_ticks.iter().take(5) {
            eprintln!(
                "  {label} slow tick={t} step={ms:.2}ms load={load:.2}ms save={save:.2}ms act={act:.2}ms completed={done}"
            );
        }
        let after = world.loading();
        let dist = {
            let [x, _, z] = world.pose().position.relative_to(start);
            x.hypot(z)
        };
        let waits = after.waits - before.waits;
        assert_eq!(waits, 0, "{label}: simulation tick waited on disk I/O");
        let total_ms: f64 = step_ms.iter().sum();
        let mean_ms = total_ms / step_ms.len() as f64;
        step_ms.sort_by(f64::total_cmp);
        let pct = |p: usize| step_ms[(step_ms.len() * p).div_ceil(100) - 1];
        let sim_ms = ticks as f64 * dt * 1000.;
        let rt_pct = (sim_ms / total_ms * 100.).min(100.);
        eprintln!(
            "DIVIDE {label}: dist={dist:.1}m max_kmh={max_kmh:.1} ticks>=60kmh={above_60}/{ticks} \
             requests={} completed={} prefetched={} late_reads={} waits={waits} \
             step_ms(mean={mean_ms:.2} p50={:.2} p95={:.2} max={:.2}) rt={rt_pct:.1}%",
            after.requests,
            after.completed,
            after.prefetched,
            after.late_reads,
            pct(50),
            pct(95),
            pct(100),
        );
        world.close_store()?;
    }
    Ok(())
}
