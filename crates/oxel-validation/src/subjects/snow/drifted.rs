//! What the wind makes of a ground that is not flat.
use super::known;
use crate::Bench;
use oxel_drift::law::{Snow, Surface};
use oxel_drift::sheet::{Cell, Sheet};
use oxel_drift::{CELL, Drift, SIDE, Weather};
use oxel_systems::{GRAVITY, Time};
use std::f64::consts::FRAC_PI_2;

const CELSIUS: f64 = -7.;

fn loose(weather: &Weather) -> Surface {
    Snow::of(200., weather.celsius, false).surface(weather.air, GRAVITY)
}
/// A wind along X that blows so fast 1 m up over drifting snow, and the drift in
/// kg/m/s that comes with it from afar.
fn breeze(speed: f64) -> (Weather, f64) {
    let mut weather = Weather::steady(speed, FRAC_PI_2, CELSIUS);
    let snow = loose(&weather);
    let on = Surface {
        start: snow.keep,
        ..snow
    };
    let friction = on.friction(speed, 1., GRAVITY);
    let aloft = (0..5000).map(|k| 0.01 * f64::from(k));
    let aloft = aloft.min_by(|&a, &b| {
        let off = |v: f64| (on.friction(v, 10., GRAVITY) - friction).abs();
        off(a).total_cmp(&off(b))
    });
    weather.speeds = aloft.into_iter().collect();
    let comes = on.load(friction, weather.air, GRAVITY);
    (weather, comes)
}
/// So many tiles along X with 10 cm of snow, `cut` metres lower at some cells.
/// What lies below the snow does not move, so no wall of a trench slides into it.
fn field(tiles: usize, cut: impl Fn(usize) -> f64) -> Sheet {
    Sheet::new([tiles, 1], [false, true], |x, _| Cell {
        floor: 1. - cut(x),
        snow: 20.,
        density: 200.,
        ..Cell::default()
    })
}
/// kg/m of snow between two cells, for each metre across the wind.
fn heap(sheet: &Sheet, cells: std::ops::Range<usize>) -> f64 {
    cells.map(|x| sheet.cell(x, 0).snow * CELL).sum()
}

/// Trenches 1.6 to 1.8 m wide and 0.6 to 0.8 m deep across the drift caught
/// nearly all of it up to 6 or 7 m/s and more than 90 % at 10 m/s, for half an
/// hour to an hour and a half. The wind was measured 1 m up.
pub fn trench_in_wind(bench: &mut Bench) {
    const TRENCH: std::ops::Range<usize> = 40..52;
    // Snow of the lips slides into it.
    const LIPS: std::ops::Range<usize> = 38..54;
    for (speed, range) in [(7., 0.95..=1.), (10., 0.9..=1.)] {
        let mut sheet = field(5, |x| if TRENCH.contains(&x) { 0.7 } else { 0. });
        let before = heap(&sheet, LIPS);
        let (mut drift, (weather, comes)) = (Drift::default(), breeze(speed));
        sheet.expose(&mut drift, Time(0));
        sheet.blow(&mut drift, &weather, [Time(0), Time(0).ticks(60 * 1800)]);
        let caught = (heap(&sheet, LIPS) - before) / 1800.;
        let what = format!("share caught at {speed} m/s");
        bench.within(&what, "", caught / comes, range);
    }
}

/// A tractor left two ruts about 50 cm wide on a road across the wind. In up to
/// 6 m/s 1 m up "the windward rut was buried under drifted snow, while the
/// leeward rut was free".
///
/// Nobody wrote down the depth and the time, so the rig takes 20 cm and looks at
/// one rut when the other is buried. The law lets this snow lie until 7 m/s, so
/// it blows with that.
pub fn ruts_in_wind(bench: &mut Bench) {
    let starts = (0..200).map(|k| 0.1 * f64::from(k)).find(|&speed| {
        let snow = loose(&Weather::steady(0., 0., CELSIUS));
        snow.friction(speed, 1., GRAVITY) >= snow.start
    });
    let starts = starts.unwrap_or(f64::INFINITY);
    bench
        .within("wind that drifts it", "m/s", starts, 0. ..=6.)
        .gap("hardcoded tunnel roughness 0.1 mm and 0.37 mm grain raise threshold from 6.0 to 6.6 m/s");

    let ruts = [20..24, 33..37];
    let mut sheet = field(4, |x| {
        if ruts.iter().any(|r| r.contains(&x)) {
            0.2
        } else {
            0.
        }
    });
    let start = ruts.clone().map(|rut| heap(&sheet, rut));
    let whole = 0.2 * 200. * 4. * CELL;
    let (mut drift, (weather, _)) = (Drift::default(), breeze(7.));
    sheet.expose(&mut drift, Time(0));
    let filled = (0..600)
        .find_map(|minute| {
            let [from, to] = [minute, minute + 1].map(|m| Time(0).ticks(3600 * m));
            sheet.blow(&mut drift, &weather, [from, to]);
            let [near, far] = [0, 1].map(|k| (heap(&sheet, ruts[k].clone()) - start[k]) / whole);
            (near > 0.9).then_some(far)
        })
        .unwrap_or(f64::NAN);
    bench.within("filled of the leeward rut", "", filled, -0.1..=0.2);
}

/// Behind a trench that had caught all of it the drift was back at nine tenths
/// after 30 to 60 m, in more than ten trials.
pub fn drift_comes_back(bench: &mut Bench) {
    let mut sheet = field(48, |x| if (16..48).contains(&x) { 0.8 } else { 0. });
    let (mut drift, (weather, comes)) = (Drift::default(), breeze(8.));
    sheet.expose(&mut drift, Time(0));
    sheet.blow(&mut drift, &weather, [Time(0), Time(0).ticks(60 * 120)]);
    let back = (3..48).find(|&tile| drift.load([tile, 0])[0] >= 0.9 * comes);
    let metres = back.map_or(f64::INFINITY, |tile| {
        (tile as f64 - 2.5) * SIDE as f64 * CELL
    });
    bench
        .within("way to nine tenths", "m", metres, 30. ..=60.)
        .fitted();
}

/// Share of the free wind close to the ground, around things of rock.
fn slowed(tiles: [usize; 2], height: impl Fn(usize, usize) -> f64) -> Vec<f64> {
    let round = [false, tiles[1] == 1];
    let sheet = Sheet::new(tiles, round, |x, z| Cell {
        floor: height(x, z),
        ..Cell::default()
    });
    sheet
        .drag([1., 0.])
        .iter()
        .map(|share| share.sqrt())
        .collect()
}

/// A solid fence 3 m high in a field. Lidars measured the wind at 0.21 of its
/// height behind it. Up to five heights it blew back, and the rig wants a calm
/// there. The spread is the standard error with that of reading the figure.
pub fn wind_behind_a_fence(bench: &mut Bench) {
    let share = slowed([24, 1], |x, _| if x == 100 { 3. } else { 0. });
    for (heights, measured) in [
        (3., 0.),
        (5., 0.),
        (6., 0.11),
        (7., 0.35),
        (8., 0.5),
        (9., 0.64),
        (10., 0.7),
    ] {
        let what = format!("share of the wind at {heights} heights");
        let got = share[100 + (heights * 3. / CELL) as usize];
        bench.near(&what, "", got, measured, 0.06).fitted();
    }
}

/// How far the wind stays away behind blocks as long as high, from a fit to many
/// tunnels and fields that scatter by up to 30 %.
pub fn calm_behind_a_block(bench: &mut Bench) {
    const TILES: usize = 10;
    for (wide, measured) in [(1, 1.4), (4, 3.5)] {
        let across = 80 - 7 * wide / 2..80 - 7 * wide / 2 + 7 * wide;
        let share = slowed([TILES; 2], |x, z| {
            if (40..47).contains(&x) && across.contains(&z) {
                7. * CELL
            } else {
                0.
            }
        });
        let row = &share[80 * TILES * SIDE..][47..TILES * SIDE];
        let calm = row.iter().take_while(|&&share| share < 0.1).count();
        let what = format!("calm behind a block {wide} heights wide");
        let got = calm as f64 / 7.;
        let reading = bench.near(&what, "heights", got, measured, 0.3 * measured);
        known(
            reading,
            (wide == 1).then_some("a few cells too long, and seven cells make the whole height"),
        );
    }
}

/// Drifts at fences of 0.6 to 5 m that no longer grew. Their shape in heights of
/// the fence is one for all, down to a model of 6 cm, so the rig takes 56 cm. A
/// drift strayed by some 0.15 of the height from the mean.
///
/// At a solid fence it reached 10 to 12 heights to both sides. One that is half
/// open caught three times as much. The law makes little difference between the
/// two. Both go on growing for days: after 48 hours each has some 18 heights
/// squared behind it.
pub fn drifts_at_a_fence(bench: &mut Bench) {
    const FENCE: usize = 160;
    const HIGH: f64 = 4. * CELL;
    let run = |open: f64, hours: i64| {
        let mut sheet = Sheet::new([30, 1], [false, true], |x, _| Cell {
            snow: 16.5,
            fence: (x == FENCE).then_some([HIGH, open]),
            ..Cell::default()
        });
        let mut drift = Drift::default();
        sheet.expose(&mut drift, Time(0));
        let to = Time(0).ticks(60 * 3600 * hours);
        sheet.blow(
            &mut drift,
            &Weather::steady(14., FRAC_PI_2, -8.),
            [Time(0), to],
        );
        let deep = |x: usize| (sheet.cell(x, 0).top() - 0.05) / HIGH;
        (0..30 * SIDE).map(deep).collect::<Vec<_>>()
    };
    let solid = run(0., 12);
    for (heights, measured) in [(1, 0.64), (3, 0.36), (5, 0.19)] {
        let what = format!("depth {heights} heights before it");
        let reading = bench.near(&what, "heights", solid[FENCE - 4 * heights], measured, 0.15);
        let gap = match heights {
            1 => Some("the wind slows too little right before a wall"),
            3 => Some("in steps of 60 s it piles up 1 % too little, in steps of 20 s enough"),
            _ => None,
        };
        known(reading, gap);
    }
    for (heights, measured) in [(2, 0.75), (5, 0.32), (8, 0.1), (11, 0.05)] {
        let what = format!("depth {heights} heights behind it");
        let reading = bench.near(&what, "heights", solid[FENCE + 4 * heights], measured, 0.15);
        known(
            reading,
            (heights == 8).then_some(
                "behind an edge wind returns along a slope of 0.04, so drifts never end",
            ),
        );
    }
    let behind = run(0.5, 9)[FENCE + 1..]
        .iter()
        .map(|d| 0.25 * d.max(0.))
        .sum::<f64>();
    let what = "area behind one that is half open";
    bench
        .near(what, "heights²", behind, 19.3, 2.)
        .gap("the law makes little difference between a solid fence and a half open one");
}
