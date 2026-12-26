//! What a pickup does that nobody steers, and what it leaves behind. Its two sides
//! are alike, so level ground gives it no reason to turn, and a mirrored beach
//! gives it the mirrored way.
use crate::{Bench, Rig};
use oxel_ground::{Column, Controls, Domain, Location, TyreKind};
use std::collections::BTreeMap;

const ALIKE: &str = "Symmetry: the pickup, its load and its drive are the same on both sides";

pub const RIGS: &[Rig] = &[
    Rig::new("pickup/straight-on-level-sand", ALIKE, straight).slow(),
    Rig::new("pickup/mirrored-beach", ALIKE, mirrored).slow(),
    Rig::new("pickup/a-ford-comes-to-rest", "Waves lose their height to the bed and to each other, so water that nobody stirs ends still", rests).slow(),
];

/// Steps in a second. The answer may not depend on them.
const RATES: [u32; 3] = [15, 60, 240];
const SECONDS: u32 = 6;

/// Full throttle for six seconds on sand that falls by `slope` metres for each metre
/// to the left. Where `shore` is, the sea begins 4 m from its line. Gives for every
/// second the time, the metres to the left of its line and ahead, and the degrees
/// that its nose has turned to the left.
fn drive(slope: f64, shore: bool, rate: u32) -> Vec<[f64; 4]> {
    let level = shore.then_some(-4. * slope.abs());
    let mut world = Domain::new_with_pickup(move |[x, _]: [f64; 2]| Column {
        height: -slope * x,
        soil: [0., 0.8, 0., 0.],
        moisture: 0.1,
        water_level: level,
        ..Column::default()
    });
    let floored = Controls {
        throttle: 1.,
        tyre: TyreKind::OffRoad,
        four_wheel_drive: true,
        ..Controls::default()
    };
    let from = world.pose().position.relative_to(Location::ZERO);
    let mut way = vec![];
    for tick in 1..=SECONDS * rate {
        world.step(1. / f64::from(rate), floored);
        if tick % rate == 0 {
            let pose = world.pose();
            let at = pose.position.relative_to(Location::ZERO);
            let [x, y, z, w] = pose.orientation;
            let nose = [2. * (x * z + w * y), 1. - 2. * (x * x + y * y)];
            way.push([
                f64::from(tick / rate),
                at[0] - from[0],
                at[2] - from[2],
                nose[0].atan2(nose[1]).to_degrees(),
            ]);
        }
    }
    way
}
/// Puts the way into a table: metres to the left and degrees by time.
fn plot(bench: &mut Bench, name: &str, way: &[[f64; 4]]) {
    bench.curve(
        &format!("{name}, to the left"),
        ["time s", "way m"],
        way.iter().map(|w| [w[0], w[1]]),
    );
    bench.curve(
        &format!("{name}, ahead"),
        ["time s", "way m"],
        way.iter().map(|w| [w[0], w[2]]),
    );
    bench.curve(
        &format!("{name}, heading"),
        ["time s", "left deg"],
        way.iter().map(|w| [w[0], w[3]]),
    );
}

/// As far off as a tyre is wide, on 40 to 60 m, is still straight to whoever drives.
const WIDE: f64 = 0.25;
const DRIFTS: &str = "a hair at the start grows to a metre in six seconds";

fn straight(bench: &mut Bench) {
    for rate in RATES {
        let way = drive(0., false, rate);
        let [_, left, _, turned] = way[way.len() - 1];
        bench
            .within(
                &format!("off its line after {SECONDS} s, {rate} steps a second"),
                "m",
                left,
                -WIDE..=WIDE,
            )
            .must()
            .gap(DRIFTS);
        let heading = bench
            .within(
                &format!("heading then, {rate} steps a second"),
                "deg",
                turned,
                -1. ..=1.,
            )
            .must();
        if rate < 240 {
            heading.gap(DRIFTS);
        }
        plot(bench, &format!("level, {rate}"), &way);
    }
}
fn mirrored(bench: &mut Bench) {
    for rate in RATES {
        let [left, right] = [0.045, -0.045].map(|slope| drive(slope, true, rate));
        let last = left.len() - 1;
        for (what, unit, k, most) in [("way to the side", "m", 1, WIDE), ("heading", "deg", 3, 1.)]
        {
            let name =
                format!("{what} on both beaches together after {SECONDS} s, {rate} steps a second");
            let both = bench
                .within(&name, unit, left[last][k] + right[last][k], -most..=most)
                .must();
            // Small steps mirror the way, but at no step does the heading follow.
            if k == 3 || rate == 15 {
                both.gap("oxel-vehicle/rigid/tread.rs reverses left-wheel cells by 180 degrees instead of mirroring laterally");
            }
        }
        plot(bench, &format!("beach falls to the left, {rate}"), &left);
        plot(bench, &format!("beach falls to the right, {rate}"), &right);
    }
}

/// The pickup goes round in water of 20 cm for two minutes, stops, and stays. The
/// longer it drives the slower the game became, because the water never ended.
fn rests(bench: &mut Bench) {
    const DRIVES: usize = 120;
    const STANDS: usize = 180;
    /// Seconds that count as one.
    const LONG: usize = 10;
    let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
        height: -0.2,
        soil: [0., 0.8, 0., 0.],
        moisture: 0.3,
        water_level: Some(0.),
        ..Column::default()
    });
    let round = Controls {
        throttle: 0.6,
        steer: 0.5,
        tyre: TyreKind::OffRoad,
        four_wheel_drive: true,
        ..Controls::default()
    };
    let stop = Controls {
        throttle: 0.,
        steer: 0.,
        brake: true,
        ..round
    };
    // Moving tiles and cells of water, as means of ten seconds.
    let mut means: Vec<[f64; 2]> = vec![];
    // Why they move at the end of each of these, for whoever wants them to rest.
    let mut why: BTreeMap<&str, Vec<[f64; 2]>> = BTreeMap::new();
    for part in 0..(DRIVES + STANDS) / LONG {
        let mut sum = [0.; 2];
        for _ in 0..60 * LONG {
            world.step(1. / 60., if part < DRIVES / LONG { round } else { stop });
            let d = world.diagnostics();
            sum = [
                sum[0] + d.dynamic_tiles as f64,
                sum[1] + d.water_cells as f64,
            ];
        }
        means.push(sum.map(|s| s / (60 * LONG) as f64));
        let mut now: BTreeMap<&str, f64> = why.keys().map(|&k| (k, 0.)).collect();
        world
            .unrest()
            .iter()
            .for_each(|tile| *now.entry(tile.why).or_default() += 1.);
        for (reason, tiles) in now {
            why.entry(reason)
                .or_default()
                .push([(LONG * (part + 1)) as f64, tiles]);
        }
    }
    let after = &means[DRIVES / LONG..];
    // As it stops, its own wave runs on for a while.
    let most = after
        .windows(2)
        .skip(1)
        .map(|w| w[1][0] - w[0][0])
        .fold(f64::MIN, f64::max);
    bench
        .within(
            "largest rise of the moving tiles from ten seconds to the next, after the stop",
            "tiles",
            most,
            f64::MIN..=5.,
        )
        .must();
    bench
        .within(
            "moving tiles in the last ten seconds of three minutes",
            "tiles",
            after[after.len() - 1][0],
            0. ..=50.,
        )
        .must();
    bench
        .within(
            "moving tiles in the second minute of driving over those in the first",
            "",
            means[6..12].iter().map(|m| m[0]).sum::<f64>()
                / means[..6].iter().map(|m| m[0]).sum::<f64>(),
            0. ..=1.5,
        )
        .must();
    let time = |i: usize| (LONG * (i + 1)) as f64;
    bench.curve(
        "moving tiles",
        ["time s", "tiles"],
        means.iter().enumerate().map(|(i, m)| [time(i), m[0]]),
    );
    for (reason, tiles) in why {
        bench.curve(
            &format!("moving tiles, because {reason}"),
            ["time s", "tiles"],
            tiles,
        );
    }
    bench.curve(
        "cells of water",
        ["time s", "cells"],
        means.iter().enumerate().map(|(i, m)| [time(i), m[1]]),
    );
}
