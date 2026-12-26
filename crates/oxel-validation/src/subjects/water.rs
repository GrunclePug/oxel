//! Water in basins and channels.
//!
//! A rig on the whole engine is a closed box of [`basin`] with cells of 14 cm.
//! An experiment on a bench is enlarged for it until its water is a few cells
//! deep, and all speeds grow with the root of the scale (Froude). Weight and
//! inertia scale that way. Surface tension and viscosity do not, and each rig says
//! where that matters. A [`Flume`] is the law of the water alone, on cells as
//! small as the experiment needs.
use crate::{Bench, Rig, flume::Flume, tick, ticks, wheel::Wheel};
use oxel_ground::{Brush, CELL, Column, Domain, Geology, Location, Tool, TyreKind};
use oxel_hydro::{Sheet, Spray as Parcel};
use oxel_systems::ground::Immersion;
use oxel_vehicle::rigid;

const ONE_SPEED: &str = "waves run at one speed whatever their length, for dispersion is off";

pub const RIGS: &[Rig] = &[
    Rig::new(
        "water/column-collapse",
        "Martin and Moyce 1952, Phil. Trans. R. Soc. A 244, 312, table 1, section of 2.25 in, means of 6 to 7 runs",
        column_collapse,
    ),
    Rig::new(
        "water/dam-break-front",
        "Janosi, Jan, Szabo and Tel 2004, Exp. Fluids 37, 219, fig. 3, data in SPHERIC test 5, veloc.txt",
        dam_break_front,
    ),
    Rig::new(
        "water/dam-break-profile",
        "Janosi, Jan, Szabo and Tel 2004, Exp. Fluids 37, 219, digitised by Crespo, SPHERIC test 5",
        dam_break_profile,
    ),
    Rig::new(
        "water/dam-break-box",
        "Kleefsman, Fekken, Veldman, Iwanowski and Buchner 2005, J. Comput. Phys. 206, 363, data of MARIN in SPHERIC test 2",
        dam_break_box,
    ),
    Rig::new(
        "water/dam-break-sill",
        "Soares-Frazao 2007, J. Hydraul. Res. 45 suppl., digitised by Ersing, Goldberg and Winters 2025",
        dam_break_sill,
    ),
    Rig::new(
        "water/rest-in-a-tank",
        "Stephens, Leonard and Perry 1962, NASA TN D-1367, table I",
        rest_in_a_tank,
    ),
    Rig::new(
        "water/rest-in-a-dish",
        "Agresta, Cavalagli, Biscarini and Ubertini 2021, Appl. Sci. 11, 605, table 1 and fig. 11, flat bottom",
        rest_in_a_dish,
    ),
    Rig::new(
        "water/rest-of-a-pond",
        "No measurement: water that nobody can see moving must cost nothing",
        rest_of_a_pond,
    ),
    Rig::new(
        "water/nosewheel-spray",
        "Slatter and Maltby 1968, ARC R&M 3604, sec. 3.2 and fig. 25a and 26, drag of one wheel from their p. 31 and 36",
        nosewheel_spray,
    ),
    Rig::new(
        "water/nosewheel-trough",
        "Daugherty and Stubbs 1987, NASA TP-2718, p. 3 to 4",
        nosewheel_trough,
    ),
    Rig::new(
        "water/swing-over-a-rough-bed",
        "Soulsby and Clarke 2005, HR Wallingford TR 137, eq. 6 to 8",
        swing_over_a_rough_bed,
    ),
    Rig::new(
        "water/spring-in-a-long-pool",
        "No measurement: water stands level, however slowly it comes",
        spring_in_a_long_pool,
    ),
    Rig::new(
        "water/splash-from-afar",
        "Linear long waves from a round heap (Lamb 1932, Hydrodynamics, art. 195)",
        splash_from_afar,
    ),
    Rig::new(
        "water/planing",
        "Günter 1992, Period. Polytech. Transp. Eng. 20, 181; Stocker, Dotson and Ivey 1974, TTI 147-3F; Leland 1972, NASA TN D-6964; Löwer 2023, KIT; Ivey 1984, TTI; Gallaway et al. 1979, FHWA-RD-79-31",
        planing,
    ),
    Rig::new(
        "water/still-over-a-step",
        "Bermudez and Vazquez 1994, Comput. Fluids 23, 1049; Audusse et al. 2004, SIAM J. Sci. Comput. 25, 2050 (lake at rest)",
        still_over_a_step,
    ),
    Rig::new(
        "water/thrown-sheet-breakup",
        "Kooij, Sijs, Denn, Villermaux and Bonn 2018, Phys. Rev. X 8, 031019, fig. 5; Slatter and Maltby 1968, ARC R&M 3604",
        thrown_sheet_breakup,
    ),
];

pub(super) const G: f64 = 9.81;

/// A closed box between two corners, with bed and water level in metres at `[x, z]`.
/// The bed is rock. The water starts to flow with the first tick.
fn basin(
    corners: [[f64; 2]; 2],
    shape: impl Fn([f64; 2]) -> [f64; 2] + Send + Sync + 'static,
) -> Domain {
    let ground = move |at: [f64; 2]| {
        let [height, level] = shape(at);
        Column {
            height,
            hardness: 1.,
            joints: 0.,
            water_level: (level > height).then_some(level),
            ..Column::default()
        }
    };
    Domain::new_box(ground, corners)
}

/// A channel along Z, two cells wide.
fn channel(from: f64, to: f64, shape: impl Fn(f64) -> [f64; 2] + Send + Sync + 'static) -> Domain {
    basin([[-CELL, from], [CELL, to]], move |[_, z]| shape(z))
}

/// The middle of the cell at `[x, z]`, where a sample is that cell alone.
fn middle(x: f64, z: f64) -> Location {
    let [x, z] = [x, z].map(|v| ((v / CELL).floor() + 0.5) * CELL);
    Location::new(x, 0., z)
}

/// Depth of free water in the cell at `[x, z]`.
fn depth(world: &Domain, x: f64, z: f64) -> f64 {
    world.sample(middle(x, z)).liquid
}

/// How far a wave has come along the middle of a channel, between cells. It
/// is where the water last stands `over` metres above the still depth there.
fn front(world: &Domain, still: f64, over: f64, from: f64, to: f64) -> f64 {
    let rise = |i: i32| depth(world, 0., from + f64::from(i) * CELL) - still - over;
    let last = (0..((to - from) / CELL) as i32)
        .rev()
        .find(|&i| rise(i) > 0.);
    let Some(i) = last else { return from };
    let (high, low) = (rise(i), rise(i + 1));
    middle(0., from + f64::from(i) * CELL).relative_to(Location::ZERO)[2]
        + CELL * high / (high - low)
}

/// The dams below are this much larger than the real one, so that the reservoir is
/// six cells long. Twice as large gives the same.
const SCALE: f64 = 6. * CELL / 0.38;
const DEEP: f64 = 0.15 * SCALE;

/// Water 15 cm deep behind a gate, 38 cm long, runs into a flume of 3.3 m with
/// `ratio` of that depth in it.
fn dam(ratio: f64) -> Domain {
    channel(-0.38 * SCALE, 3.3 * SCALE, move |z| {
        [0., if z < 0. { DEEP } else { ratio * DEEP }]
    })
}

/// Mean speed of the front over the first 3 m of the flume, in units of the
/// wave speed of the reservoir.
fn dam_break_front(bench: &mut Bench) {
    // Depth in the flume over depth behind the gate, speed, spread. The spreads of
    // the first three are the error bars of the figure, read to 0.01. The rest
    // have none, and scatter by 0.03 around a constant.
    let run = 3. * SCALE;
    for (ratio, speed, spread) in [
        (0., 1.271, 0.115),
        (0.04, 1.097, 0.06),
        (0.0768, 1.034, 0.06),
        (0.1471, 1., 0.05),
        (0.3013, 0.958, 0.05),
        (0.5108, 1.005, 0.05),
    ] {
        let mut world = dam(ratio);
        let (mut time, mut curve) = (0., vec![]);
        let mut at = 0.;
        while at < run && time < 30. {
            world.step_empty(tick(), Location::new(0., 0., at));
            time += tick();
            at = front(&world, ratio * DEEP, 0.03 * DEEP, 0., run + 1.);
            curve.push([time, at]);
        }
        bench.near(
            &format!("front speed over wave speed, depth ratio {ratio}"),
            "1",
            run / time / (G * DEEP).sqrt(),
            speed,
            spread,
        );
        bench.curve(&format!("{ratio}"), ["time s", "front m"], curve);
    }
}

/// Surface behind the front at seven or eight moments, against photographs. Where the
/// real wave curls over, its upper side counts.
fn dam_break_profile(bench: &mut Bench) {
    let rows = oxel_validation_scenes::table(oxel_validation_scenes::IN_A_FLUME);
    for (still, last) in [(0.018, 0.531), (0.038, 0.593)] {
        let mut world = dam(still / 0.15);
        let (mut time, mut square, mut count) = (0., 0., 0.);
        let [mut real, mut ours] = [vec![], vec![]];
        for shot in rows.iter().filter(|r| r[0] == 1e3 * still) {
            let due = shot[1] * SCALE.sqrt();
            while time < due - 1e-9 {
                let dt = tick().min(due - time);
                world.step_empty(dt, Location::ZERO);
                time += dt;
            }
            let got = world.sample(Location::new(0., 0., shot[2] * SCALE)).liquid / SCALE;
            square += (got - shot[3]).powi(2);
            count += 1.;
            if shot[1] == last {
                real.push([shot[2], shot[3]]);
                ours.push([shot[2], got]);
            }
        }
        // Behind the gate frame and ahead of the curling crest the surface is flat.
        let level = |rows: &[[f64; 2]]| {
            let flat = rows.iter().filter(|r| (0.1..0.45).contains(&r[0]));
            flat.clone().map(|r| r[1]).sum::<f64>() / flat.count() as f64
        };
        let edge = |rows: &[[f64; 2]]| {
            let half = 0.5 * (level(rows) + still);
            rows.iter().rfind(|r| r[1] > half).map_or(0., |r| r[0])
        };
        let mm = 1e3 * still;
        // The photographs are read to about 1 mm. Their beds lie up to 4 mm off.
        // Deep water in the flume breaks later, and its crests still stand high.
        let deep = still > 0.02;
        let stands = bench.near(
            &format!("level behind the front, {mm} mm in the flume"),
            "mm",
            1e3 * level(&ours),
            1e3 * level(&real),
            5.,
        );
        if deep {
            stands.gap("pressure is that of resting water, so crests do not stand up");
        }
        // One row of points is 2 cm. The gate took 0.1 s to open, and that
        // holds the real front back by a few centimetres. Ours comes as far at any
        // length of the ticks, in deep water a centimetre too far.
        let read = bench.near(
            &format!("front after {last} s, {mm} mm in the flume"),
            "m",
            edge(&ours),
            edge(&real),
            0.05,
        );
        if deep {
            read.gap("instant gate opening and hydrostatic shallow-water pressure push the front a centimetre ahead");
        }
        bench
            .within(
                &format!("error of the surface, {mm} mm in the flume"),
                "mm",
                1e3 * f64::sqrt(square / count),
                0. ..=5.,
            )
            .gap("one depth for each place has no curling crest");
        bench.curve(
            &format!("measured {mm}"),
            ["beyond gate m", "surface m"],
            real,
        );
        bench.curve(&format!("ours {mm}"), ["beyond gate m", "surface m"], ours);
    }
}

/// A block of water as high as it is long loses its wall and falls over.
fn column_collapse(bench: &mut Bench) {
    const SIDE: f64 = 0.05715;
    let mut flume = Flume::new(SIDE / 40., [SIDE / 40., 8. * SIDE], |[_, z]| {
        [0., if z < SIDE { SIDE } else { 0. }]
    });
    // The front in sides of the block, against time in units of √(side / g). They
    // set their clocks so that all runs agree at 1.44, and so do we.
    let rows = [
        (1.44, 0.80),
        (2.11, 1.29),
        (3., 1.93),
        (4.56, 3.04),
        (6., 3.90),
    ];
    let unit = (SIDE / G).sqrt();
    let (mut time, mut start, mut k, mut curve) = (0., 0., 0, vec![]);
    while k < rows.len() {
        flume.run(0.01 * unit);
        time += 0.01;
        // One millimetre of water shows on a film.
        let wet = flume.columns.iter().rposition(|c| c.water.depth > 1e-3);
        let front = (wet.expect("the block of water is still wet") + 1) as f64 / 40.;
        if front >= rows[k].0 {
            if k == 0 {
                start = time - rows[0].1;
            } else {
                // Runs differ by 0.03 to 0.05 up to five sides, and they give no
                // more than one run beyond eight.
                let read = bench.near(
                    &format!("time to {} sides", rows[k].0),
                    "1",
                    time - start,
                    rows[k].1,
                    0.05,
                );
                if rows[k].0 > 5. {
                    read.gap("drag holds the thin front back too much");
                }
            }
            curve.push([time - start, front]);
            k += 1;
        }
    }
    bench.curve("ours", ["time", "front"], curve);
    bench.curve("measured", ["time", "front"], rows.map(|(z, t)| [t, z]));
}

/// Water 55 cm deep breaks out of a tank and meets a box of 16 cm, at its real
/// size. The box is one cell deep and three wide.
fn dam_break_box(bench: &mut Bench) {
    let wall = |cells: i32| f64::from(cells) * CELL;
    let mut tank = basin(
        [[wall(-3), wall(-9)], [wall(4), wall(14)]],
        move |[x, z]| {
            let on = (wall(-1)..wall(2)).contains(&x) && (wall(9)..wall(10)).contains(&z);
            [if on { 0.161 } else { 0. }, if z < 0. { 0.55 } else { 0. }]
        },
    );
    // The drawing and the arrival times name the gauges in opposite order. Here
    // the first is the first to get wet, half a metre beyond the gate. The third is
    // between the box and the far wall, and the last in the reservoir.
    let gauges = [0.504, 1., 1.496, -0.646];
    let see = |tank: &Domain| gauges.map(|z| tank.sample(Location::new(0.5 * CELL, 0., z)).liquid);
    let rows = oxel_validation_scenes::table(oxel_validation_scenes::ON_A_BOX);
    let mut ours = vec![see(&tank)];
    let mut wet = [f64::NAN; 4];
    for i in 1..=ticks(7.) {
        let time = f64::from(i) * tick();
        tank.step_empty(tick(), Location::ZERO);
        let now = see(&tank);
        for (wet, now) in wet.iter_mut().zip(now) {
            if wet.is_nan() && now > 0.02 {
                *wet = time;
            }
        }
        ours.push(now);
    }
    let at = |r: &Vec<f64>| ours.get((r[0] / tick()).round() as usize).copied();
    let ours: Vec<_> = rows.iter().map_while(at).collect();
    // One run, and no spread is given. The goals are ours: a thirtieth of a second, and
    // a tenth of the water behind the gate. A weight lifted the gate "almost at once", so times
    // count from the first gauge.
    bench.near(
        "water runs half a metre from gauge 1 to 2",
        "s",
        wet[1] - wet[0],
        0.150,
        2. / 60.,
    );
    bench
        .near(
            "water comes behind the box, after gauge 1",
            "s",
            wet[2] - wet[0],
            0.702,
            2. / 60.,
        )
        .gap("no water can leave the bed, so none jumps over the box");
    for (i, name) in [
        "in front",
        "before the box",
        "behind the box",
        "in the reservoir",
    ]
    .into_iter()
    .enumerate()
    {
        let square: f64 = ours
            .iter()
            .zip(&rows)
            .map(|(o, r)| (o[i] - r[i + 1]).powi(2))
            .sum();
        bench.within(
            &format!("error of the depth {name}"),
            "mm",
            1e3 * (square / ours.len() as f64).sqrt(),
            0. ..=55.,
        );
        bench.curve(
            &format!("ours {name}"),
            ["time s", "depth m"],
            ours.iter().zip(&rows).map(|(o, r)| [r[0], o[i]]),
        );
        bench.curve(
            &format!("measured {name}"),
            ["time s", "depth m"],
            rows.iter().map(|r| [r[0], r[i + 1]]),
        );
    }
    let top = |rows: &mut dyn Iterator<Item = f64>| rows.fold(0_f64, f64::max);
    bench.near(
        "highest water behind the box",
        "m",
        top(&mut ours.iter().map(|o| o[2])),
        top(&mut rows.iter().map(|r| r[3])),
        0.055,
    );
}

/// Water 75 cm deep breaks out of 15.5 m of flume, climbs a sill of 40 cm and falls
/// into the pool behind it, at its real size. Behind the pool is a wall.
fn dam_break_sill(bench: &mut Bench) {
    let mut flume = channel(-15.5, 22.5, |z| {
        let bed = 0.4 * (1. - (z - 13.).abs() / 3.).max(0.);
        let level = match z {
            z if z < 0. => 0.75,
            z if z > 13. => 0.15,
            _ => 0.,
        };
        [bed, level]
    });
    let rows =
        oxel_validation_scenes::table(include_str!("../../data/water/soares-frazao-2007.csv"));
    let gauges = [4., 10., 13., 20.];
    let mut ours = vec![];
    for _ in 0..ticks(40.) {
        ours.push(gauges.map(|z| depth(&flume, 0., z)));
        flume.step_empty(tick(), Location::ZERO);
    }
    for (i, gauge) in gauges.into_iter().enumerate() {
        let real: Vec<_> = rows
            .iter()
            .filter(|r| r[0] == gauge)
            .map(|r| [r[1], r[2]])
            .collect();
        let got = |time: f64| ours[((time / tick()) as usize).min(ours.len() - 1)][i];
        let square: f64 = real.iter().map(|r| (got(r[0]) - r[1]).powi(2)).sum();
        // Others read these curves off a figure, to about 1 cm and 0.2 s, and the
        // goal of 4 cm is ours. The wave that the sill throws back runs 1.2 s
        // ahead of the real one, on cells of 5 cm as well.
        let why = match gauge {
            13. => None,
            20. => Some(
                "bare_rough 3 um (Manning 0.0098 vs Soares-Frazao 0.0125) and instant gate send water over the sill early",
            ),
            _ => Some(
                "bare_rough 3 um (Manning 0.0098 vs Soares-Frazao 0.0125) sends the reflected wave back early",
            ),
        };
        bench
            .within(
                &format!("error of the depth {gauge} m beyond the gate"),
                "mm",
                1e3 * (square / real.len() as f64).sqrt(),
                0. ..=40.,
            )
            .gap = why;
        bench.curve(
            &format!("ours {gauge}"),
            ["time s", "depth m"],
            ours.iter()
                .enumerate()
                .step_by(ticks(0.1) as usize)
                .map(|(k, o)| [k as f64 * tick(), o[i]]),
        );
        bench.curve(&format!("measured {gauge}"), ["time s", "depth m"], real);
    }
}

/// Height over the still water against time, at one end of a basin.
pub(super) struct Swings(pub Vec<[f64; 2]>);

impl Swings {
    /// Watches a flume at `at` for `last` seconds, `step` apart.
    pub fn watch(tank: &mut Flume, at: [f64; 2], still: f64, last: f64, step: f64) -> Self {
        let mut curve = vec![[0., tank.level(at) - still]];
        while curve.last().expect("the curve starts with a point")[0] < last {
            tank.run(step);
            curve.push([curve.len() as f64 * step, tank.level(at) - still]);
        }
        Self(curve)
    }
    /// The top of each swing with its time, the start included. A ripple is not a
    /// swing: that has a fifth of the height of the last one, and the level falls
    /// by half in between.
    pub fn crests(&self) -> Vec<[f64; 2]> {
        let mut tops = vec![self.0[0]];
        let mut low = self.0[0][1];
        for &[time, level] in &self.0[1..] {
            low = low.min(level);
            let top = tops.last_mut().expect("the start is a crest");
            if level > (0.2 * top[1]).max(1e-6) && low < 0.5 * level.min(top[1]) {
                tops.push([time, level]);
                low = level;
            } else if level > top[1] && tops.len() > 1 {
                *tops.last_mut().expect("the start is a crest") = [time, level];
                low = level;
            }
        }
        tops
    }
    /// Loss of height in one swing, as a natural logarithm, over the first `swings`.
    pub fn loss(&self, swings: usize) -> f64 {
        let c = self.crests();
        let n = swings.min(c.len() - 1);
        (c[0][1] / c[n][1]).ln() / n as f64
    }
    /// Swings in a second, over the first `swings`.
    pub fn hertz(&self, swings: usize) -> f64 {
        let c = self.crests();
        let n = swings.min(c.len() - 1);
        n as f64 / (c[n][0] - c[0][0])
    }
}

/// The first root of J₁'(x). A round tank is this many radii over the wavenumber of its
/// slowest swing (Lamb 1932, Hydrodynamics, art. 191).
const SLOSH: f64 = 1.8411837813406593;

/// J₁(x)/x, the Bessel function of the first kind, by its series in x². Exact to the
/// last digits up to 2, and smooth at zero.
fn j1_over_x(x: f64) -> f64 {
    let square = 0.25 * x * x;
    let (mut sum, mut term) = (0., 0.5);
    for k in 0..=10 {
        sum += term;
        term *= -square / f64::from((k + 1) * (k + 2));
    }
    sum
}

/// Water rocks from side to side in a smooth tank, 91 cm across and 1.5 m deep. It
/// starts an inch high at the wall in the shape of its slowest swing alone.
fn rest_in_a_tank(bench: &mut Bench) {
    const RADIUS: f64 = 0.4572;
    const DEEP: f64 = 1.524;
    const HIGH: f64 = 0.0254;
    let mut tank = Flume::new(RADIUS / 16., [2. * RADIUS; 2], |[x, z]| {
        let [x, z] = [x - RADIUS, z - RADIUS];
        let r = x.hypot(z);
        if r < RADIUS {
            let shape = j1_over_x(SLOSH * r / RADIUS) / j1_over_x(SLOSH);
            [0., DEEP + HIGH * shape * z / RADIUS]
        } else {
            [3., 0.]
        }
    });
    let rest = Swings::watch(&mut tank, [RADIUS, 2. * RADIUS - 0.01], DEEP, 4., 0.005);
    // Table I, 36 in tank: 0.0050 with the drain shut and 0.0038 to 0.0042
    // while it emptied slowly. The text allows 20 % for what clings to the wall.
    bench
        .within(
            "loss of height in a swing",
            "1",
            rest.loss(8),
            0.0038..=0.006,
        )
        .gap("waves steepen for want of dispersion in shallow-water flow");
    // Waves in deep water: ω² = g k tanh(k h) with k R = 1.841.
    let k = SLOSH / RADIUS;
    let hertz = (G * k * (k * DEEP).tanh()).sqrt() / std::f64::consts::TAU;
    bench
        .near(
            "swings in a second",
            "1/s",
            rest.hertz(8),
            hertz,
            0.02 * hertz,
        )
        .must()
        .gap(ONE_SPEED);
    bench.curve("height at the wall", ["time s", "height m"], rest.0);
}

/// Water a few centimetres deep rocks in a dish 40 cm long. That is the size of a
/// pothole.
fn rest_in_a_dish(bench: &mut Bench) {
    // Depth, damping ratio and frequency. The ratios are read off fig. 11 to
    // 0.0001. No spread is given. A tank of 50 cm scattered by 23 % (Bäuerlein and
    // Avila 2021, J. Fluid Mech. 925, A22: 0.065 ± 0.015 per second).
    for (deep, ratio, hertz, why) in [
        (
            0.04,
            0.0073,
            0.76,
            Some("wave drag is that of a turbulent bed, in this dish it is viscous"),
        ),
        (0.08, 0.0035, 1.04, None),
        (
            0.12,
            0.0028,
            1.19,
            Some("dispersion is off, so a swing steepens into a bore and fades"),
        ),
    ] {
        const LONG: f64 = 0.4;
        let mut dish = Flume::new(0.01, [0.01, LONG], |[_, z]| {
            [
                0.,
                deep * (1. + 0.1 * (std::f64::consts::PI * z / LONG).cos()),
            ]
        });
        let rest = Swings::watch(&mut dish, [0., 0.], deep, 12., 0.01);
        let cm = 100. * deep;
        // A swing loses 2 pi times the damping ratio.
        bench
            .near(
                &format!("loss of height in a swing, {cm} cm deep"),
                "1",
                rest.loss(5),
                std::f64::consts::TAU * ratio,
                std::f64::consts::TAU * ratio * 0.23,
            )
            .gap = why;
        bench
            .near(
                &format!("swings in a second, {cm} cm deep"),
                "1/s",
                rest.hertz(5),
                hertz,
                0.03,
            )
            .gap(ONE_SPEED);
        bench.curve(&format!("{cm} cm"), ["time s", "height m"], rest.0);
    }
}

/// Short waves lower than this cannot be seen, and nobody feels long ones lower
/// than the second. The engine lets water rest at the same heights.
const UNSEEN: f64 = 5e-4;
const UNFELT: f64 = 2e-3;

/// The dish of [`rest_in_a_dish`] ten times as large, on the cells of the game,
/// and a square pond with a bucket of water in its middle. The pond must stay awake
/// for as long as its waves can be felt, and then cost nothing.
fn rest_of_a_pond(bench: &mut Bench) {
    const LONG: f64 = 28. * CELL;
    const DEEP: f64 = 0.4;
    let mut pool = channel(0., LONG, |z| {
        [
            0.,
            DEEP * (1. + 0.1 * (std::f64::consts::PI * z / LONG).cos()),
        ]
    });
    let mut curve = vec![[0., depth(&pool, 0., 0.) - DEEP]];
    for i in 1..=ticks(14.) {
        pool.step_empty(tick(), Location::ZERO);
        curve.push([f64::from(i) * tick(), depth(&pool, 0., 0.) - DEEP]);
    }
    let rest = Swings(curve);
    // Friction at the walls loses less in a larger basin: 0.046 for the dish of
    // 4 cm, and it falls with size to the power 3/4 (Stephens et al. 1962, eq. 9).
    bench
        .within("loss of height in a swing", "1", rest.loss(3), 0. ..=0.046)
        .must()
        .gap("the third crest overshoots by 5 % where its front has steepened");
    bench.curve("pool", ["time s", "height m"], rest.0);

    const HALF: f64 = 10. * CELL;
    let mut pond = basin([[-HALF; 2], [HALF; 2]], |_| [0., DEEP]);
    let bucket = Brush {
        tool: Tool::PourWater,
        radius: 0.5,
        strength: 1.,
        ..Brush::default()
    };
    let (mut time, mut seen, mut busy, mut left, mut curve) = (0., 0., 0., 0., vec![]);
    // Four seconds of work without a wave are enough to know.
    while time - seen < 4. && time - busy < 4. {
        if time < 0.1 {
            pond.brush(Location::ZERO, bucket, tick());
        }
        pond.step_empty(tick(), Location::ZERO);
        time += tick();
        if pond.diagnostics().substeps > 0 {
            busy = time;
        }
        let rows = (-10..10).flat_map(|x| (-10..10).map(move |z| (x, z)));
        let (low, high) = rows
            .map(|(x, z)| depth(&pond, f64::from(x) * CELL, f64::from(z) * CELL))
            .fold((f64::MAX, 0_f64), |(a, b), h| (a.min(h), b.max(h)));
        left = high - low;
        if left > 2. * UNSEEN {
            seen = time;
        }
        curve.push([time, left]);
    }
    // A tile stays awake for two seconds after its last wave.
    bench
        .within(
            "work after the last wave of 0.5 mm",
            "s",
            busy - seen,
            -4.1..=3.,
        )
        .must();
    bench
        .within(
            "crest over trough of the water at rest",
            "mm",
            1e3 * left,
            0. ..=2e3 * UNFELT,
        )
        .must();
    bench.curve("pond, crest over trough", ["time s", "height m"], curve);
}

/// One smooth tyre that rolls straight ahead through standing water.
struct Tyre {
    radius: f64,
    width: f64,
    speed: f64,
    deep: f64,
    /// Share of the load that the water carries, and the drag of that in N.
    wedge: [f64; 2],
}

/// What a tyre throws, launch by launch.
struct Spray {
    /// Volume in m³, velocity over the ground in m/s with X outward and Z ahead.
    parcels: Vec<(f64, [f64; 3])>,
    metres: f64,
    /// Highest point any of it reaches.
    top: f64,
    /// Drag over the dynamic pressure on the wetted front.
    drag: f64,
}

impl Tyre {
    /// Rolls on from `z` for a tick. Returns the momentum it loses to the water, N s.
    fn wade(&self, world: &mut Domain, z: f64) -> f64 {
        let &Self {
            radius,
            width,
            speed,
            wedge: [afloat, slide],
            ..
        } = self;
        let place = Location::new(0., 0., z);
        let mut push = 0.;
        world.step_with(tick(), place, |ground, origin, dt| {
            let at = place.relative_to(origin);
            let dt = dt / 4.;
            for k in 0..4 {
                let j = ground.immerse(Immersion {
                    wheel: Some(0),
                    position: [at[0], radius, at[2] + speed * dt * (f64::from(k) + 0.5)],
                    velocity: [0., 0., speed],
                    axle: [1., 0., 0.],
                    forward: [0., 0., 1.],
                    up: [0., 1., 0.],
                    omega: speed / radius,
                    radius,
                    width,
                    beneath: afloat,
                    slide,
                    dt,
                    ..Immersion::default()
                });
                push -= j.impulse[2];
            }
        });
        push
    }
    fn roll(&self) -> Spray {
        let &Self {
            width, speed, deep, ..
        } = self;
        let (metres, before) = (0.35 * speed, 3.);
        let mut world = basin([[-1.7, -1.], [1.7, before + metres + 1.]], move |_| {
            [0., deep]
        });
        let mut spray = Spray {
            parcels: vec![],
            metres,
            top: 0.,
            drag: 0.,
        };
        let mut seen = std::collections::HashSet::new();
        let (mut z, mut push) = (0., 0.);
        for i in 0..ticks(5.) {
            let rolling = z < before + metres;
            let counts = rolling && z >= before;
            if rolling {
                let lost = self.wade(&mut world, z);
                push += if counts { lost } else { 0. };
            } else {
                world.step_empty(tick(), Location::new(0., 0., z));
            }
            for q in world.particles().iter().filter(|q| q.water && !q.haze) {
                if seen.insert(q.id) && counts {
                    let volume = 4. / 3. * std::f64::consts::PI * f64::from(q.radius).powi(3);
                    let [x, y, z] = q.velocity;
                    spray.parcels.push((volume, [x.abs(), y, z]));
                }
                spray.top = spray.top.max(q.position.local[1]);
            }
            if rolling {
                z += speed * tick();
            } else if i % ticks(0.5) == 0 && world.particles().is_empty() {
                break;
            }
        }
        spray.drag = push / (metres / speed) / (0.5 * 1000. * speed * speed * width * deep);
        spray
    }
}

impl Spray {
    /// Volume thrown over the volume that stood in the way of the tyre.
    fn share(&self, tyre: &Tyre) -> f64 {
        self.parcels.iter().map(|p| p.0).sum::<f64>() / (self.metres * tyre.width * tyre.deep)
    }
    /// Angle in degrees below which `share` of the water leaves.
    fn angle(&self, share: f64, of: impl Fn([f64; 3]) -> f64) -> f64 {
        let mut all: Vec<_> = self.parcels.iter().map(|p| (of(p.1), p.0)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = share * all.iter().map(|a| a.1).sum::<f64>();
        let mut sum = 0.;
        let at = all.iter().find(|a| {
            sum += a.1;
            sum >= half
        });
        at.map_or(f64::NAN, |a| a.0.to_degrees())
    }
}

/// Upward as seen from the front, and forward as seen from above.
fn from_the_front([out, up, _]: [f64; 3]) -> f64 {
    up.atan2(out)
}
fn from_above([out, _, ahead]: [f64; 3]) -> f64 {
    ahead.atan2(out)
}

/// The nose wheel of a Canberra bomber runs through ponds of 1 to 2 inches.
/// Tyre sizes are in table 1 there.
fn nosewheel_spray(bench: &mut Bench) {
    // Speed squared 0.5 and 1.0 times 10^4 ft²/s². Heights read to 1 ft off the
    // figures for three aircraft, from the lowest to the highest point there.
    for (speed, top) in [(21.5, 2.7..=3.7), (30.5, 5.2..=7.3)] {
        let tyre = Tyre {
            radius: 0.33,
            width: 0.165,
            speed,
            deep: 0.0254,
            wedge: [0.; 2],
        };
        let s = tyre.roll();
        let height = bench.within(
            &format!("height of the spray at {speed} m/s"),
            "m",
            s.top,
            top,
        );
        if speed > 30. {
            height.gap(
                "at 30 m/s the spray of an aircraft wheel rises 4.5 m, measured are 5.2 and more",
            );
        }
        // Constant for one wheel up to the speed at which it floats up, 38 m/s here.
        bench
            .within(
                &format!("drag coefficient at {speed} m/s"),
                "1",
                s.drag,
                0.7..=0.75,
            )
            .fitted();
        // Bands at 40 to 50 degrees from the front hold most of the water.
        bench.within(
            &format!("half of the water rises steeper, {speed} m/s"),
            "deg",
            s.angle(0.5, from_the_front),
            40. ..=50.,
        );
        // The upper edge of the curtain, seen from the side. Points between 12
        // and 27 degrees, with means of 19 to 20 for three aircraft.
        bench
            .within(
                &format!("edge of the curtain from the side, {speed} m/s"),
                "deg",
                s.angle(0.95, |v| v[1].atan2(speed)),
                17. ..=22.,
            )
            .fitted();
    }
}

/// The nose wheel of a light aircraft in a trough with half an inch of water.
/// Sellers list a 6.00-6 tyre as 16.8 to 17.5 inches high and 5.9 to 6.3 wide.
fn nosewheel_trough(bench: &mut Bench) {
    let tyre = Tyre {
        radius: 0.218,
        width: 0.155,
        speed: 12.2,
        deep: 0.0127,
        wedge: [0.; 2],
    };
    let s = tyre.roll();
    // Filmed: 43 degrees up and 11 ahead over the ground, without a spread, and
    // much the same for all speeds, loads and depths. Seen from a helicopter
    // the water of three aircraft had "practically no longitudinal motion"
    // (Slatter and Maltby 1968).
    bench
        .near(
            "half of the water rises steeper, from the front",
            "deg",
            s.angle(0.5, from_the_front),
            43.,
            5.,
        )
        .fitted();
    bench.within(
        "half of the water leaves further ahead, from above",
        "deg",
        s.angle(0.5, from_above),
        0. ..=16.,
    );
    // "Perhaps 5 to 10 times", an estimate from film: the wake of the tyre
    // throws up water beside its track as well. The speed of the foot is chosen
    // so that the work of the drag pays for it.
    bench
        .within(
            "water thrown over water in the way",
            "1",
            s.share(&tyre),
            5. ..=10.,
        )
        .fitted();
}

/// A slow swing of 15 cm of water in a tank of 18 m over gravel. It starts 12 mm
/// high at the wall.
fn swing_over_a_rough_bed(bench: &mut Bench) {
    const LONG: f64 = 128. * CELL;
    const DEEP: f64 = 0.15;
    const HIGH: f64 = 12e-3;
    /// Nobody feels less, and the engine lets it rest.
    const FELT: f64 = 2e-3;
    let wave = std::f64::consts::PI / LONG;
    let turn = wave * (G * DEEP).sqrt();
    let period = std::f64::consts::TAU / turn;
    let rough = oxel_hydro::Column {
        soil: [0.1, 0., 0., 0.],
        ..Default::default()
    }
    .roughness();
    // The bed takes ½ρ f U² cos|cos| from a swing of speed U. So its height
    // falls by the mean power over the energy, with U along the tank as sin(kz).
    let fall = |high: f64| {
        let power = |i: i32| {
            let share = (std::f64::consts::PI * (f64::from(i) + 0.5) / 32.).sin();
            let top = share * high * (G / DEEP).sqrt();
            let f = 1.39 * (top / turn / rough).powf(-0.52);
            4. / (3. * std::f64::consts::PI) * 0.5 * f * top.powi(3) / 32.
        };
        (0..32).map(power).sum::<f64>() / (0.5 * G * high)
    };
    let (mut left, mut time, mut after) = (HIGH, 0., 0.);
    while left > FELT {
        left -= fall(left) * 0.1;
        time += 0.1;
        if time < period {
            after = left;
        }
    }
    let ground = move |[_, z]: [f64; 2]| Column {
        soil: [0.1, 0., 0., 0.],
        moisture: 1.,
        water_level: Some(DEEP + HIGH * (wave * z).cos()),
        ..Column::default()
    };
    let mut tank = Domain::new_box(ground, [[0., 0.], [16. * CELL, LONG]]);
    let (mut busy, mut curve) = (0., vec![[0., depth(&tank, 1., 0.) - DEEP]]);
    for i in 1..=ticks(1.1 * time) {
        let now = f64::from(i) * tick();
        tank.step_empty(tick(), Location::ZERO);
        curve.push([now, depth(&tank, 1., 0.) - DEEP]);
        if tank.diagnostics().substeps > 0 {
            busy = now;
        }
    }
    let rest = Swings(curve);
    bench.near(
        "height after one swing",
        "mm",
        1e3 * rest.crests()[1][1],
        1e3 * after,
        0.15 * 1e3 * after,
    );
    // It has to end, and no later than the bed ends it. The solver loses some of
    // the height by itself.
    bench
        .within("time at which nothing runs", "s", busy, 0. ..=time)
        .must();
    let left = rest.0.last().expect("the curve starts with a point")[1].abs();
    bench
        .within(
            "height that stays at the wall",
            "mm",
            1e3 * left,
            0. ..=1e3 * FELT,
        )
        .must();
    bench.curve("height at the wall", ["time s", "height m"], rest.0);
}

/// A spring fills one end of a pool of 36 m so slowly that no wave of it shows. A
/// rule that lets water sleep must not pile it up there.
fn spring_in_a_long_pool(bench: &mut Bench) {
    const LONG: f64 = 256. * CELL;
    const DEEP: f64 = 0.08;
    let mut pool = channel(0., LONG, |_| [0., DEEP]);
    let spring = Brush {
        tool: Tool::PourWater,
        radius: 0.2,
        strength: 0.002,
        ..Brush::default()
    };
    let ends = [0.5 * CELL, LONG - 0.5 * CELL];
    let mut curves = [vec![], vec![]];
    let mut apart = 0_f64;
    for i in 0..ticks(600.) {
        pool.brush(Location::new(0., 0., 0.5), spring, tick());
        pool.step_empty(tick(), Location::ZERO);
        if i % ticks(1.) == 0 {
            let levels = ends.map(|z| 1e3 * (depth(&pool, 0., z) - DEEP));
            for (curve, level) in curves.iter_mut().zip(levels) {
                curve.push([f64::from(i) * tick(), level]);
            }
            apart = apart.max((levels[0] - levels[1]).abs());
        }
    }
    // It flows at 7 mm/s, and needs no height for that.
    bench
        .within("one end over the other, at most", "mm", apart, 0. ..=1.)
        .gap("water below 2 mm of wave rests, so the pool fills in steps");
    let [near, far] = curves;
    bench.curve("near end", ["time s", "rise mm"], near);
    bench.curve("far end", ["time s", "rise mm"], far);
}

/// Open ground of rock under water whose level depends on the square of the
/// distance from the origin.
struct Heap<F>(F);
impl<F: Fn(f64) -> f64 + Send + Sync> Geology for Heap<F> {
    fn column(&self, cell: [i128; 2]) -> Column {
        let [x, z] = cell.map(|c| (c as f64 + 0.5) * CELL);
        Column {
            hardness: 1.,
            joints: 0.,
            water_level: Some((self.0)(x * x + z * z)),
            ..Column::default()
        }
    }
    fn still_water(&self, _: [i128; 2]) -> bool {
        false
    }
}

/// A round heap of water sinks into a calm pool. Its wave reaches a place 30 m
/// away through tiles that rested until then.
fn splash_from_afar(bench: &mut Bench) {
    const DEEP: f64 = 0.3;
    const FAR: f64 = 30.;
    let speed = (G * DEEP).sqrt();
    for (wide, heap) in [(3., 0.06), (9., 0.05)] {
        let theory = |time: f64| {
            // Each wavenumber k of the heap swings by itself. The mean of the cosine
            // over all directions is the Bessel function J₀(kr).
            let dk = 0.03 / wide;
            let one = |k: f64| {
                let round = (0..128)
                    .map(|i| std::f64::consts::PI * (f64::from(i) + 0.5) / 128.)
                    .map(|way| (k * FAR * way.sin()).cos() / 128.)
                    .sum::<f64>();
                let share = 0.5 * heap * wide * wide * (-0.25 * (k * wide).powi(2)).exp();
                share * (k * speed * time).cos() * round * k * dk
            };
            (0..200)
                .map(|i| one(dk * (f64::from(i) + 0.5)))
                .sum::<f64>()
        };
        let level = move |r2: f64| DEEP + heap * (-r2 / (wide * wide)).exp();
        let mut world = Domain::new_empty(Heap(level));
        let (mut real, mut ours) = (vec![], vec![]);
        for i in 1..=ticks(1.3 * FAR / speed) {
            let time = f64::from(i) * tick();
            world.step_empty(tick(), Location::ZERO);
            ours.push([time, depth(&world, 0., FAR) - DEEP]);
            if i % ticks(0.1) == 0 {
                real.push([time, theory(time)]);
            }
        }
        let crest = |curve: &[[f64; 2]]| {
            *curve
                .iter()
                .max_by(|a, b| a[1].total_cmp(&b[1]))
                .expect("the curve has points")
        };
        let (a, b) = (crest(&ours), crest(&real));
        let what = format!("30 m from a heap {} m wide", 2. * wide);
        let arrival = bench.near(
            &format!("time of the crest, {what}"),
            "s",
            a[0],
            b[0],
            0.1 * b[0],
        );
        if wide > 5. {
            arrival.gap("the crest of a wide splash arrives 5 % too early");
        }
        let read = bench.near(
            &format!("height of the crest, {what}"),
            "mm",
            1e3 * a[1],
            1e3 * b[1],
            0.25 * 1e3 * b[1],
        );
        if wide < 5. {
            read.gap("cells of 0.6 and 1.1 m, far from anybody, smear waves of 8 m");
        }
        bench.curve(&format!("theory {wide}"), ["time s", "height m"], real);
        bench.curve(&format!("ours {wide}"), ["time s", "height m"], ours);
    }
}

/// From some speed on a tyre rides on the water and no longer steers or brakes. The
/// first readings ask the law of the pickup for the tyres of the tests, the last ones
/// its wheel in the engine.
///
/// None of the tests gives the share of grooves in the tread. The law was fitted
/// with the 0.28 of our road tyre, and so they all have it here.
fn planing(bench: &mut Bench) {
    // Speed in m/s, water and tread in mm, pressure in kPa.
    let share = |speed: f64, water: f64, tread: f64, pressure: f64| {
        rigid::planing(speed, water * 1e-3, 0.28 * tread * 1e-3, pressure * 1e3)
    };
    // A free wheel turns 10 % too slowly where the water carries about 0.85 of the
    // load. That number is our reading of the tests, not a measured one.
    let slow = |water: f64, tread: f64, pressure: f64| {
        let (mut low, mut high) = (0., 100.);
        for _ in 0..40 {
            let speed = 0.5 * (low + high);
            if share(speed, water, tread, pressure) < 0.85 {
                low = speed;
            } else {
                high = speed;
            }
        }
        high
    };

    const ONE_LAW: &str = "one law for all laboratories, which differ by 18 % in speed";
    // Günter: the peak grip over that in 0.2 mm, braking and to the side. The tread
    // is not given and counts as 8 mm.
    for (water, speed, lost) in [(2., 33.3, [0.36, 0.43]), (3., 27.8, [0.54, 0.60])] {
        let what = format!("load on {water} mm of water at {speed} m/s");
        let read = bench.within(&what, "1", share(speed, water, 8., 190.), lost[0]..=lost[1]);
        read.fitted();
        if water == 3. {
            read.gap(ONE_LAW);
        }
    }
    // Stocker, Dotson and Ivey: 10 mm of water and 207 kPa, over tyres and roads. The
    // points lie within 0.45 m/s of their lines.
    for (what, tread, seen) in [("smooth", 0., [19.7, 19.9]), ("new", 8.7, [21.4, 23.2])] {
        bench
            .within(
                &format!("speed that slows a {what} free tyre"),
                "m/s",
                slow(10.2, tread, 207.),
                seen[0] - 0.45..=seen[1] + 0.45,
            )
            .fitted();
    }

    const GROOVES: &str = "its share of grooves is unknown and counts as that of our road tyre";
    // Leland: side force at a yaw of 4.5° on rough concrete over that on dry, 10 mm of
    // water. The dry force scatters by 7 %.
    for (what, tread, speed, lost, why) in [
        ("smooth", 0., 11.7, 0.30, None),
        ("smooth", 0., 18.0, 0.67, Some(ONE_LAW)),
        ("smooth", 0., 23.3, 0.99, None),
        ("grooved", 6.3, 18.3, 0.32, Some(GROOVES)),
        ("grooved", 6.3, 23.7, 0.72, Some(GROOVES)),
    ] {
        bench
            .near(
                &format!("grip that a {what} tyre lost at {speed} m/s"),
                "1",
                share(speed, 10., tread, 186.),
                lost,
                0.07,
            )
            .gap = why;
    }
    // Löwer: pressure of the water under a free tyre over that in the tyre, means of 40
    // passes and their deviation.
    for (water, speed, seen, spread) in [(2., 22.2, 0.224, 0.016), (3., 13.9, 0.154, 0.009)] {
        bench
            .near(
                &format!("load on {water} mm of water at {speed} m/s, by gauges"),
                "1",
                share(speed, water, 7.5, 210.),
                seen,
                spread,
            )
            .gap("exponential thin-film cutoff in oxel-vehicle/rigid/planing.rs fitted to grip loss underpredicts gauge pressure");
    }
    // Ivey: a worn truck tyre under only 4.2 kN, single runs in the trough of
    // the free tyres above.
    for (pressure, seen, why) in [
        (
            276.,
            22.8,
            "v_p ~ p^0.5 in oxel-vehicle/rigid/planing.rs omits Ivey (1984) load and aspect-ratio scaling",
        ),
        (
            690.,
            27.7,
            "speed grows with the root of the pressure, measured far less",
        ),
    ] {
        bench
            .near(
                &format!("speed that slows a truck tyre of {pressure} kPa"),
                "m/s",
                slow(6.3, 1.6, pressure),
                seen,
                0.45,
            )
            .gap(why);
    }

    // Gallaway et al.: 9.5 mm of water add 311 ± 81 N to the drag of a free tyre under
    // 4826 N, the same at all speeds. We take it to be 15 cm wide with a radius of 0.35 m.
    for speed in [16., 27.] {
        let afloat = share(speed, 9.5, 1.6, 165.);
        let tyre = Tyre {
            radius: 0.35,
            width: 0.15,
            speed,
            deep: 9.5e-3,
            wedge: [afloat, rigid::SLIDE * afloat * 4826.],
        };
        let front = 0.5 * 1000. * speed * speed * tyre.width * tyre.deep;
        bench
            .near(
                &format!("drag of 9.5 mm of water at {speed} m/s"),
                "N",
                tyre.roll().drag * front,
                311.,
                81.,
            )
            .fitted();
    }
    // Horne and Dreher: a gear with a load of 99.2 kN in 25 mm of water and slush, its
    // force read to 0.2 kN. What it ploughs follows from the slowest run, 1.8 kN at
    // 10.3 m/s.
    for (speed, pressure, seen, why) in [
        (
            39.1,
            517.,
            17.2,
            "fully afloat by the law, while measured it still ploughs half the water",
        ),
        (
            47.3,
            345.,
            7.5,
            "afloat it drags by 0.064 of the load, here it was 0.076",
        ),
    ] {
        let afloat = share(speed, 25.4, 0., pressure);
        let plough = 1.8 * (speed / 10.3f64).powi(2);
        bench
            .near(
                &format!("drag of a gear at {pressure} kPa and {speed} m/s"),
                "kN",
                plough * (1. - afloat) + rigid::SLIDE * afloat * 99.2,
                seen,
                0.2,
            )
            .gap(why);
    }

    // The wheel of the pickup on a flooded road. Locked it pulls by its grip and the
    // water, free by the water alone.
    let pickup = |speed: f64, water: f64| {
        let road = move |_: [f64; 2]| Column {
            asphalt: 1.,
            moisture: 1.,
            water_level: (water > 0.).then_some(water),
            ..Column::default()
        };
        Wheel::new(road, 0.7 * speed, TyreKind::Highway, 4500.)
    };
    let grip = |water: f64| {
        let [mut locked, mut free] = [pickup(20., water), pickup(20., water)];
        locked.drive(0.3, 20., 0.);
        free.tow(0.3, 20.);
        free.tow(0.3, 20.).drawbar - locked.drive(0.3, 20., 0.).drawbar
    };
    bench
        .near(
            "grip that the pickup lost in 5 mm at 20 m/s",
            "1",
            1. - grip(5e-3) / grip(0.),
            rigid::planing(20., 5e-3, 0.28 * 4e-3, 2.4e5),
            0.03,
        )
        .must();
    // Its worn road tyre should slow down between the smooth and the new tyres of
    // Stocker, Dotson and Ivey, 20.7 to 25.4 m/s at 248 kPa in 10 mm. Nothing makes it do
    // so but its lost grip and the drag of the water.
    let turns = |speed: f64, water: f64| {
        let mut wheel = pickup(speed, water);
        wheel.tow(0.6, speed);
        wheel.world.pose().wheels[0].omega / speed
    };
    let dry = turns(20., 0.);
    let slowed = (19..27)
        .map(f64::from)
        .find(|&speed| turns(speed, 10.2e-3) < 0.9 * dry);
    bench.within(
        "speed that slows a free wheel of the pickup",
        "m/s",
        slowed.unwrap_or(f64::INFINITY),
        20.7 - 0.45..=25.4 + 0.45,
    );
}

/// Water at rest stays at rest over a step below it and beside a wall that stands out of
/// it, also while an observer comes closer and the cells there get finer.
fn still_over_a_step(bench: &mut Bench) {
    const LEVEL: f64 = 0.5;
    const WALL: f64 = 1.;
    let mut flume = Flume::new(0.1, [1., 4.], |[_, z]| {
        let bed = match z {
            z if z >= 3. => WALL,
            z if (1. ..2.).contains(&z) => 0.35,
            _ => 0.,
        };
        [bed, LEVEL]
    });
    let [mut ripple, mut speed, mut climbed] = [0_f64; 3];
    for _ in 0..ticks(3.) {
        flume.run(tick());
        for c in &flume.columns {
            let w = &c.water;
            speed = speed.max(w.vx.hypot(w.vz));
            if w.bed >= WALL {
                climbed = climbed.max(w.depth);
            } else {
                ripple = ripple.max((c.head() - LEVEL).abs());
            }
        }
    }
    bench
        .within(
            "flume: surface ripple over a step and wall",
            "mm",
            1e3 * ripple,
            0. ..=0.5,
        )
        .must();
    bench
        .within("flume: flow speed in still water", "m/s", speed, 0. ..=1e-3)
        .must();
    bench
        .within(
            "flume: water on top of the dry wall",
            "mm",
            1e3 * climbed,
            0. ..=0.,
        )
        .must();

    const LAKE: f64 = 0.4;
    const FAR: f64 = 60.;
    let mut world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: match x {
            x if x >= 2. => 1.,
            x if x >= 0. => 0.25,
            _ => 0.,
        },
        hardness: 1.,
        joints: 0.,
        water_level: Some(LAKE),
        ..Column::default()
    });
    let [mut dimple, mut speed, mut climbed] = [0_f64; 3];
    let last = ticks(3.);
    for i in 1..=last {
        let left = 1. - f64::from(i) / f64::from(last);
        world.step_empty(tick(), Location::new(FAR * left, 0., 0.));
        if i % ticks(0.5) != 0 {
            continue;
        }
        // Every cell from 4 m before the step to 2 m behind the edge of the cliff.
        for k in -28..28 {
            let x = (f64::from(k) + 0.5) * CELL;
            let s = world.sample(middle(x, 0.));
            if x < 2. {
                dimple = dimple.max((s.height + s.liquid - LAKE).abs());
                speed = speed.max(s.flow[0].hypot(s.flow[1]));
            } else if x >= 2.14 {
                climbed = climbed.max(s.liquid);
            }
        }
    }
    bench
        .within(
            "domain: surface dimple under refinement",
            "mm",
            1e3 * dimple,
            0. ..=1.,
        )
        .must();
    bench
        .within(
            "domain: spurious speed under refinement",
            "m/s",
            speed,
            0. ..=5e-3,
        )
        .must();
    bench
        .within(
            "domain: water climbing the dry cliff",
            "mm",
            1e3 * climbed,
            0. ..=0.,
        )
        .must();
}

/// How far a sheet of water flies before it tears: that of a flat spray nozzle, and what
/// a wheel of the pickup throws out of 20 cm of water at 7 m/s.
fn thrown_sheet_breakup(bench: &mut Bench) {
    // Effective opening of the nozzle in m², and the angle of its fan.
    const OPEN: f64 = 0.94 * 8.3e-7;
    const FAN: f64 = 110.;
    // Length in m of the piece of the sheet that is followed. It does not matter.
    const LONG: f64 = 0.01;
    let thick = (2. * OPEN / (3. * std::f64::consts::PI)).sqrt();
    for (weber, mm) in [(960., 41.), (1950., 37.), (3000., 31.), (4000., 27.)] {
        let speed =
            (weber * oxel_hydro::SURFACE_TENSION / (oxel_hydro::WATER_DENSITY * thick)).sqrt();
        let mut water = Parcel {
            velocity: [0., 0., speed],
            volume: OPEN * LONG,
            spray_arc: [0., 0., LONG],
            ..Parcel::default()
        };
        // It widens with its way, so it thins as one over that.
        let widens = [FAN.to_radians() * speed, 0., 0.];
        let mut sheet = Sheet::fresh(widens, 0., thick, LONG, 1.);
        sheet.fill(&mut water, 0);
        while sheet.joined() > 1. && water.position[2] < 1. {
            sheet.fly(&mut water, [0.; 3], 1e-4 / speed);
        }
        // The engine took its number of e-folds from this figure, within a fifth.
        bench
            .near(
                &format!("way of a flat fan until it tears, Weber number {weber}"),
                "mm",
                1e3 * water.position[2],
                mm,
                0.2 * mm,
            )
            .fitted();
    }

    let tyre = Tyre {
        radius: rigid::RADIUS,
        width: rigid::WIDTH,
        speed: 7.,
        deep: 0.2,
        wedge: [0.; 2],
    };
    let (deep, way) = (tyre.deep, 1.2 * tyre.speed);
    // Wide enough that the splash does not leave it.
    let mut world = basin([[-4., -1.], [4., way + 1.]], move |_| [0., deep]);
    // How many there are, and how many of them are as they should be.
    let [mut fresh, mut late] = [[0_u32; 2]; 2];
    let mut whole = std::collections::HashSet::new();
    let mut torn = vec![];
    for i in 0..ticks(1.2) {
        tyre.wade(&mut world, f64::from(i) * tick() * tyre.speed);
        for q in world.particles().iter().filter(|q| q.water && !q.haze) {
            // `joined` runs from 2 (whole sheet) to 1 (threads) to 0 (drops).
            let (age, sheet, drops) = (f64::from(q.age_s), q.joined > 1., q.joined <= 0.05);
            if age <= 0.08 {
                fresh[0] += 1;
                fresh[1] += u32::from(sheet && q.seam.edge != 0);
            }
            if age >= 0.35 {
                late[0] += 1;
                late[1] += u32::from(drops);
            }
            if sheet {
                whole.insert(q.id);
            } else if whole.remove(&q.id) {
                torn.push(age);
            }
        }
    }
    // Without any water the share is no number, and that misses.
    let share = |[all, good]: [u32; 2]| f64::from(good) / f64::from(all);
    bench
        .within(
            "share of fresh splash still in sheets (< 0.08 s)",
            "1",
            share(fresh),
            0.5..=1.,
        )
        .must()
        .gap(
            "thrown wheel splash leaves the sheet stage too fast (mean ~0.054 s), so less than half stays intact past 0.08 s",
        );
    bench
        .within(
            "share of late splash broken into drops (>= 0.35 s)",
            "1",
            share(late),
            0.5..=1.,
        )
        .must();
    // Nobody timed the sheets of a tyre. The range is ours.
    bench
        .within(
            "mean sheet breakup time",
            "s",
            torn.iter().sum::<f64>() / torn.len() as f64,
            0.05..=0.45,
        )
        .assumed();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_series_gives_the_bessel_function() {
        assert_eq!(j1_over_x(0.), 0.5);
        // Abramowitz and Stegun 1964, tables 9.1 and 9.5.
        for (x, j1) in [(1., 0.4400505857449335), (SLOSH, 0.5818652242815964)] {
            assert!((x * j1_over_x(x) - j1).abs() < 1e-14, "J1({x})");
        }
    }
}
