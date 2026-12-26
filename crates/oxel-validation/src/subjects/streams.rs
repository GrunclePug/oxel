//! Water that runs steadily, carries sand or sinks into the ground. Far from both ends
//! a channel is one column, so most of these are the law of a column alone.
use super::water::G;
use crate::{Bench, Rig, flume::Flume, scaled, tick, ticks};
use oxel_hydro as water;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "water/rivers",
        "Barnes 1967, USGS Water-Supply Paper 1849, reach properties of seven rivers",
        rivers,
    ),
    Rig::new(
        "water/sheet-on-grains",
        "Charbeneau, Jeong and Barrett 2008, CTR 0-4875-1, table B1, without rain",
        sheet_on_grains,
    ),
    Rig::new(
        "water/sand-flume",
        "Gilbert 1914, USGS Prof. Paper 86, table 4 (A), sand of 0.3 mm",
        sand_flume,
    ),
    Rig::new(
        "water/puddle-sinks-in",
        "Rawls, Brakensiek and Miller 1983, J. Hydraul. Eng. 109, 62, table 2, in the law of Green and Ampt",
        puddle_sinks_in,
    ),
    Rig::new(
        "water/sand-settles",
        "Ferguson and Church 2004, J. Sediment. Res. 74, 933, table 2, copied by Sylvester",
        sand_settles,
    ),
    Rig::new(
        "water/brink",
        "Nakagawa 1969, Bull. Disaster Prev. Res. Inst. Kyoto Univ. 18, no. 149",
        brink,
    ),
    Rig::new(
        "water/dam-break-bend",
        "Soares-Frazao and Zech 2002, J. Hydraul. Eng. 128, 956, as told by Biscarini et al. 2010, Hydrol. Earth Syst. Sci. 14, 705, sec. 3.3",
        dam_break_bend,
    ),
    Rig::new(
        "water/dirt-settles",
        "Winterwerp 1998, J. Hydraul. Res. 36, 309; van Rijn 2007; Soulsby et al. 2013, Cont. Shelf Res. 61-62, 1 (flocculated freshwater silt and clay)",
        dirt_settles,
    ),
];

/// Speed at which a sheet of water runs down an even slope, once drag holds its
/// weight, and what it carries by then. Far from both ends a flume is one column.
fn run_down(mut c: water::Column, slope: f64, radius: f64, minutes: i32) -> water::Column {
    // Side walls share the weight of the water with the bed.
    let pull = G * slope * radius / c.water.depth;
    for _ in 0..ticks(60. * f64::from(minutes)) {
        c.water.vz += pull * tick();
        water::advance_column(&mut c, water::Forcing::default(), tick());
    }
    c
}

/// Water over fine sand in a laboratory flume: how fast it runs at a depth and a
/// slope, and how much sand it takes along.
fn sand_flume(bench: &mut Bench) {
    const TWICE: &str = "oxel-hydro/column.rs uses 0.25 mm sand with 5 % fines instead of Gilbert 0.30 mm and suspended-only van Rijn";
    // Width in m, discharge in m³/s, bed slope in %, depth in m, sand in g/s.
    // Depths by gauge and by profile differ by up to 15 %. A flow grows with
    // depth to the power 1.5, so that is 22 % of it. What came out was within
    // 20 % of the sand fed in, and it grows with the flow.
    for (wide, flow, slope, deep, load, why) in [
        (0.201, 0.00263, 1.22, 0.0198, 24., None),
        (0.201, 0.01543, 0.55, 0.0829, 58., None),
        (0.305, 0.02078, 0.44, 0.0805, 51., Some(TWICE)),
        (0.402, 0.00515, 0.63, 0.0277, 12., None),
        (
            0.402,
            0.01028,
            0.27,
            0.0582,
            8.9,
            Some("dunes() in oxel-hydro/column.rs activates below 0.47 m/s and lowers sand pickup"),
        ),
        (0.402, 0.02078, 0.48, 0.0625, 84., Some(TWICE)),
    ] {
        let mut c = water::Column {
            soil: [0., 0.3, 0., 0.],
            ..water::Column::default()
        };
        c.water.depth = deep;
        c.pore_water = c.pore_capacity();
        let c = run_down(c, slope / 100., wide * deep / (wide + 2. * deep), 10);
        let name = format!("{:.0} mm deep on {slope} %", 1e3 * deep);
        let measured = flow / wide;
        bench.near(
            &format!("flow, {name}"),
            "m²/s",
            c.water.vz * deep,
            measured,
            0.22 * measured,
        );
        let sand: f64 = c.water.cargo[4 + 3..4 + 6].iter().sum();
        let carried = sand * water::BULK_KG_M3[1] * c.water.vz;
        let measured = load / 1e3 / wide;
        bench
            .near(
                &format!("sand carried, {name}"),
                "kg/m/s",
                carried,
                measured,
                0.42 * measured,
            )
            .gap = why;
    }
}

/// Water 5 cm deep stands on soil that was half full before. Dry soil also sucks
/// the water in, and in loam that does most of the work. The amount is
/// computed from measured soils and was not measured itself.
fn puddle_sinks_in(bench: &mut Bench) {
    // Free pore space, suction in m and conductivity in m/s, all the mean of
    // hundreds of soils. Single soils of a class differ by a factor of ten, so
    // a factor of two around the mean is a narrow goal.
    for (name, kind, space, suction, k) in [
        ("sand", 1, 0.417, 0.0495, 11.78),
        ("loam", 2, 0.434, 0.0889, 0.34),
    ] {
        let k = k / 360_000.;
        let mut soil = [0.; 4];
        soil[kind] = 0.5;
        let mut c = water::Column {
            soil,
            damp: 0.5,
            ..water::Column::default()
        };
        c.water.depth = 0.05;
        let minutes = 10;
        for _ in 0..ticks(60. * f64::from(minutes)) {
            water::advance_column(&mut c, water::Forcing::default(), tick());
        }
        // Green and Ampt with the pond on top.
        let (time, pull) = (f64::from(minutes) * 60., 0.5 * space * (suction + 0.05));
        let mut sunk = k * time;
        for _ in 0..200 {
            sunk = k * time + pull * (1. + sunk / pull).ln();
        }
        let sunk = sunk.min(0.05);
        bench
            .within(
                &format!("sunk into {name} after {minutes} minutes"),
                "mm",
                1e3 * (0.05 - c.water.depth),
                500. * sunk..=2e3 * sunk,
            )
            .must();
    }
}

/// How fast a river in flood runs, for its depth and its slope.
fn rivers(bench: &mut Bench) {
    // Mean speed, slope and hydraulic radius over two to five sections. Barnes gives no
    // spread. His own roughness and the one that follows from the means of the
    // sections differ by up to 10 %, and by 16 % between the bushes, so 10 % is the goal.
    // 84 % of the stones of three beds are smaller than the last number. Of the last
    // river he gives only the largest boulder. Two are gravel as coarse as ours can be.
    // The law for stones misses single rivers by this much, and we know no bushes.
    let stones = |size: f64| water::Column {
        bare_rough: water::STONE_ROUGH * size,
        ..water::Column::default()
    };
    let soil = |soil| water::Column {
        soil,
        ..water::Column::default()
    };
    let gravel = soil([1., 0., 0., 0.]);
    const STONES: &str = "one law for all stones, too slow by up to 27 % here";
    for (name, speed, slope, radius, bed, why) in [
        (
            "sand, gravel and boulders",
            2.61,
            0.00125,
            3.80,
            stones(0.325),
            Some(STONES),
        ),
        ("coarse gravel", 2.66, 0.0034, 1.65, gravel, Some(STONES)),
        (
            "gravel, boulders and rock",
            2.69,
            0.00079,
            5.98,
            gravel,
            None,
        ),
        (
            "boulders of 16 cm",
            2.81,
            0.00236,
            3.20,
            stones(0.32),
            Some(STONES),
        ),
        (
            "boulders of 14 cm",
            2.78,
            0.00358,
            2.62,
            stones(0.285),
            None,
        ),
        (
            "sand and silt between bushes",
            1.16,
            0.00124,
            2.12,
            soil([0., 0.5, 0.5, 0.]),
            Some("the ground knows no bushes, so they brake nothing"),
        ),
        (
            "rock and boulders",
            2.34,
            0.00495,
            1.67,
            stones(0.46),
            Some(STONES),
        ),
    ] {
        let mut c = bed;
        c.water.depth = radius;
        c.pore_water = c.pore_capacity();
        let c = run_down(c, slope, radius, 10);
        bench
            .near(
                &format!("speed over {name}"),
                "m/s",
                c.water.vz,
                speed,
                0.1 * speed,
            )
            .gap = why;
    }
}

/// Water a few millimetres deep runs down a board with grains glued to it, as rain
/// runs off a road.
fn sheet_on_grains(bench: &mut Bench) {
    const SPREAD: &str = "the law of drag meets 384 such sheets only to 18 %";
    // Width that 84 % of the grains stay below, read from the figure of the sieves, the
    // flow in m²/s, and the depths of all runs within 15 % of that flow, on 2 %.
    for (size, flow, low, high, why) in [
        (1.67, 0.0005, 3.5, 4.3, None),
        (1.67, 0.001, 3.9, 5.8, None),
        (1.67, 0.002, 5.7, 7.6, Some(SPREAD)),
        (4.05, 0.001, 8.5, 10.1, Some(SPREAD)),
        (4.05, 0.003, 11.4, 13.2, None),
    ] {
        let mut c = water::Column {
            bare_rough: water::STONE_ROUGH * size / 1e3,
            ..water::Column::default()
        };
        c.water.depth = 5e-3;
        for _ in 0..ticks(60.) {
            c.water.vz += G * 0.02 * tick();
            water::advance_column(&mut c, water::Forcing::default(), tick());
            // The same flow all the time, as deep as its speed leaves it.
            c.water.depth += 0.1 * (flow / c.water.vz - c.water.depth).clamp(-1e-3, 1e-3);
        }
        bench
            .within(
                &format!("depth of {:.1} l/s/m over grains of {size} mm", 1e3 * flow),
                "mm",
                1e3 * c.water.depth,
                low..=high,
            )
            .gap = why;
    }
}

/// How fast sand sinks. The law in the engine was made for these numbers.
fn sand_settles(bench: &mut Bench) {
    for (mm, speed) in [
        (0.096, 0.0075),
        (0.273, 0.0388),
        (1.09, 0.141),
        (4.36, 0.307),
    ] {
        // The law of its authors comes within 16 % of all their twelve sands.
        bench
            .near(
                &format!("speed of grains of {mm} mm"),
                "m/s",
                water::fall_speed(mm / 1e3, 1.002e-6),
                speed,
                0.16 * speed,
            )
            .fitted();
    }
}

/// Water runs over the end of a flume and falls. It is thinner there than where it
/// is critical, because it already begins to fall.
fn brink(bench: &mut Bench) {
    const CELL: f64 = 0.02;
    const LONG: f64 = 3.;
    // 2 and 7.5 l/s in a flume of 25 cm.
    for flow in [0.008, 0.03] {
        let mut flume = Flume::new(CELL, [CELL, LONG + 0.2], |[_, z]| {
            if z < LONG {
                [-0.001 * z, 0.06]
            } else {
                [-0.5, -0.5]
            }
        });
        let ends = [LONG - CELL / 2., LONG].map(|z| flume.index([0., z]));
        let mut time = 0.;
        while time < 30. {
            let dt = flume.step(0.05);
            time += dt;
            // It wells up at the head without a push along the flume.
            let w = &mut flume.columns[0].water;
            let before = w.depth;
            w.depth += flow * dt / CELL;
            w.vz *= before / w.depth;
            for c in &mut flume.columns[ends[1]..] {
                c.water.depth = 0.;
            }
        }
        let critical = (flow * flow / G).cbrt();
        // The same for all five flows. Others found 0.715 to 0.724 on a level bed.
        bench
            .within(
                &format!(
                    "depth at the edge over critical depth, {:.0} mm",
                    1e3 * critical
                ),
                "1",
                flume.columns[ends[0]].water.depth / critical,
                0.70..=0.73,
            )
            .gap("pressure is that of resting water, so nothing thins it before it falls");
    }
}

/// Water breaks out of a tank into a dry channel, half a metre wide, that turns
/// by 90 degrees after 4 m.
fn dam_break_bend(bench: &mut Bench) {
    // Six cells across the channel.
    const CELL: f64 = 0.0825;
    const WIDE: f64 = 6. * CELL;
    const TANK: f64 = 2.44;
    const TURN: f64 = TANK + 3.9;
    const SIDE: f64 = 12. * CELL;
    const END: f64 = SIDE + WIDE + 2.9;
    let shape = |[x, z]: [f64; 2]| {
        let first = (SIDE..SIDE + WIDE).contains(&x) && z < TURN + WIDE;
        let second = x >= SIDE && z >= TURN;
        if z < TANK && x < 2.39 {
            // The floor of the tank lies 33 cm lower.
            [-0.33, 0.2]
        } else if first || second {
            [0., 0.]
        } else {
            [1., 0.]
        }
    };
    let mut flume = Flume::new(CELL, [END + 2. * CELL, TURN + WIDE], shape);
    let (mut turn, mut end, mut back) = (f64::NAN, f64::NAN, f64::NAN);
    let mut curve = vec![];
    for i in 1..=ticks(20.) {
        flume.run(tick());
        let time = f64::from(i) * tick();
        // It runs out freely.
        for k in 0..flume.columns.len() {
            if (k % flume.size[0]) as f64 * CELL >= END {
                flume.columns[k].water.depth = 0.;
            }
        }
        let depth = |x: f64, z: f64| flume.at([x, z]).water.depth;
        let middle = SIDE + 0.5 * WIDE;
        if turn.is_nan() && depth(middle, TURN) > 5e-3 {
            turn = time;
        }
        if end.is_nan() && depth(END - CELL, TURN + 0.5 * WIDE) > 5e-3 {
            end = time;
        }
        // Water from the bend is on its way back as long as it stands higher than
        // the water half a metre further up.
        let near = [0.5, 1.].map(|z| depth(middle, TANK + z));
        if time > 4. && back.is_nan() && near[1] > 1.1 * near[0] {
            back = time;
        }
        curve.push([time, near[1]]);
    }
    // Only the text was open to us: "about 3 s", "at 5 s almost at the free end" and
    // "at 14 s nearly at the reservoir". So the spreads are what those words allow.
    bench
        .near("water comes to the bend", "s", turn, 3., 0.4)
        .gap("Flume bare_rough 3 um is smoother than the lab channel and instant gate accelerates the front");
    bench.near("water comes to the open end", "s", end, 5.2, 0.5);
    bench
        .near("the step is back at the tank", "s", back, 14., 1.)
        .gap("hydrostatic shallow water without bend-head loss delays the reflected bore");
    bench.curve("one metre from the tank", ["time s", "depth m"], curve);
}

/// A puddle of 25 cm that somebody stirred up clears again. Clay sinks as flocs there,
/// many times faster than its single grains.
fn dirt_settles(bench: &mut Bench) {
    const SINGLE: &str =
        "unflocculated 8 um clay settles at 0.06 mm/s instead of flocculated 0.3 to 2 mm/s";
    bench
        .within(
            "speed of the finest dirt",
            "mm/s",
            1e3 * water::fall_speed(water::DIAMETER[2], 1e-6),
            0.3..=2.,
        )
        .gap(SINGLE);

    let mut c = water::Column {
        soil: [0., 0., 0.3, 0.],
        ..water::Column::default()
    };
    c.water.depth = 0.25;
    c.pore_water = c.pore_capacity();
    c.suspend(2, 0.002);
    // Loose dirt in the water in m, and the area its grains hide, over a factor.
    let dirt = |c: &water::Column| c.water.cargo[4 + 6..4 + 9].iter().sum::<f64>();
    let hides = |c: &water::Column| {
        let grains = c.water.cargo[1..4].iter().zip(water::DIAMETER);
        grains.map(|(v, d)| v / d).sum::<f64>()
    };
    let before = [dirt(&c), hides(&c)];
    let step = scaled(1.);
    let mut curve = vec![[0., 1.]];
    for i in 1..=(900. / step).round() as u32 {
        water::advance_column(&mut c, water::Forcing::default(), step);
        curve.push([f64::from(i) * step, dirt(&c) / before[0]]);
    }
    // At 0.3 mm/s a floc from the top has sunk 27 cm by then, which is all of the way.
    bench
        .within(
            "dirt still in the water after 15 minutes",
            "1",
            dirt(&c) / before[0],
            0. ..=0.1,
        )
        .gap(SINGLE);
    bench
        .within(
            "turbidity left after 15 minutes",
            "1",
            hides(&c) / before[1],
            0. ..=0.3,
        )
        .gap(SINGLE);
    bench.curve("dirt in the water", ["time s", "share"], curve);
}
