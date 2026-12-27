//! Plane overtopping, run B-1, Hydrological Sciences Journal 46 (2001),
//! doi:10.1080/02626660109492804, table 1. P1 is at mid-crest, 15 cm
//! downstream of the upstream corner. Read to about 3 mm from the measured
//! markers in Water 15 (2023) 3094, fig. 5, case C1, top right.
use crate::{Bench, tick, ticks};
use oxel_ground::{Brush, CELL, Column, Domain, Inventory, Location, Tool};
use oxel_validation_scenes::scene::Stand;

const HEIGHT: f64 = 0.80;
const SAND_MM: f64 = 0.86;
const INFLOW: f64 = 1.05e-3; // m³/s per metre of width
const P1: [[f64; 2]; 11] = [
    [0., HEIGHT],
    [10., 0.798],
    [20., 0.785],
    [30., 0.778],
    [40., 0.731],
    [50., 0.715],
    [60., 0.674],
    [70., 0.639],
    [80., 0.586],
    [90., 0.533],
    [100., 0.516],
];

// Approximate crest discharge [L/s per m] and reservoir stage [m] at
// the same times, Water 15 (2023), 3094, fig. 7, C1 (top row).
const HYDRAULICS: [[f64; 2]; 11] = [
    [1.05, 0.830],
    [7.7, 0.829],
    [10.7, 0.828],
    [13.4, 0.824],
    [17.8, 0.815],
    [28.1, 0.802],
    [32.4, 0.787],
    [42.6, 0.764],
    [43.3, 0.746],
    [39.4, 0.725],
    [38.4, 0.709],
];

/// The sump beyond the dam can hold the whole reservoir. The inflow
/// per metre of width is the same in both flumes.
fn flume(width: f64, stage: Option<f64>, cut: f64) -> (Domain, Location, Brush) {
    let length = 124. * CELL;
    let walls = [[0., -length], [width, length]];
    // The experiment reports 34% pores. The densest sand the ground
    // represents has 36%. Convert packed height back to loose stock so
    // the flume floor is level even after all the sand washes away.
    let packed = oxel_soil::Layer {
        soil: [0., 1., 0., 0.],
        compaction: 1.,
        ..Default::default()
    }
    .depth();
    let bed = move |[x, z]: [f64; 2]| {
        let run = if z < 0. { 3. } else { 5. };
        let sand = (HEIGHT - (z.abs() - 0.15).max(0.) / run).max(0.);
        // A pilot channel across the crest, two cells across the bottom
        // with 1:2 sides. Zero cut leaves the whole crest level for B-1.
        let side = ((x - width / 2.).abs() - CELL).max(0.);
        let sand = sand.min(HEIGHT - cut + side / 2.);
        Column {
            height: if z > 12. { -4. } else { sand },
            soil: [0., sand / packed, 0., 0.],
            compaction: 1.,
            water_level: stage.filter(|_| z < 0.),
            moisture: 0.2,
            hardness: 1.,
            ..Column::default()
        }
    };
    let tank = Stand::new(bed, walls, -4.).rims(2., [[true; 2]; 2]);
    let mut world = Domain::new_box(tank, walls);
    world.set_water(oxel_ground::WaterSettings {
        sand_mm: SAND_MM,
        ..world.water()
    });
    // The whole disc lies in one cell whose centre has unit brush weight.
    let radius = CELL / 2.;
    let inlet = Location::new(width / 2., 0., -length + 4.5 * CELL);
    let tap = Brush {
        tool: Tool::PourWater,
        radius,
        strength: INFLOW * width / (std::f64::consts::PI * radius * radius),
        ..Brush::default()
    };
    (world, inlet, tap)
}

fn balance(bench: &mut Bench, start: Inventory, end: Inventory, poured: f64) {
    let sand = end.minerals_m3[1] - start.minerals_m3[1];
    let water = end.water_equivalent_m3() - start.water_equivalent_m3() - poured;
    bench.near("sand lost", "m³", sand, 0., 1e-9).must();
    bench
        .near("water beyond the inlet", "m³", water, 0., 1e-8)
        .must();
}

pub fn sand_dike(bench: &mut Bench) {
    // Seven cells across the metre-wide flume. There are no free side
    // banks here. Turning off all slides left the B-1 hydrograph unchanged.
    let width = 7. * CELL;
    let (mut world, inlet, tap) = flume(width, Some(0.83), 0.);
    let start = world.inventory();
    let mut curve = vec![];
    let mut slides = vec![];
    let mut discharge = vec![];
    let mut storage = vec![];
    let mut error = 0.;
    let mut step = 0;
    for [time, target] in P1 {
        while time > 0. && step < ticks(time) {
            world.brush(inlet, tap, tick());
            world.step_empty(tick(), Location::ZERO);
            step += 1;
        }
        let level = world.sample(Location::new(width / 2., 0., 0.)).height;
        curve.push([time, level]);
        slides.push([time, world.diagnostics().moved_soil_m3]);
        // Like the raft test, follow the highest point as the crest
        // retreats. P1 above stays at the original measuring station.
        let crest = (-16..=4)
            .map(|i| world.sample(Location::new(width / 2., 0., (f64::from(i) + 0.5) * CELL)))
            .max_by(|a, b| a.height.total_cmp(&b.height))
            .expect("a crest");
        discharge.push([time, 1000. * crest.liquid * crest.flow[1]]);
        let pool = world.sample(Location::new(width / 2., 0., -9.));
        storage.push([time, pool.height + pool.water]);
        if time > 0. {
            error += (level - target).powi(2);
        }
    }
    balance(
        bench,
        start,
        world.inventory(),
        INFLOW * width * f64::from(step) * tick(),
    );
    for (i, name, unit, values) in [
        (0, "crest discharge", "L/s/m", discharge),
        (1, "reservoir stage", "m", storage),
    ] {
        bench.curve(
            &format!("{name} experiment"),
            ["s", unit],
            P1.iter().zip(HYDRAULICS).map(|(p, h)| [p[0], h[i]]),
        );
        bench.curve(name, ["s", unit], values);
    }
    bench.curve("slide transport", ["s", "m³"], slides);
    bench.curve("P1 experiment", ["s", "m"], P1.to_vec());
    bench.curve("P1", ["s", "m"], curve);
    // Allow one horizontal cell of retreat on the steeper (1:3) face.
    bench
        .within(
            "crest at P1, RMS error",
            "m",
            (error / (P1.len() - 1) as f64).sqrt(),
            0.0..=CELL / 3.,
        )
        .assumed();
}

/// A separate mechanism check, not a second set of B-1 observations.
/// The reservoir starts below the shoulders. Only the pilot channel
/// overtops. A dry copy checks that the initial cut holds on its own.
pub fn breach_width(bench: &mut Bench) {
    const COLUMNS: i32 = 25;
    const CUT: f64 = 0.20;
    let width = f64::from(COLUMNS) * CELL;
    // Follow the highest bed in each lane as the crest migrates. Count
    // only lanes open through the dam at half the initial notch depth.
    let opening = |world: &Domain| {
        let open = |j: &i32| {
            let x = (f64::from(*j) + 0.5) * CELL;
            (-20..=31).all(|i| {
                let z = (f64::from(i) + 0.5) * CELL;
                world.sample(Location::new(x, 0., z)).height < HEIGHT - CUT / 2.
            })
        };
        let middle = COLUMNS / 2;
        if !open(&middle) {
            return 0.;
        }
        let left = (0..middle).rev().take_while(open).count();
        let right = (middle + 1..COLUMNS).take_while(open).count();
        (left + right + 1) as f64 * CELL
    };
    let (mut dry, _, _) = flume(width, None, CUT);
    let (mut wet, inlet, tap) = flume(width, Some(0.74), CUT);
    let start = wet.inventory();
    let initial = opening(&dry);
    let mut step = 0;
    let mut span = vec![];
    let mut slides = vec![];
    for second in 0..=100 {
        let time = f64::from(second);
        while second > 0 && step < ticks(time) {
            dry.step_empty(tick(), Location::ZERO);
            wet.brush(inlet, tap, tick());
            wet.step_empty(tick(), Location::ZERO);
            step += 1;
        }
        span.push([time, opening(&wet)]);
        // Sum over internal faces. One grain may cross several. This
        // excludes both suspended sediment and rolling bed load.
        slides.push([time, wet.diagnostics().moved_soil_m3]);
    }
    balance(
        bench,
        start,
        wet.inventory(),
        INFLOW * width * f64::from(step) * tick(),
    );
    bench
        .near(
            "dry cut changes width",
            "m",
            opening(&dry) - initial,
            0.,
            0.,
        )
        .must();
    bench
        .within(
            "opening grows on overtopping",
            "m",
            opening(&wet) - initial,
            CELL..=width - initial,
        )
        .assumed();
    bench
        .within(
            "soil crosses faces by sliding",
            "m³",
            wet.diagnostics().moved_soil_m3,
            CELL.powi(3)..=f64::INFINITY,
        )
        .assumed();
    bench.curve("opening at 0.70 m", ["s", "m"], span);
    bench.curve("slide transport", ["s", "m³"], slides);
}
