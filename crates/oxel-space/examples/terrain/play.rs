//! The pickup on a generated planet, as the game would start it, with the
//! time that a player waits: `play [place | x y z] [seconds] [plain]`, with a
//! key of [`PLACES`](oxel_space::terrain::places::PLACES).
use glam::DVec3;
use oxel_ground::{Column, Controls, Domain, Geology, Location, Mesh};
use oxel_space::terrain::{land::Land, places::Place, sphere::RADIUS};
use oxel_space::{ChartGround, Globe, Relief, Shape};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Counts what the engine asks for.
struct Counted(ChartGround, Arc<AtomicU64>);
impl Geology for Counted {
    fn column(&self, cell: [i128; 2]) -> Column {
        self.1.fetch_add(1, Relaxed);
        self.0.column(cell)
    }
    fn temperature(&self) -> f64 {
        self.0.temperature()
    }
    fn spawn(&self) -> Location {
        self.0.spawn()
    }
}
/// Seconds that all threads of this program have worked. Unlike the clock it
/// hardly depends on what else the machine does.
fn work() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let field = |k: usize| {
        stat.rsplit(')')
            .next()
            .and_then(|s| s.split_whitespace().nth(k))
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.)
    };
    (field(11) + field(12)) / 100.
}

/// The water every 8 m around a place, beside each other: its level over that place
/// in cm, its depth in cm and its speed in cm/s.
fn water(world: &Domain, here: Location) {
    let zero = world.sample(here).height;
    println!("level, depth and speed of the water within 64 m:");
    for z in (-8..=8).rev() {
        let row: Vec<_> = (-8..=8)
            .rev()
            .map(|x| world.sample(here.translated([f64::from(x) * 8., 0., f64::from(z) * 8.])))
            .collect();
        let of = |f: &dyn Fn(&oxel_ground::TerrainSample) -> f64| -> String {
            row.iter()
                .map(|s| {
                    if s.liquid > 1e-4 {
                        format!("{:5.0}", 100. * f(s))
                    } else {
                        "    .".into()
                    }
                })
                .collect()
        };
        println!(
            "{} |{} |{}",
            of(&|s| s.water - zero),
            of(&|s| s.liquid),
            of(&|s| s.flow[0].hypot(s.flow[1]))
        );
    }
}

fn main() {
    let plain = std::env::args().next_back().is_some_and(|a| a == "plain");
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a != "plain").collect();
    let place = args.first().and_then(|a| Place::find(a));
    let args: Vec<f64> = args
        .iter()
        .skip(place.iter().count())
        .map(|a| a.parse().expect("numbers"))
        .collect();
    let up = match place {
        Some(place) => place.up(),
        None if args.len() >= 3 => DVec3::new(args[0], args[1], args[2]).normalize(),
        None => DVec3::new(-0.52, 0.31, 0.2).normalize(),
    };
    let seconds = args
        .get(if args.len() >= 3 { 3 } else { 0 })
        .copied()
        .unwrap_or(20.);
    let clock = Instant::now();
    let asked = Arc::new(AtomicU64::new(0));
    let (busy, count) = (std::cell::Cell::new(work()), asked.clone());
    let tick = |what: &str, since: Instant| {
        println!(
            "{what}: {:.0} ms, {:.2} s of work, {} columns",
            since.elapsed().as_secs_f64() * 1e3,
            work() - busy.get(),
            count.swap(0, Relaxed)
        );
        busy.set(work());
    };
    let land = Arc::new(Land::open(7).expect("a globe"));
    tick("globe", clock);
    let c = Instant::now();
    land.prepare(up, 1800.);
    tick("ground within 1.8 km", c);
    let c = Instant::now();
    let n = 20_000;
    let mut sum = 0.;
    for k in 0..n {
        sum += land
            .column(
                (up + DVec3::new(f64::from(k % 200), f64::from(k / 200), 0.) * 2.2e-8).normalize(),
            )
            .height;
    }
    println!(
        "a column {:.0} ns, mean height {:.1} m",
        c.elapsed().as_secs_f64() * 1e9 / f64::from(n),
        sum / f64::from(n)
    );
    let ground = place.map_or_else(
        || {
            let charts = Globe::new(
                0,
                Shape {
                    radius: RADIUS,
                    flat: 0.,
                },
            );
            let chart = charts.owner_at(up);
            let mut start = chart.place(charts.shape.point(up, 0.));
            start.local[1] = 0.;
            ChartGround::of(land.clone(), chart, start.on(0))
        },
        |p| p.ground(&land),
    );
    let (chart, start) = (ground.chart, ground.start);
    let c = Instant::now();
    let mut sum = 0.;
    for k in 0..n {
        sum += chart
            .cell([
                start.cell[0] + i128::from(k % 200),
                start.cell[1] + i128::from(k / 200),
            ])
            .x;
    }
    println!(
        "a direction {:.0} ns {sum:.0}",
        c.elapsed().as_secs_f64() * 1e9 / f64::from(n)
    );
    let c = Instant::now();
    // "plain" as the last word drives over ground that costs nothing.
    let mut world = if plain {
        Domain::new_with_pickup(|[x, z]: [f64; 2]| Column {
            height: (0.05 * x).sin() + (0.07 * z).cos(),
            soil: [0.1, 0.2, 0.3, 0.],
            ..Default::default()
        })
    } else {
        Domain::new_with_pickup(Counted(ground, asked))
    };
    tick("world", c);
    let mut mesh = Mesh::default();
    let c = Instant::now();
    world.mesh(world.pose().position, 1800., 2, &mut mesh);
    tick("first mesh", c);
    println!("{} vertices", mesh.vertices.len());
    let (mut steps, mut meshes) = (Vec::new(), Vec::new());
    let c = Instant::now();
    for k in 0..(seconds * 60.) as usize {
        let c = Instant::now();
        world.step(
            1. / 60.,
            Controls {
                throttle: 0.8,
                steer: 0.1 * (k as f64 / 200.).sin(),
                ..Default::default()
            },
        );
        steps.push(c.elapsed().as_secs_f64() * 1e3);
        if k % 6 == 0 {
            let c = Instant::now();
            world.mesh(world.pose().position, 1800., 2, &mut mesh);
            meshes.push(c.elapsed().as_secs_f64() * 1e3);
        }
        if k % 300 == 299 {
            let (d, pose) = (world.diagnostics(), world.pose());
            println!(
                "{:4} s: {} tiles move, {} cells of water, {} steps, {:.1} km/h, {:.2} m of water",
                (k + 1) / 60,
                d.dynamic_tiles,
                d.water_cells,
                d.substeps,
                3.6 * d.speed,
                world.sample(pose.position).liquid
            );
        }
        if k % 900 == 899 {
            water(&world, world.pose().position);
        }
    }
    tick("drive", c);
    for (name, mut v) in [("step", steps), ("mesh", meshes)] {
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
        println!(
            "{name}: median {:.1}, 99 % {:.1}, longest {:.1} ms",
            at(0.5),
            at(0.99),
            at(1.)
        );
    }
    let pose = world.pose();
    let up_now = chart.up(pose.position.on(chart.id));
    println!(
        "drove {:.0} m to {up_now:?}, {:.1} m high, {} tiles",
        (up_now - up).length() * 6.371e6,
        pose.position.local[1],
        land.world().held()
    );
}
