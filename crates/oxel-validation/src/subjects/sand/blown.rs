//! Wind over sand that is not flat, and what comes of it.
use crate::Bench;
use oxel_drift::law::{Grain, Surface};
use oxel_drift::sheet::{Cell, Sheet};
use oxel_drift::{CELL, Drift, SIDE, Weather};
use oxel_systems::{GRAVITY, Time};
use std::f64::consts::{FRAC_PI_2, TAU};

/// Speed along the ground over that on flat land, by cells along a row of tiles.
fn wind(tiles: usize, round: bool, height: impl Fn(f64) -> f64) -> Vec<f64> {
    let sheet = Sheet::new([tiles, 1], [round, true], |x, _| Cell {
        floor: height((x as f64 + 0.5) * CELL),
        ..Cell::default()
    });
    let drag = sheet.drag([1., 0.]);
    drag[..tiles * SIDE]
        .iter()
        .map(|share| share.sqrt())
        .collect()
}
fn highest(row: &[f64]) -> usize {
    (0..row.len())
        .max_by(|&a, &b| row[a].total_cmp(&row[b]))
        .unwrap_or(0)
}

/// A dome of sand 2 m high and some 30 m long, close to a wave of 45 m. The wind
/// 11 cm up swung by 0.27 of its mean and was strongest 3.2 m before the crest.
/// The two numbers of the law come from this dome. The spread is that of the two:
/// 3.4 +- 0.4 and 1.55 +- 0.05.
pub fn wind_over_a_dome(bench: &mut Bench) {
    const TILES: usize = 60;
    let wave = TAU / 45.;
    let row = wind(TILES, true, |x| 1.1 * (wave * x).cos());
    // One wave in the middle.
    let first = (45. / CELL) as usize;
    let one = &row[first..2 * first];
    let (low, high) = one
        .iter()
        .fold((f64::INFINITY, 0_f64), |(a, b), &v| (a.min(v), b.max(v)));
    let swing = (high - low) / (high + low);
    bench
        .near("swing of the wind", "", swing, 0.27, 0.03)
        .fitted();
    let before = 2. * 45.
        - (highest(&row[first + first / 2..2 * first + first / 2]) + first + first / 2) as f64
            * CELL;
    bench
        .near("strongest so far before the crest", "m", before, 3.2, 0.5)
        .fitted();
}

/// A bell-shaped hill in a tunnel, 10 cm high with slopes up to 0.26. Close to the
/// ground the wind was 1.77 times as fast at the crest 3 cm up and 1.6 times 5 cm
/// up. In the lee it parted from the ground at times and blew with 0.46 of its
/// speed. The rig takes a hill 20 times as large, which the cells can follow.
pub fn wind_over_a_hill(bench: &mut Bench) {
    const TILES: usize = 48;
    let middle = 0.5 * (TILES * SIDE) as f64 * CELL;
    let row = wind(TILES, false, |x| 2. / (1. + ((x - middle) / 5.).powi(2)));
    let at = |x: f64| row[((middle + x) / CELL) as usize];
    let crest = bench.within("speed at the crest", "", at(0.), 1.6..=1.77);
    crest.gap("LIFT = 3.4 in oxel-drift/shape.rs caps crest speedup at 1.54 against measured 1.77");
    bench.near("in the lee, 2.8 lengths on", "", at(14.), 0.46, 0.1);
}

/// Way over which the flux of sand comes up to what the wind can carry: in a
/// tunnel, over a flattened bed in the field, and behind a bed of gravel. The law
/// takes the mean of nine sands.
pub fn flux_comes_up(bench: &mut Bench) {
    let way = |microns: f64| Grain::Sand(1e-6 * microns).pick(1.2);
    let reading = bench.near("120 µm in a tunnel", "m", way(120.), 0.7, 0.07);
    reading
        .fitted()
        .gap("one factor stands for nine sands, and this one needs more way");
    bench
        .near("185 µm in the field", "m", way(185.), 1., 0.2)
        .fitted();
    bench.near("190 µm behind gravel", "m", way(190.), 0.95, 0.2);
}

/// How a flat field of sand gets its dunes. Low waves of one length grow or fade
/// each at its own rate. A flattened plot in the Tengger desert grew waves of 15 m
/// first, and those shorter than 9 m faded. Its sand of 190 µm comes up to the
/// load in 0.95 m. That of the rig, 250 µm, does so in 1.1 m, and all lengths grow
/// with it. The theory with what the authors measured of the wind gives 18.5 m for
/// their sand, so it misses the plot in the same direction as the law.
pub fn dunes_grow(bench: &mut Bench) {
    let rate = |tiles: usize| {
        let long = (tiles * SIDE) as f64 * CELL;
        let high = 0.004 * long;
        let mut sheet = Sheet::new([tiles, 1], [true, true], |x, _| Cell {
            sand: 1600. * (1. + high * (TAU * (x as f64 + 0.5) * CELL / long).cos()),
            ..Cell::default()
        });
        let size = |sheet: &Sheet| {
            let part = |turn: f64| {
                let row = (0..tiles * SIDE).map(|x| {
                    let angle = TAU * (x as f64 + 0.5) * CELL / long;
                    sheet.cell(x, 0).top() * (angle + turn).cos()
                });
                row.sum::<f64>()
            };
            part(0.).hypot(part(FRAC_PI_2))
        };
        let before = size(&sheet);
        // A wave this low moves by less than what counts in a world.
        let mut drift = Drift::default();
        drift.matters = Some(0.);
        sheet.expose(&mut drift, Time(0));
        let to = Time(0).ticks(60 * 3600);
        sheet.blow(
            &mut drift,
            &Weather::steady(10., FRAC_PI_2, 20.),
            [Time(0), to],
        );
        (size(&sheet) / before).ln()
    };
    let scale = 1.1 / 0.95;
    let rates: Vec<[f64; 2]> = (2..=16)
        .map(|n| [(n * SIDE) as f64 * CELL, rate(n)])
        .collect();
    let best = rates.iter().fold(
        [0., f64::NEG_INFINITY],
        |a, &b| if b[1] > a[1] { b } else { a },
    );
    let waves = "the theory of low hills itself gives waves longer than the plot grew";
    let (long, spread) = (15. * scale, 4. * scale);
    let fastest = bench.near("length that grows fastest", "m", best[0], long, spread);
    fastest.gap(waves);
    let short = rates.iter().take_while(|r| r[1] < 0.).last();
    let fades = short.map_or(0., |r| r[0]);
    let (long, spread) = (8.5 * scale, 2. * scale);
    let longest = bench.near("longest that fades", "m", fades, long, spread);
    longest.gap(waves);
}

/// A dune 30 m wide and 1.9 m high creeps along a desert floor. Dunes in the
/// Atlantic Sahara, on photographs 30 years apart, went 45 Q / (W + 16.6 m), with
/// their width W and the flux Q over flat sand. Four sets of them gave 67 to 90 m²
/// in a year for the flux of one wind, and that is the spread. The rig begins with
/// a round pile, which has 18 hours to take its shape.
pub fn dune_creeps(bench: &mut Bench) {
    const WIDE: f64 = 30.;
    const WIND: f64 = 14.;
    const HOUR: i64 = 60 * 3600;
    let across = 16 * SIDE;
    let mut sheet = Sheet::new([24, 16], [false, false], |x, z| {
        let along = (x as f64 + 0.5) * CELL - 18.;
        let aside = (z as f64 + 0.5 - 0.5 * across as f64) * CELL;
        let far = along.hypot(aside) / (0.5 * WIDE);
        Cell {
            sand: 1600. * 1.9 * (1. - far * far).max(0.),
            ..Cell::default()
        }
    });
    let middle = |sheet: &Sheet| {
        let cells = (0..24 * SIDE).flat_map(|x| (0..across).map(move |z| (x, z)));
        let sums = cells.fold([0.; 2], |[all, far], (x, z)| {
            let kg = sheet.cell(x, z).sand;
            [all + kg, far + kg * x as f64 * CELL]
        });
        sums[1] / sums[0]
    };
    let mut drift = Drift::default();
    sheet.expose(&mut drift, Time(0));
    let weather = Weather::steady(WIND, FRAC_PI_2, 20.);
    let [begins, ends] = [18, 24].map(|hours| Time(0).ticks(HOUR * hours));
    sheet.blow(&mut drift, &weather, [Time(0), begins]);
    let before = middle(&sheet);
    sheet.blow(&mut drift, &weather, [begins, ends]);
    let flat = Surface::sand(0.25e-3, 0., weather.air, GRAVITY);
    let flux = flat.load(flat.friction(WIND, 10., GRAVITY), weather.air, GRAVITY) / 1600.;
    let way = 45. * flux / (WIDE + 16.6) * 6. * 3600.;
    bench.near(
        "way in 6 hours",
        "m",
        middle(&sheet) - before,
        way,
        0.15 * way,
    );
}
