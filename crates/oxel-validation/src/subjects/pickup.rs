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
    Rig::new(
        "pickup/ford-drive-stays-bounded",
        "Waves lose their height to the bed and to each other, so driving in a ford does not wake more tiles forever",
        ford_bounded,
    )
    .slow(),
    Rig::new(
        "pickup/still-ford",
        "A stationary pickup displaces water once. Its tyres do not pump the saturated bed.",
        still_ford,
    )
    .slow(),
    Rig::new(
        "pickup/a-ford-comes-to-rest",
        "A circulating wake loses energy to the bed and to mixing. JFM 2021, doi:10.1017/jfm.2020.980, eq. 4.6.",
        rests,
    )
    .slow(),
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

struct FordTrace {
    fast: Vec<[f64; 2]>,
    energy: Vec<[f64; 2]>,
    drag: Vec<[f64; 2]>,
    after: usize,
    means: Vec<[f64; 2]>,
    why: BTreeMap<&'static str, Vec<[f64; 2]>>,
}

/// Run the pickup round in 20 cm water for `drives` seconds, then stop for `stands` seconds.
/// Returns 10-second means `[dynamic_tiles, water_cells]` and per-reason unrest curves.
fn ford_run(drives: usize, stands: usize) -> FordTrace {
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
    let mut means: Vec<[f64; 2]> = vec![];
    let mut why: BTreeMap<&'static str, Vec<[f64; 2]>> = BTreeMap::new();
    let mut fast = Vec::new();
    let mut energy = Vec::new();
    let mut drag = Vec::new();
    for part in 0..(drives + stands) / LONG {
        let mut sum = [0.; 2];
        for _ in 0..60 * LONG {
            world.step(1. / 60., if part < drives / LONG { round } else { stop });
            let d = world.diagnostics();
            sum = [
                sum[0] + d.dynamic_tiles as f64,
                sum[1] + d.water_cells as f64,
            ];
        }
        let time = LONG * (part + 1);
        if stands > 0 && time >= drives {
            energy.push([time as f64, world.current_energy(0.)]);
            // At brake application, before the braking impulse.
            // This compares only the kinetic part of the wake.
            if time == drives {
                for dt in (0..=stands).step_by(LONG) {
                    drag.push([(time + dt) as f64, world.current_energy(dt as f64)]);
                }
            }
        }
        means.push(sum.map(|s| s / (60 * LONG) as f64));
        let mut now: BTreeMap<&'static str, f64> = why.keys().map(|&k| (k, 0.)).collect();
        let moving = world.unrest();
        fast.push([
            time as f64,
            moving.iter().filter(|t| t.speed > 0.10).count() as f64,
        ]);
        moving
            .iter()
            .for_each(|tile| *now.entry(tile.why).or_default() += 1.);
        for (reason, tiles) in now {
            why.entry(reason)
                .or_default()
                .push([(LONG * (part + 1)) as f64, tiles]);
        }
    }
    FordTrace {
        fast,
        energy,
        drag,
        after: world.unrest().len(),
        means,
        why,
    }
}

fn ford_curves(bench: &mut Bench, trace: FordTrace) {
    let time = |i: usize| (10 * (i + 1)) as f64;
    bench.curve(
        "moving tiles",
        ["time s", "tiles"],
        trace.means.iter().enumerate().map(|(i, m)| [time(i), m[0]]),
    );
    bench.curve(
        "tiles above 10 cm per second",
        ["time s", "tiles"],
        trace.fast,
    );
    for (reason, tiles) in trace.why {
        bench.curve(
            &format!("moving tiles, because {reason}"),
            ["time s", "tiles"],
            tiles,
        );
    }
    bench.curve(
        "cells of water",
        ["time s", "cells"],
        trace.means.iter().enumerate().map(|(i, m)| [time(i), m[1]]),
    );
}

/// The pickup goes round in water of 20 cm for 40 s; after the startup ramp, the woken area
/// must not grow unchecked.
fn ford_bounded(bench: &mut Bench) {
    let trace = ford_run(40, 0);
    bench
        .within(
            "moving tiles in the fourth 10 s of driving over the third",
            "",
            trace.means[3][0] / trace.means[2][0],
            0. ..=1.5,
        )
        .must();
    ford_curves(bench, trace);
}

/// Control for the crossing. The initial displacement launches a wave too.
fn still_ford(bench: &mut Bench) {
    let trace = ford_run(0, 60);
    bench
        .near(
            "tiles still awake after 60 s",
            "tiles",
            trace.after as f64,
            0.,
            0.,
        )
        .must();
    bench
        .near(
            "water cells per tick in the last 10 s",
            "cells",
            trace.means[5][1],
            0.,
            0.,
        )
        .must();
    ford_curves(bench, trace);
}

/// The pickup goes round in water of 20 cm for 20 s, stops, and rests for three minutes.
fn rests(bench: &mut Bench) {
    let trace = ford_run(20, 180);
    let after = &trace.means[2..8];
    // The outgoing wave reaches more, wider tiles before it dies.
    // Count work in cells, and compare with the last ten seconds of driving.
    let rise = after
        .windows(2)
        .map(|w| w[1][1] - w[0][1])
        .fold(f64::MIN, f64::max);
    bench
        .within(
            "largest rise in water cells per tick after the stop",
            "cells",
            rise,
            f64::MIN..=0.,
        )
        .must();
    let last = after.last().expect("a minute of rest");
    for (i, unit) in ["tiles", "cells"].into_iter().enumerate() {
        bench
            .within(
                &format!("{unit} per tick 50 to 60 s after braking"),
                unit,
                last[i],
                0. ..=trace.means[1][i],
            )
            .assumed();
    }
    // JOIN 16 measured 18,142 cells/tick here. Keep the same ten-second
    // window and also measure the tail, when the surface has stopped.
    bench
        .within(
            "water cells per tick after one minute",
            "cells",
            last[1],
            0. ..=18_142. / 3.,
        )
        .assumed();
    bench
        .near(
            "water cells per tick after three minutes",
            "cells",
            trace.means[19][1],
            0.,
            0.,
        )
        .assumed();
    // The outward ring can grow in area without growing in energy.
    // An isolated free vortex loses peak speed as 1/(1/U0 + Cf t/h).
    // Use this as a drag-only comparison, not a measured lifetime of
    // a pickup wake. Mixing and radiation remove even more energy here.
    let energy = trace.energy[6][1];
    let drag = trace.drag[6][1];
    bench
        .within(
            "wake energy after 60 s, compared with bed drag alone",
            "J",
            energy,
            0. ..=drag,
        )
        .assumed();
    bench.curve(
        "kinetic energy",
        ["time s", "J"],
        trace.energy.iter().copied(),
    );
    bench.curve(
        "bed drag alone",
        ["time s", "J"],
        trace.drag.iter().copied(),
    );
    ford_curves(bench, trace);
}
