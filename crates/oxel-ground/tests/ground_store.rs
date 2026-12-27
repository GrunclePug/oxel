//! The pickup makes the ruts. A vehicle-free world then moves the simulation
//! centre at 300 m/s and cuts a shallow, identifiable mark every 10 m.
//! Only the terrain passes between worlds.
use oxel_ground::{Brush, CELL, Column, Controls, Domain, Location, Tool};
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
    world.open_store(path, 77, 42, 1)?;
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
    let mut marks = Vec::with_capacity(metres / 10);
    let mut ticks = Vec::with_capacity(2 * metres / STEP_M);
    let centre = |m: usize| Location::new(0., 0., m as f64);
    if report {
        memory(&world, 0);
    }
    for m in (STEP_M..=metres).step_by(STEP_M) {
        let start = Instant::now();
        world.step_empty(DT, centre(m));
        ticks.push(start.elapsed());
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
        let start = Instant::now();
        world.step_empty(DT, centre(m));
        ticks.push(start.elapsed());
        if mark_here(m) {
            marks[m / 10 - 1].check(&world);
        }
        if report && m.is_multiple_of(500) {
            memory(&world, 2 * metres - m);
        }
    }
    for rut in &ruts {
        rut.check(&world);
    }
    if disk {
        world.flush_store()?;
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
            reopened.step_empty(DT, mark.at);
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
