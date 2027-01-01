//! Waves that run along a channel, up a beach and around an island. All of them are
//! the law of the water alone, on the cells of a [`Flume`].
use super::water::{G, Swings};
use crate::{Bench, Rig, flume::Flume, pace::tick};
use oxel_ground::{
    CELL,
    systems::{Ladder, Time},
};
use oxel_hydro::flow::{Alone, Flow, Place, SIDE, Water};
use std::f64::consts::{PI, TAU};

mod band;
mod rough;
mod valley;
mod vortex;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "water/flood-down-a-valley",
        "The same flood down a rock valley, fine throughout and with wider cells beyond 100 m",
        valley::flood,
    ).slow(),
    Rig::new(
        "wake/rough-bed",
        "Shallow mixing layers over a rough bed, JFM doi:10.1017/jfm.2026.12237, fig. 4",
        rough::rough,
    ),
    Rig::new(
        "wake/free-vortex",
        "Wave-induced shallow-water monopolar vortex, JFM doi:10.1017/jfm.2020.980, fig. 13a",
        vortex::vortex,
    ).slow(),
    Rig::new(
        "water/lone-wave",
        "Scott Russell 1837 in Keulegan 1948, J. Res. NBS 40, 487, table 2; speed from Daily and Stephan 1952, Proc. 3rd Conf. Coastal Eng., fig. 13",
        lone_wave,
    ),
    Rig::new(
        "water/run-up",
        "Synolakis 1987, J. Fluid Mech. 185, 523, data file of NOAA benchmark problem 4",
        run_up,
    ),
    Rig::new(
        "water/island",
        "Briggs, Synolakis, Harkins and Green 1995, Pure Appl. Geophys. 144, 569, case C, file run2c of NOAA benchmark problem 6",
        island,
    ),
    Rig::new(
        "water/bore",
        "Gualtieri and Chanson 2011, 34th IAHR Congress, table 1",
        bore,
    ),
    Rig::new(
        "water/far-waves",
        "Airy: speed of low waves; Lamb 1932, Hydrodynamics, arts. 348 and 351: what they lose with and without a film on the water",
        far_waves,
    )
    .slow(),
];

/// One wave of `high` metres runs along Z over water `deep` metres deep, with its
/// crest at `at`. Returns its level over the still water and its speed at `z`.
fn hump(high: f64, deep: f64, at: f64, z: f64) -> [f64; 2] {
    let level = high
        / ((0.75 * high / deep).sqrt() / deep * (z - at))
            .cosh()
            .powi(2);
    [level, (G * (deep + high)).sqrt() * level / (deep + level)]
}

/// A single wave runs up and down a wooden channel, 6 m long and 30 cm wide.
fn lone_wave(bench: &mut Bench) {
    const LONG: f64 = 6.096;
    // Depth, height over depth at the start, passages of the channel, height
    // over depth then. The table has the mean of 55 runs, which scatter by 10 %.
    for (deep, start, passes, end) in [(0.179, 0.131, 17, 0.087), (0.0269, 0.42, 3, 0.087)] {
        let high = start * deep;
        let cell = if deep > 0.1 { 0.025 } else { 0.01 };
        let mut flume = Flume::new(cell, [cell, LONG], |[_, z]| {
            [0., deep + hump(high, deep, 0.5 * LONG, z)[0]]
        });
        for (i, c) in flume.columns.iter_mut().enumerate() {
            c.water.vz = hump(high, deep, 0.5 * LONG, (i as f64 + 0.5) * cell)[1];
        }
        let last = (f64::from(passes) + 0.5) * LONG / (G * deep).sqrt();
        let seen = Swings::watch(&mut flume, [0., 0.5 * LONG], deep, last, 0.01);
        let crests = seen.crests();
        let cm = 100. * deep;
        bench
            .near(
                &format!("height left after {passes} passages, {cm:.1} cm deep"),
                "1",
                crests.get(passes as usize).map_or(0., |c| c[1] / deep),
                end,
                0.1 * end,
            )
            .gap("dispersion is off, so the wave steepens into a bore and fades");
        // Theory was up to 2.5 % above what they timed, in 6 to 12 cm of water.
        if deep > 0.06 {
            let measured = (1. + 0.5 * (start + crests[1][1] / deep)).sqrt();
            bench
                .near(
                    "speed over that of a low long wave",
                    "1",
                    seen.hertz(1) * LONG / (G * deep).sqrt(),
                    measured,
                    0.025 * measured,
                )
                .gap("dispersion is off, so the crest runs ahead and makes a front");
        }
        bench.curve(&format!("{cm:.1} cm"), ["time s", "height m"], seen.0);
    }
}

/// How high a single wave runs up a beach of 1 in 19.85.
fn run_up(bench: &mut Bench) {
    const DEEP: f64 = 0.3;
    const SLOPE: f64 = 1. / 19.85;
    // A tenth of the depth, as the cells of the game are in 1.4 m of water. Cells
    // a third as large add 10 % to the run-up.
    let cell = 0.1 * DEEP;
    // Height of the wave and of the run-up, both over the depth, and the scatter
    // of neighbours in the file. A wave higher than 0.045 breaks on this beach.
    for (high, up, spread) in [
        (0.019, 0.076, 0.004),
        (0.047, 0.195, 0.02),
        (0.28, 0.513, 0.05),
    ] {
        // The beach begins at 0 and the wave where one twentieth of it stands there.
        let half = 20_f64.sqrt().acosh() * DEEP / (0.75_f64 * high).sqrt();
        let long = 3. * half + (1. + 1.5 * up) * DEEP / SLOPE;
        let place = |z: f64| z - 3. * half;
        let mut flume = Flume::new(cell, [cell, long], |[_, z]| {
            let level = DEEP + hump(high * DEEP, DEEP, -half, place(z))[0];
            [place(z).max(0.) * SLOPE, level]
        });
        for (i, c) in flume.columns.iter_mut().enumerate() {
            let z = place((i as f64 + 0.5) * cell);
            if z < 0. {
                c.water.vz = hump(high * DEEP, DEEP, -half, z)[1];
            }
        }
        let mut top = 0_f64;
        let last = 1.5 * (half + 2. * DEEP / SLOPE) / (G * DEEP).sqrt();
        for _ in 0..(last / 0.05) as i32 {
            flume.run(0.05);
            // The eye sees a film of a millimetre as wet.
            let wet = flume.columns.iter().rfind(|c| c.water.depth > 1e-3);
            top = top.max(wet.expect("the sea before the slope is wet").water.bed / DEEP - 1.);
        }
        bench
            .near(&format!("run-up of a wave of {high}"), "1", top, up, spread)
            .gap("wide cells and drag on the thin tongue eat part of the climb");
    }
}

/// A single wave runs around a cone of 7.2 m in a basin. Its lee side gets wet
/// almost as high as its flanks, because both halves of the wave meet there.
fn island(bench: &mut Bench) {
    const DEEP: f64 = 0.32;
    const CELL: f64 = 0.1;
    let (high, start) = (0.181 * DEEP, -5.5);
    // Half of the basin, with the cone at `[0, 8]`.
    let mut basin = Flume::new(CELL, [6., 14.], |[x, z]| {
        let cone = (0.25 * (3.6 - x.hypot(z - 8.))).clamp(0., 0.625);
        [cone, DEEP + hump(high, DEEP, start, z - 8.)[0]]
    });
    for i in 0..basin.columns.len() {
        let z = ((i / basin.size[0]) as f64 + 0.5) * CELL - 8.;
        basin.columns[i].water.vz = hump(high, DEEP, start, z)[1];
    }
    // Highest wet place within ten degrees of the front, the side and the lee.
    let mut tops = [0_f64; 3];
    for _ in 0..80 {
        basin.run(0.1);
        for (i, c) in basin.columns.iter().enumerate() {
            let [x, z] = [i % basin.size[0], i / basin.size[0]].map(|k| (k as f64 + 0.5) * CELL);
            let angle = x.atan2(8. - z).to_degrees();
            if c.water.depth > 1e-3 && x.hypot(z - 8.) < 3.6 {
                for (top, at) in tops.iter_mut().zip([0., 90., 180.]) {
                    if (angle - at).abs() < 10. {
                        *top = top.max(c.head() - DEEP);
                    }
                }
            }
        }
    }
    // Mean of two runs. NOAA accepts a model that comes within 10 % of a wave that
    // breaks. The table has 10.4 and 10.1 cm for the two flanks.
    for (name, got, up) in [
        ("front", tops[0], 17.49),
        ("side", tops[1], 10.25),
        ("lee", tops[2], 11.13),
    ] {
        let read = bench.near(
            &format!("run-up at the {name}"),
            "cm",
            100. * got,
            up,
            0.1 * up,
        );
        if name != "side" {
            read.gap("cells of 10 cm are too wide for a cone of 1 in 4");
        }
    }
}

/// A gate shuts and the river in front of it backs up. The step runs upstream.
fn bore(bench: &mut Bench) {
    const LONG: f64 = 6.;
    // Depth before and behind the step and its speed over the ground, in a flume
    // half a metre wide with 60 l/s. The first one is a train of smooth waves,
    // the second breaks at its first crest and the third is a roller.
    for (before, behind, speed) in [
        (0.1427, 0.171, 0.519),
        (0.1396, 0.231, 0.875),
        (0.1369, 0.238, 0.911),
    ] {
        let flow = 0.06 / 0.5 / before;
        // Some water still passes below the gate. Seen by somebody who drifts with
        // it, the river runs into a wall at this speed.
        let hit = (speed + flow) * (1. - before / behind);
        let mut river = Flume::new(0.02, [0.02, LONG], |_| [0., before]);
        for c in &mut river.columns {
            c.water.vz = hit;
        }
        let half = 0.5 * (before + behind);
        let mut pass = [0.; 2];
        for i in 1..400 {
            river.run(0.01);
            for (t, z) in pass.iter_mut().zip([0.5, 1.5]) {
                if *t == 0. && river.level([0., LONG - z]) > half {
                    *t = f64::from(i) * 0.01;
                }
            }
            if pass[1] > 0. {
                break;
            }
        }
        let mm = 1e3 * (behind - before);
        // Two runs of the same gate differ by 5 % in the ratio of the depths.
        bench.near(
            &format!("height behind a step of {mm:.0} mm"),
            "mm",
            1e3 * river.level([0., LONG - 0.5]),
            1e3 * behind,
            50. * behind,
        );
        let real = speed + flow - hit;
        bench.near(
            &format!("speed of a step of {mm:.0} mm"),
            "m/s",
            1. / (pass[1] - pass[0]),
            real,
            0.05 * real,
        );
    }
}

/// Trains of low waves as a boat leaves them, on the three wider sizes of cells,
/// until real ones have run 100 m. They go round in a tank without ends.
fn far_waves(bench: &mut Bench) {
    band::drawn(bench);
    // Keep the bare physical solver as a control, before the handoff.
    const DEEP: f64 = 4.;
    const HIGH: f64 = 0.1;
    // 36 m, in which all of these waves fit.
    const CELLS: usize = 256;
    for (waves, law) in [(true, "own speeds"), (false, "one speed")] {
        for level in 1..4_u8 {
            let width = CELL * f64::from(1 << level);
            let carries = oxel_hydro::sea::swell::transfer::shortest(usize::from(level));
            // Two cells are the least that hold a wave at all.
            for length in [2., 3., 4., 6.]
                .into_iter()
                .chain(waves.then_some(carries))
                .filter(|l| *l > 2. * width)
            {
                // For the limiting wavelength, choose a whole number of
                // chunks fitting a whole number of waves on the ring.
                let count = if length == carries {
                    let n = (length / width).round() as usize;
                    (2..=n)
                        .map(|i| i * SIDE)
                        .find(|m| m.is_multiple_of(n))
                        .expect("a full wave")
                } else {
                    CELLS >> level
                };
                let k = TAU / length;
                let real = (G * k * (k * DEEP).tanh()).sqrt() / k;
                let group = 0.5 * real * (1. + 2. * k * DEEP / (2. * k * DEEP).sinh());
                // Speed that the law gives them, so that they run one way only.
                let bent = (k * DEEP).powi(2) / 3.;
                let own = if waves {
                    (1. + 0.159 * bent) / (1. + 1.159 * bent)
                } else {
                    1.
                };
                let own = (G * DEEP * own).sqrt();
                let mut flow = Flow::new(CELL, Time(0));
                flow.endless((count << level) as i128);
                flow.waves = waves;
                flow.brakes = false;
                let place = |i: usize| {
                    (
                        Place {
                            level,
                            key: [0, (i / SIDE) as i128],
                        },
                        i % SIDE * SIDE,
                    )
                };
                for i in 0..count {
                    let level = 0.5 * HIGH * (k * (i as f64 + 0.5) * width).cos();
                    let depth = DEEP + level;
                    let water = Water {
                        bed: -DEEP,
                        depth,
                        speed: [0., own * level / depth],
                        ..Water::default()
                    };
                    let (place, cell) = place(i);
                    flow.set(place, [(cell, Some(water))]);
                }
                // Height and phase of the wave that is as long as the first one was.
                let look = |flow: &Flow| {
                    let part = |i: usize| {
                        let (place, cell) = place(i);
                        let level = flow.get(place, cell).expect("it is still there").depth - DEEP;
                        let (sin, cos) = (k * (i as f64 + 0.5) * width).sin_cos();
                        [level * cos, level * sin]
                    };
                    let [c, s] = (0..count)
                        .map(part)
                        .fold([0.; 2], |a, b| [a[0] + b[0], a[1] + b[1]]);
                    [4. / count as f64 * c.hypot(s), s.atan2(c)]
                };
                let ladder = Ladder::new(tick(), Time(0));
                flow.follow(ladder);
                let [first, mut before] = look(&flow);
                let (mut turned, mut ran, mut left, mut curve) = (0., 0_usize, 1., vec![[0., 1.]]);
                let last = (100. / group / tick()) as usize;
                for i in 1..=last {
                    flow.advance(ladder.after(flow.now(), 1), &Alone);
                    let [height, phase] = look(&flow);
                    // What is lower than a hundredth is what the wave leaves behind, and runs its own way.
                    if left > 0.01 && ran == i - 1 {
                        turned += (phase - before + PI).rem_euclid(TAU) - PI;
                        ran += 1;
                    }
                    (before, left) = (phase, height / first);
                    if i * 10 / last > (i - 1) * 10 / last {
                        curve.push([i as f64 * tick() * group, left]);
                    }
                }
                let name = format!("flow alone, {length} m long, cells of {width:.2} m, {law}");
                let signal = bench.within(
                    &format!("height left after 100 m, {name}"),
                    "1",
                    left,
                    0.7..=1.01,
                );
                if length < carries {
                    signal.gap("flow alone loses short waves");
                }
                bench.curve(&name, ["way m", "height left"], curve);
                // For a lost wave, this measures speed only until
                // the amplitude first falls below one percent.
                let speed = bench.near(
                    &format!("speed over the real one, {name}"),
                    "1",
                    turned / k / (ran as f64 * tick()) / real,
                    1.,
                    0.05,
                );
                // Fine cells hold a wave of several cells well enough.
                if length < carries
                    && !matches!((waves, level, length), (true, 1, 6.) | (true, 3, 3.))
                {
                    speed.gap(if waves {
                        "too few cells to a wave for its own speed"
                    } else {
                        "waves run at one speed whatever their length, for dispersion is off"
                    });
                }
            }
        }
    }
}
