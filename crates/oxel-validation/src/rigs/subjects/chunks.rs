//! Only what moves may cost time, and nobody may be able to tell. The open
//! world is part of the subject here, so some rigs leave the box.
use crate::{Bench, Rig, tick, ticks};
use oxel_ground::{CELL, Column, Domain, Location, Material};
use std::f64::consts::TAU;

const DESIGN: &str = "Adaptive chunk stepping, cell selection, and residency invariants";

pub const RIGS: &[Rig] = &[
    Rig::new("chunks/own-steps-in-a-tank", DESIGN, own_steps_in_a_tank),
    Rig::new(
        "chunks/own-steps-over-levels",
        DESIGN,
        own_steps_over_levels,
    ),
    Rig::new("chunks/still-water-is-free", DESIGN, still_water_is_free),
    Rig::new(
        "chunks/waves-choose-their-cells",
        DESIGN,
        waves_choose_their_cells,
    ),
    Rig::new(
        "chunks/a-heap-wakes-its-ground",
        DESIGN,
        a_heap_wakes_its_ground,
    ),
    Rig::new(
        "chunks/a-long-way-costs-no-more",
        DESIGN,
        a_long_way_costs_no_more,
    ),
    Rig::new("chunks/put-away-and-back", DESIGN, put_away_and_back),
    Rig::new("chunks/a-swing-dies-down", DESIGN, a_swing_dies_down),
];

/// What two worlds show at the same places over time.
struct Pair {
    /// Sums of squares: of the wave in the reference, and of the difference.
    wave: f64,
    apart: f64,
    /// Greatest difference in the time at which a wave arrives, over that time.
    late: f64,
    /// Cells solved per step by the reference and by the usual way.
    cells: [usize; 2],
}

/// Runs a world with all of its water awake at one step beside the same world
/// as it is played, and compares the surface at `places` in every tick.
fn side_by_side(make: impl Fn() -> Domain, still: f64, places: &[Location], seconds: f64) -> Pair {
    let mut worlds = [make(), make()];
    worlds[0].set_restless(true);
    let volume = |w: &Domain| w.inventory().water_equivalent_m3();
    let before = volume(&worlds[1]);
    let mut cells = [0; 2];
    let mut seen = [vec![], vec![]];
    for _ in 0..ticks(seconds) {
        for ((world, cells), seen) in worlds.iter_mut().zip(&mut cells).zip(&mut seen) {
            world.step_empty(tick(), Location::ZERO);
            *cells += world.diagnostics().water_cells;
            let row = places.iter().map(|&at| {
                let s = world.sample(at);
                s.height + s.liquid - still
            });
            seen.push(row.collect::<Vec<_>>());
        }
    }
    let lost = (volume(&worlds[1]) - before).abs();
    assert!(lost < 1e-9, "{lost} m³ of water went missing");
    let [real, ours] = seen;
    let square = |f: &dyn Fn(usize, usize) -> f64| -> f64 {
        let all = (0..real.len()).flat_map(|t| (0..places.len()).map(move |i| (t, i)));
        all.map(|(t, i)| f(t, i).powi(2)).sum()
    };
    // A wave has arrived once the surface stands at half of its first height there.
    let arrival = |rows: &[Vec<f64>], i: usize, half: f64| {
        let t = rows.iter().position(|r| r[i] > half)?;
        let below = if t > 0 { rows[t - 1][i] } else { half };
        Some(tick() * (t as f64 - (rows[t][i] - half) / (rows[t][i] - below).max(1e-12)))
    };
    let late = (0..places.len())
        .filter(|&i| real[0][i].abs() < 1e-3)
        .filter_map(|i| {
            let half = 0.5 * real.iter().map(|r| r[i]).fold(0., f64::max);
            let [ours, real] = [arrival(&ours, i, half)?, arrival(&real, i, half)?];
            // Next to where the wave starts there is no way to be late on.
            (real > 0.5).then_some((ours / real - 1.).abs())
        });
    Pair {
        late: late.fold(0., f64::max),
        wave: square(&|t, i| real[t][i]),
        apart: square(&|t, i| ours[t][i] - real[t][i]),
        cells,
    }
}

impl Pair {
    fn read(&self, bench: &mut Bench) {
        // Tolerance for a lake whose chunk steps vary. Running all
        // water at half the step differs by 0.8 and 1.0 % in these two rigs.
        bench
            .within(
                "difference to all water awake, over the wave",
                "1",
                (self.apart / self.wave).sqrt(),
                0. ..=0.02,
            )
            .must();
        bench
            .within(
                "a wave arrives early or late, over its time",
                "1",
                self.late,
                0. ..=0.02,
            )
            .must();
    }
}

/// The middle of the cell at `[x, z]`, where a sample is that cell alone.
fn middle(x: f64, z: f64) -> Location {
    let [x, z] = [x, z].map(|v| ((v / CELL).floor() + 0.5) * CELL);
    Location::new(x, 0., z)
}

/// Water falls into the deep end of a tank, and the wave runs up a shelf. All
/// cells have one size, so only the depth sets the step.
fn own_steps_in_a_tank(bench: &mut Bench) {
    let tank = || {
        Domain::new_box(
            |[x, _]: [f64; 2]| Column {
                height: (0.15 * x).clamp(0., 0.9),
                hardness: 1.,
                joints: 0.,
                water_level: Some(if x < -6. { 1.2 } else { 1. }),
                ..Column::default()
            },
            [[-9., -0.5], [9., 0.5]],
        )
    };
    let places: Vec<_> = (0..60)
        .map(|i| middle(-8.8 + 0.3 * f64::from(i), 0.))
        .collect();
    side_by_side(tank, 1., &places, 8.).read(bench);
}

/// A pile of water falls into a shallow lake, and its ring crosses tiles of
/// three cell sizes.
fn own_steps_over_levels(bench: &mut Bench) {
    let lake = || {
        Domain::new_empty(|[x, z]: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            water_level: Some(if x.hypot(z) < 1.5 { 0.3 } else { 0.1 }),
            ..Column::default()
        })
    };
    let places: Vec<_> = (0..60).map(|i| middle(0.3 * f64::from(i), 0.)).collect();
    let pair = side_by_side(lake, 0.1, &places, 12.);
    pair.read(bench);
    // Alone, the 49 finest tiles here can step every 2 ticks and the others
    // every 4, which is 0.42 of what all do in every tick. A fifth more is for
    // the pile while it falls.
    bench
        .within(
            "cells solved, over all water awake",
            "1",
            pair.cells[1] as f64 / pair.cells[0] as f64,
            0. ..=0.52,
        )
        .must();
}

/// A lake that nobody touches is looked at once and never again.
fn still_water_is_free(bench: &mut Bench) {
    let mut lake = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.4 * (0.3 * x).sin() * (0.2 * z).cos(),
        hardness: 1.,
        joints: 0.,
        water_level: Some(0.1),
        ..Column::default()
    });
    let mut later = 0;
    for i in 0..ticks(2.) {
        lake.step_empty(tick(), Location::ZERO);
        if i >= ticks(1. / 6.) {
            later += lake.diagnostics().water_cells;
        }
    }
    bench
        .within(
            "cells solved in still water after 1/6 s",
            "1",
            later as f64,
            0. ..=0.,
        )
        .must();
}

/// From one hollow to the next: four tiles of 16 cells.
const HOLLOWS: f64 = 64. * CELL;

/// Dry sand, 0.6 m deep, with hollows of half a metre that hold 0.2 m of water
/// if `wet`.
fn sand(wet: bool) -> impl Fn([f64; 2]) -> Column + Clone {
    move |[x, z]| {
        let [x, z] = [x, z].map(|v| (v * TAU / HOLLOWS).cos());
        let hollow = if wet { 0.25 * (x * z - 1.) } else { 0. };
        Column {
            height: hollow,
            soil: [0., 0.6, 0., 0.],
            moisture: 0.,
            water_level: wet.then_some(-0.3),
            ..Column::default()
        }
    }
}

/// A column of sand falls on ground that sleeps, and nobody is near. It must
/// come to lie as in a box where all cells are there from the start.
fn a_heap_wakes_its_ground(bench: &mut Bench) {
    let far = Location::new(80., 0., 0.);
    let mut worlds = [
        (
            Domain::new_box(sand(false), [[-5., -5.], [5., 5.]]),
            Location::ZERO,
        ),
        (Domain::new_empty(sand(false)), far),
    ];
    let cells = 4 * 7;
    let mut heaps = worlds.iter_mut().map(|(world, observer)| {
        world.release_column(middle(0., 0.), 0.7, 1.2, Material::Sand);
        for _ in 0..ticks(4.) {
            world.step_empty(tick(), *observer);
        }
        let row = |i: i32| (-cells..=cells).map(move |j| [i, j].map(|n| f64::from(n) * CELL));
        (-cells..=cells)
            .flat_map(row)
            .map(|[x, z]| world.sample(middle(x, z)).height)
            .collect::<Vec<_>>()
    });
    let (real, ours) = (
        heaps.next().expect("there are two worlds"),
        heaps.next().expect("there are two worlds"),
    );
    let apart = real
        .iter()
        .zip(&ours)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max);
    // Below a millimetre nobody sees it in loose sand.
    bench
        .within(
            "largest difference to a heap in a box",
            "m",
            apart,
            0. ..=1e-3,
        )
        .must();
    // The heap is there and has run out beyond where it stood.
    let top = ours.iter().copied().fold(0., f64::max);
    bench.within("height of the heap", "m", top, 0.2..=1.);
}

/// Something falls every 63 m along a way of 1.5 km. The last places must ask
/// no more of a tick than the first, whatever was left behind.
fn a_long_way_costs_no_more(bench: &mut Bench) {
    const STOPS: usize = 25;
    let mut world = Domain::new_empty(sand(true));
    let mut work = [0.; STOPS];
    for (stop, work) in work.iter_mut().enumerate() {
        // Each place looks the same, down to where the borders of tiles run.
        let at = middle(7. * HOLLOWS * stop as f64, 0.);
        for i in 0..ticks(1.5) {
            if i == ticks(1. / 6.) {
                world.release_column(at, 0.6, 0.6, Material::Sand);
            }
            world.step_empty(tick(), at);
            *work += world.diagnostics().dynamic_tiles as f64;
        }
    }
    let mean = |stops: &[f64]| stops.iter().sum::<f64>() / stops.len() as f64;
    let (first, last) = (mean(&work[2..7]), mean(&work[STOPS - 5..]));
    bench
        .within(
            "tiles that move after 1.5 km, over those after 0.4 km",
            "1",
            last / first,
            0.95..=1.05,
        )
        .must();
    let (_, stored, _) = world.residency();
    bench.within(
        "tiles put away on the way, for each heap",
        "1",
        stored as f64 / STOPS as f64,
        1. ..=100.,
    );
}

/// A heap in wet hollows is put away and fetched a hundred times.
fn put_away_and_back(bench: &mut Bench) {
    let mut world = Domain::new_empty(sand(true));
    let here = Location::ZERO;
    world.release_column(here, 0.7, 0.8, Material::Sand);
    for _ in 0..ticks(10.) {
        world.step_empty(tick(), here);
    }
    let look = |world: &Domain| -> Vec<f64> {
        let at = (-200..200).map(|i| world.sample(middle(0.02 * f64::from(i), 0.3)));
        at.flat_map(|s| [s.height, s.liquid]).collect()
    };
    let (stocks, seen) = (world.inventory(), look(&world));
    let mut stored = 0;
    for _ in 0..100 {
        world.step_empty(tick(), Location::new(150., 0., 0.));
        world.step_empty(tick(), Location::new(150., 0., 0.));
        stored += usize::from(world.residency().1 > 0);
        world.step_empty(tick(), here);
    }
    let after = world.inventory();
    let minerals = (0..4).map(|k| (after.minerals_m3[k] - stocks.minerals_m3[k]).abs());
    let water = (after.water_equivalent_m3() - stocks.water_equivalent_m3()).abs();
    let moved = look(&world)
        .iter()
        .zip(&seen)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max);
    bench
        .within("times it was put away", "1", stored as f64, 100. ..=100.)
        .must();
    // A difference of two sums over some thousand cells rounds at 1e-15 m³.
    bench
        .within(
            "minerals lost or made",
            "m³",
            minerals.fold(0., f64::max),
            0. ..=1e-13,
        )
        .must();
    bench
        .within("water lost or made", "m³", water, 0. ..=1e-13)
        .must();
    bench
        .within("largest change of a surface", "m", moved, 0. ..=1e-4)
        .must();
}

/// Height of a ring of long waves around a hump `top·exp(-r²/w²)` that is let go
/// in still water of depth `h`, by the Hankel transform of the linear equations.
fn ring(top: f64, w: f64, h: f64, r: f64, t: f64) -> f64 {
    let mean = |n: usize, to: f64, f: &dyn Fn(f64) -> f64| {
        (0..n)
            .map(|i| f(to * (i as f64 + 0.5) / n as f64))
            .sum::<f64>()
            / n as f64
    };
    let bessel = |x: f64| mean(80, TAU / 2., &|a| (x * a.sin()).cos());
    let most = 12. / w;
    let c = (9.81 * h).sqrt();
    0.5 * top
        * w
        * w
        * most
        * mean(400, most, &|k| {
            k * (-0.25 * k * k * w * w).exp() * bessel(k * r) * (c * k * t).cos()
        })
}

/// A hump falls into a lake of 3 m. Far waves run on cells of 1.1 m where they
/// are smooth enough. They must not be further from the truth for it than they
/// are if all of them run on cells of 0.56 m.
fn waves_choose_their_cells(bench: &mut Bench) {
    const DEPTH: f64 = 3.;
    let (top, w) = (0.2, 2.);
    let lake = move |[x, z]: [f64; 2]| Column {
        height: -DEPTH,
        hardness: 1.,
        joints: 0.,
        water_level: Some(top * (-(x * x + z * z) / (w * w)).exp()),
        ..Column::default()
    };
    let mut worlds = [Domain::new_empty(lake), Domain::new_empty(lake)];
    worlds[0].set_restless(true);
    let (mut wave, mut wrong, mut crest) = (0., [0.; 2], [0_f64; 2]);
    let mut coarse = 0;
    let mut gauge = Vec::new();
    for i in 1..=ticks(5.) {
        for world in &mut worlds {
            world.step_empty(tick(), Location::ZERO);
        }
        if i % ticks(0.5) != 0 {
            continue;
        }
        for r in (8..28).map(f64::from) {
            let at = middle(r, 0.);
            let truth = ring(
                top,
                w,
                DEPTH,
                at.relative_to(Location::ZERO)[0].hypot(0.5 * CELL),
                f64::from(i) * tick(),
            );
            wave += truth * truth;
            // The player and a hull encounter the sum at one instant.
            // A crest arriving late in swell cannot make up an earlier loss.
            for (j, world) in worlds.iter().enumerate() {
                let s = world.sample(at);
                let flow = s.height + s.liquid;
                let swell = world.swell().at(at).height;
                let height = flow + swell;
                wrong[j] += (height - truth).powi(2);
                if j == 1 && r == 20. {
                    crest = [crest[0].max(truth), crest[1].max(height)];
                    gauge.push((f64::from(i) * tick(), [truth, flow, swell, height]));
                }
            }
            coarse += usize::from(worlds[1].active_pitch(at).is_some_and(|p| p > 1.));
        }
    }
    for (i, name) in ["long-wave theory", "flow", "swell", "combined"]
        .iter()
        .enumerate()
    {
        bench.curve(
            &format!("{name} at 20 m"),
            ["s", "m"],
            gauge.iter().map(|(t, h)| [*t, h[i]]),
        );
    }
    let [fine, ours] = wrong.map(|w: f64| (w / wave).sqrt());
    bench
        .within(
            "error on chosen cells over that on cells of 0.56 m",
            "1",
            ours / fine,
            0. ..=1.1,
        )
        .must();
    // Waves that keep their height need their smaller cells for longer.
    bench.within(
        "places on cells of 1.1 m",
        "1",
        coarse as f64 / 200.,
        0.1..=1.,
    );
    bench.near(
        "height of the crest 20 m away",
        "m",
        crest[1],
        crest[0],
        0.1 * crest[0],
    );
}

/// A pond of 52 by 8 m in rock swings up and down in its middle. Seen from
/// there, its tiles have three cell sizes and steps of 1/4 to 4 ticks. That may
/// not keep the swing alive: at a border between two steps it is easy to push
/// the water a little in the direction in which it goes anyway.
fn a_swing_dies_down(bench: &mut Bench) {
    const DEPTH: f64 = 0.45;
    let pond = |[x, z]: [f64; 2]| Column {
        height: (DEPTH * ((x / 26.).powi(2) + (z / 4.).powi(2))).min(2. * DEPTH),
        hardness: 1.,
        joints: 0.,
        water_level: Some(DEPTH + 0.02 * (x / 26. * TAU / 2.).cos()),
        ..Column::default()
    };
    // Every other cell of the finest size.
    let spots: Vec<_> = (-94..94)
        .flat_map(|i| (-15..15).map(move |j| [i, j].map(|n| 2. * f64::from(n) * CELL)))
        .map(|[x, z]| middle(x, z))
        .collect();
    let energy = |world: &Domain| {
        let wet: Vec<_> = spots
            .iter()
            .map(|&at| world.sample(at))
            .filter(|s| s.water > 0.)
            .collect();
        let level = wet.iter().map(|s| s.height + s.water).sum::<f64>() / wet.len() as f64;
        let of = |s: &oxel_ground::TerrainSample| {
            let speed = s.flow[0].hypot(s.flow[1]);
            500. * s.water * speed * speed + 4905. * (s.height + s.water - level).powi(2)
        };
        wet.iter().map(of).sum::<f64>() * 4. * CELL * CELL
    };
    // One world with all of its water at one step, and one as it is played.
    let mut sums = [0.; 2];
    for (k, sum) in sums.iter_mut().enumerate() {
        let mut world = Domain::new_empty(pond);
        world.set_restless(k == 0);
        for i in 0..ticks(45.) {
            world.step_empty(tick(), Location::ZERO);
            // The last 20 s, which is about how long a swing takes.
            if i % ticks(0.5) == 0 && i >= ticks(25.) {
                *sum += energy(&world);
            }
        }
    }
    bench.within(
        "energy after 25 to 45 s, over that with one step for all",
        "1",
        sums[1] / sums[0],
        0. ..=1.2,
    );
}
