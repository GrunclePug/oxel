use crate::{
    Bench, Rig,
    soil_bin::{Bed, PITCH, SoilBin, Trace},
};
use oxel_ground::{CELL, Column, Location};
use oxel_vehicle::rigid::{CORNER_WEIGHT, Carriage, GRAVITY, RADIUS, WIDTH};

const BOOKS: &str = "no measurement: what a tyre does to the ground stays at the tyre";
const OWN_HEAP: &str = "the tyre pushes off from its own heap as from a wall";

pub const RIGS: &[Rig] = &[
    Rig::new("ruts/spin-on-snow", BOOKS, |b| {
        spin(b, Bed::snow(0.4, 150.), [None; 2]);
        pit(b, Bed::snow(0.4, 150.), None, None);
    }),
    Rig::new("ruts/spin-on-settled-snow", BOOKS, |b| {
        pit(b, settled(), None, None)
    }),
    Rig::new("ruts/spin-on-sand", BOOKS, |b| {
        spin(
            b,
            sand(),
            [
                Some("the heap behind the tyre grows steep and slides off in bursts"),
                Some(OWN_HEAP),
            ],
        );
        // Beside a pickup that spins its wheels the ground past there rises by 27 to 41 mm.
        pit(
            b,
            sand(),
            Some(33.),
            Some("sand pressed out is heaped beside the tyre, not taken along behind it"),
        );
    }),
    Rig::new("ruts/spin-on-dirt", BOOKS, |b| {
        spin(b, Bed::soil([0., 0., 0.6, 0.], 0.3), [None, Some(OWN_HEAP)]);
        pit(b, Bed::soil([0., 0., 0.6, 0.], 0.3), None, None);
    }),
    Rig::new("ruts/spin-on-mud", BOOKS, |b| {
        spin(
            b,
            Bed::soil([0., 0., 0., 0.6], 0.85),
            [Some(CAVES_IN), None],
        );
    }),
    Rig::new("ruts/spin-on-gravel", BOOKS, |b| {
        spin(b, Bed::soil([0.6, 0., 0., 0.], 0.05), [None; 2]);
        pit(b, Bed::soil([0.6, 0., 0., 0.], 0.05), Some(38.), None);
    }),
    Rig::new(
        "ruts/half-a-turn-on-the-spot",
        "Sullivan and others 2011, JGR 116, as plotted by Smith and Peng 2013, J. Terramechanics 50, fig. 7, https://doi.org/10.1016/j.jterra.2013.09.001",
        half_a_turn,
    ),
    Rig::new(
        "ruts/rut-in-loose-sand",
        "Ravichandran 2024, Virginia Tech, figs. 6.4 to 6.7, https://vtechworks.lib.vt.edu/server/api/core/bitstreams/6d40e5b2-91f7-4fc3-a215-8130728905ca/content",
        rut_in_sand,
    ),
    Rig::new(
        "ruts/rut-in-dry-snow",
        "Richmond 1995, CRREL Report 95-7, appendix B, figs. B3a and B3b",
        rut_in_snow,
    ),
];

fn sand() -> Bed {
    Bed::soil([0., 0.6, 0., 0.], 0.02)
}

/// The snow beside the road in the lab, which has lain for some days.
fn settled() -> Bed {
    let Bed(column, air) = Bed::snow(0.3, 200.);
    Bed(
        Column {
            snow_bond: 0.6,
            ..column
        },
        air,
    )
}

/// Four seconds on the spot dig a pit under the tyre, and what is missing there lies
/// behind it. The ground beside the tyre stays as it was, and once the wheel has gone
/// the ground stands no steeper than its angle of `rest` in degrees, if it is dry.
/// `swells` says why the ground beside the tyre rises, where it does.
fn pit(bench: &mut Bench, bed: Bed, rest: Option<f64>, swells: Option<&'static str>) {
    let snow = bed.0.snow_depth;
    let settled = bed.0.snow_bond > 0.;
    let mut bin = SoilBin::new(bed, [-1.5..1.5, -3.5..1.5], CORNER_WEIGHT);
    // Height of each cell in m, and what lies there: ice as water, or soil laid loose, m.
    let look = |bin: &SoilBin| -> Vec<[f64; 2]> {
        let lies = |t: &Trace| {
            let s = bin.world.sample(Location::new(t.at[0], 0., t.at[1]));
            let soil: f64 = s.soil.iter().sum();
            [t.now, if snow > 0. { s.snow_swe } else { soil }]
        };
        bin.cells.iter().map(lies).collect()
    };
    // The load alone has pressed the ground down as well, and some of it aside.
    let stood = look(&bin);
    bin.drive(Carriage::slipping(CORNER_WEIGHT, 15., 1.));
    bin.run(4.);
    let change: Vec<_> = look(&bin)
        .iter()
        .zip(&stood)
        .zip(&bin.cells)
        .map(|((now, then), t)| (t.at, now[0] - then[0], now[1] - then[1]))
        .collect();
    let most = |sign: f64, pick: fn([f64; 2]) -> bool| {
        let picked = change.iter().filter(|c| pick(c.0));
        picked.map(|c| sign * c.1).fold(0., f64::max)
    };
    let volume = |sign: f64, pick: fn([f64; 2]) -> bool| {
        let picked = change.iter().filter(|c| pick(c.0));
        picked.map(|c| (sign * c.2).max(0.)).sum::<f64>() * PITCH * PITCH
    };
    let under = |at: [f64; 2]| at[0].abs() < 0.5 * WIDTH && at[1].abs() < 0.5 * RADIUS;
    bench
        .within("depth that 4 s dig", "m", most(-1., under), 0.05..=0.45)
        .assumed();
    let lost = volume(-1., |_| true);
    let deep = bin.cells.iter().filter(|t| under(t.at)).map(|t| -t.now);
    let deep = deep.fold(0., f64::max);
    if snow > 0. {
        bench
            .within("pit over the depth of the snow", "1", deep / snow, 0.0..=1.)
            .must()
            .gap =
            settled.then_some("the wheel goes 3 % deeper than the snow lay, into what is below it");
        // Some flies over the wall of the bin, so this counts all of the world.
        let more = bin.world.inventory().water_equivalent_m3();
        bench
            .within(
                "ice that came or went over what the pit lost",
                "1",
                more / lost,
                -0.02..=0.02,
            )
            .must();
    }
    let off = |at: [f64; 2]| at[0].abs() - 0.5 * WIDTH - 0.5 * PITCH > 0.25 && at[1].abs() < RADIUS;
    bench
        .within(
            "rise of the ground 25 cm beside the tyre, 4 s",
            "m",
            most(1., off),
            0.0..=0.01,
        )
        .must()
        .gap = swells;
    // A dry wall at rest that begins at the edge of the tyre may come this far out.
    let wall = rest.map_or(0., |r| (deep - 0.25 * r.to_radians().tan()).max(0.));
    bench
        .within(
            "fall of the ground 25 cm beside the tyre, 4 s",
            "m",
            most(-1., off),
            0.0..=0.01 + wall,
        )
        .must();
    // Ridges along the tyre are no heap behind it. The rest flies, or is on the tyre.
    let heap = volume(1., |[x, z]| z < -RADIUS || z < 0. && x.abs() < 0.5 * WIDTH);
    bench
        .within(
            "share of what the pit lost that lies behind the tyre, 4 s",
            "1",
            heap / lost,
            0.3..=1.,
        )
        .assumed();
    bench
        .within(
            "share that lies beside the tyre or before it, 4 s",
            "1",
            (volume(1., |_| true) - heap) / lost,
            0.0..=0.4,
        )
        .assumed();
    let Some(rest) = rest else { return };
    bin.drive(Carriage::slipping(CORNER_WEIGHT, 1., 0.));
    bin.run(1.1);
    bin.drive(Carriage::held(CORNER_WEIGHT, 0., 0.));
    bin.run(1.);
    let row = bin
        .cells
        .iter()
        .take_while(|t| t.at[1] == bin.cells[0].at[1])
        .count();
    let steps = [1, row]
        .into_iter()
        .flat_map(|k| bin.cells.iter().zip(&bin.cells[k..]));
    let steepest = steps
        .filter(|(a, b)| b.at[0] >= a.at[0] && (-1.5..0.3).contains(&a.at[1]))
        .map(|(a, b)| (b.now - a.now).abs() / PITCH)
        .fold(0., f64::max);
    bench
        .within(
            "steepest ground 2 s after the wheel left",
            "degrees",
            steepest.atan().to_degrees(),
            0.0..=rest + 2.,
        )
        .must();
}

/// The loaded wheel turns on the spot, its rim at 15 m/s. What its lugs drag
/// out from under it either flies or lies where they let go of it, which is
/// where the tyre lifts off the ground. Nothing else can rise.
///
/// `gaps` are the notes of the two readings after the first: what bubbles, and the pull.
const CAVES_IN: &str = "oxel-ground/dynamics/bank.rs slumps thrown broken-mud heaps beside the tyre by 3.9 cm, which this rig cannot distinguish from bubbling";
fn spin(bench: &mut Bench, bed: Bed, gaps: [Option<&'static str>; 2]) {
    let [bubbles, pulls] = gaps;
    let mut bin = SoilBin::new(bed, [-1.5..1.5, -3.5..1.5], CORNER_WEIGHT);
    bin.drive(Carriage::slipping(CORNER_WEIGHT, 15., 1.));
    // Hardly anything that flies has landed by then.
    bin.run(0.2);
    let [raised, _] = bin.moved(|at| at[1] < -RADIUS - 0.5 * CELL);
    let [_, hole] = bin.moved(|_| true);
    bench
        .within(
            "share of the hole that lies behind the tyre, 0.2 s",
            "1",
            raised / hole,
            0.0..=0.05,
        )
        .must();
    let [pull, _] = bin.run(3.8);
    bench.curve(
        "along the bed",
        ["m ahead of the hub", "height m"],
        bin.along(0.).map(|t| [t.at[1], t.now]),
    );
    bench.curve(
        "across the bed",
        ["m from the middle", "height m"],
        bin.cells
            .iter()
            .filter(|t| t.at[1].abs() < 0.5 * PITCH)
            .map(|t| [t.at[0], t.now]),
    );
    // Ground that rises and sinks again without a tyre on it has bubbled.
    let restless = bin
        .cells
        .iter()
        .filter(|t| t.at[0].abs() > 0.5 * WIDTH + CELL || t.at[1].abs() > RADIUS + CELL)
        .map(|t| t.restless())
        .fold(0., f64::max);
    bench
        .within(
            "rise and fall of ground off the tyre, 4 s",
            "m",
            restless,
            0.0..=0.02,
        )
        .must()
        .gap = bubbles;
    // Rubber on dry rock holds 0.9 of its load. Loose ground cannot do better.
    bench
        .within("pull over load", "1", pull / CORNER_WEIGHT, 0.0..=0.9)
        .must()
        .gap = pulls;
}

/// A rover's wheel of 0.13 m radius with 11 kg on it turns at 0.3 rad/s in
/// lunar simulant and does not travel. Ours carries the same share of the
/// ground that its own size would hold, and depths count in radii.
fn half_a_turn(bench: &mut Bench) {
    let share = 11. * GRAVITY / (1700. * GRAVITY * 0.16 * 0.26_f64.powi(2));
    let load = share * 1590. * GRAVITY * WIDTH * (2. * RADIUS).powi(2);
    let mut bin = SoilBin::new(sand(), [-1.5..1.5, -1.5..1.5], load);
    bin.drive(Carriage::held(load, 0., 0.3));
    let mut before = 0.;
    for (seconds, depth) in [(2.5, 0.032), (5.5, 0.042), (10.5, 0.0535)] {
        bin.run(seconds - before);
        before = seconds;
        bench
            .near(
                &format!("depth over radius after {seconds} s"),
                "1",
                bin.sinkage() / RADIUS,
                depth / 0.13,
                0.003 / 0.13,
            )
            .gap("what the lugs drag out slides back under the tyre");
    }
}

/// A lugged tyre of 0.785 by 0.211 m under 2 kN rolls through loose sand and
/// its rut is scanned. By Bekker's law with the exponent of our sand a wheel as
/// large as ours sinks as deep for its size under 4.1 kN.
fn rut_in_sand(bench: &mut Bench) {
    let size = 2. * RADIUS / 0.785;
    let load = 2000. * WIDTH / 0.211 * size.powf(2.1);
    // Slip, depth in m, ridges over trough, and height from its lowest place to the top of
    // a ridge in m (fig. 6.35, without toe). The last slip set no coefficient.
    let ruts = [
        (0., 0.041, 1.29, Some(0.053)),
        (0.2, 0.049, 1.2, Some(0.061)),
        (0.5, 0.048, 1.16, Some(0.068)),
        (0.6, 0.039, 0.99, None),
    ];
    const FIXED_SHARE: &str = "a fixed third of what slip digs goes aside at any slip";
    let mut ridges = vec![];
    for (slip, depth, berm, height) in ruts {
        let mut bin = SoilBin::new(sand(), [-1.1..1.1, -1.0..4.0], load);
        bin.drive(Carriage::slipping(load, 1. / (1. - slip), slip));
        bin.run(3.5);
        let middle = |at: [f64; 2]| (0.8..2.4).contains(&at[1]);
        let cells = || bin.cells.iter().filter(|t| middle(t.at));
        let deepest = -cells().map(|t| t.now).fold(0., f64::min);
        let highest = cells().map(|t| t.now).fold(0., f64::max);
        let percent = 100. * slip;
        let reading = bench.near(
            &format!("deepest place of the rut over the tyre's size, slip {percent} %"),
            "1",
            deepest / (2. * RADIUS),
            depth / 0.785,
            0.01 / 0.785,
        );
        if slip <= 0.5 {
            reading.fitted();
        } else {
            reading.gap(FIXED_SHARE);
        }
        if let Some(height) = height {
            bench.near(
                &format!("whole height of the rut over the tyre's size, slip {percent} %"),
                "1",
                (highest + deepest) / (2. * RADIUS),
                height / 0.785,
                0.01 / 0.785,
            );
        }
        let [heap, hole] = bin.moved(middle);
        ridges.push(heap);
        let reading = bench.near(
            &format!("ridges over trough by volume, slip {percent} %"),
            "1",
            heap / hole,
            berm,
            0.15,
        );
        if slip <= 0.5 {
            reading.gap("sand pushed aside only packs, real sand loosens");
        }
    }
    // 1070 of 1600 cm³. From 20 to 50 % they stayed within 5 %.
    bench
        .near(
            "ridges at 60 % slip over those at 50 %, by volume",
            "1",
            ridges[3] / ridges[2],
            0.67,
            0.1,
        )
        .gap(FIXED_SHARE);
}

/// Columns of chalk in the snow show what moves beside a rolling tyre of
/// 0.26 m: those 3 to 5 cm outside the wall of the rut are bent below, those
/// 11 to 13 cm outside stand, and the wall is upright.
fn rut_in_snow(bench: &mut Bench) {
    let bed = Bed::snow(0.19, 220.);
    let mut bin = SoilBin::new(bed, [-1.1..1.1, -1.0..4.0], CORNER_WEIGHT);
    bin.drive(Carriage::slipping(CORNER_WEIGHT, 1., 0.));
    bin.run(3.5);
    let cells = || bin.cells.iter().filter(|t| (0.8..2.4).contains(&t.at[1]));
    let edge = 0.5 * WIDTH + 0.12 * WIDTH / 0.26;
    let beside = cells()
        .filter(|t| t.at[0].abs() - 0.5 * PITCH > edge)
        .map(|t| t.now.abs())
        .fold(0., f64::max);
    bench.within(
        "change of the surface 12 cm outside the rut",
        "m",
        beside,
        0.0..=0.005,
    );
    // Lugs leave a relief in the bottom, so its depth is that of the middle.
    let mean = |values: Vec<f64>| values.iter().sum::<f64>() / values.len() as f64;
    let middle = cells().filter(|t| t.at[0].abs() < 0.25 * WIDTH);
    let bottom = mean(middle.map(|t| t.now).collect());
    let rows = cells().filter(|t| (0.0..PITCH).contains(&t.at[0])).count();
    let [_, hole] = bin.moved(|at| (0.8..2.4).contains(&at[1]));
    let width = hole / (-bottom * PITCH * rows as f64);
    bench.within(
        "mean width of the rut over that of the tyre",
        "1",
        width / WIDTH,
        0.95..=1.15,
    );
}
