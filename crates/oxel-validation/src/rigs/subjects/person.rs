//! Somebody on foot against people who were filmed, timed and weighed. The
//! floors, slopes and flumes of the laboratories are [`Floor`]s that no law of
//! the ground moves. Snow and sand are the engine's own.
use crate::{Bench, Rig, tick, ticks};
use oxel_ground::{Column, Contact, Domain, Ground, Location};
use oxel_systems::ground::{Strength, Surface};
use oxel_walker::{Build, Intent, Person, Sole, effort::Run};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "person/steps",
        "Grant 2024, J Exp Biol 227; Orendurff 2004, J Rehabil Res Dev 41; Nilsson 1989; \
         Donelan and Kram 1997, J Exp Biol 200, for 1, 1/2 and 1/4 g",
        steps,
    ),
    Rig::new(
        "person/run",
        "Patoz 2022, Front Physiol, table 2; Nilsson and Thorstensson 1989",
        run,
    ),
    Rig::new(
        "person/change-to-a-run",
        "Hreljac 1993, MSSE 25; De Witt 2014, J Exp Biol 217",
        change,
    ),
    Rig::new(
        "person/sprint",
        "Jimenez-Reyes 2018, PeerJ 6, table 2; stop: J Hum Kinet 2025, PMC11812162, table 2",
        sprint,
    ),
    Rig::new(
        "person/slope",
        "Tobler 1993; Campbell 2022, Comput Environ Urban Syst 97, median",
        slope,
    ),
    Rig::new(
        "person/snow",
        "Heinonen 1959, Ramaswamy 1966 and Pandolf 1976 in Richmond 2019, ERDC/CRREL MP-21-19",
        snow,
    ),
    Rig::new(
        "person/sand",
        "Grant 2024, J Exp Biol 227; Lejeune 1998, J Exp Biol 201",
        sand,
    ),
    Rig::new(
        "person/ice",
        "Hsu 2016, Ergonomics; Cappellini 2010, J Neurophysiol 103; Anderson 2014, J Appl Biomech 30",
        ice,
    ),
    Rig::new(
        "person/current",
        "Jonkman and Penning-Rowsell 2008, JAWRA 44; Abt 1989; Karvonen 2000 (RESCDAM)",
        current,
    ),
    Rig::new(
        "person/wind",
        "Lawson and Penwarden 1976, table 1; Pugh 1971, J Physiol 213",
        wind,
    ),
    Rig::new(
        "person/jump",
        "Koivunen 2026, Scand J Med Sci Sports 36, men of 21 to 25; Spady and Krasnow 1966, TN D-2641",
        jump,
    ),
    Rig::new(
        "person/moon",
        "Hewes, Spady and Harris 1966, NASA TN D-3363, text and figs 6 and 7",
        moon,
    ),
    Rig::new(
        "person/swim",
        "Schnitzler 2021, Front Sports Act Living 3, tables 3 and 4, low expertise; Barwood 2016, Eur J Appl Physiol, clothes",
        swim,
    ),
    Rig::new(
        "person/get-up",
        "Cattuzzo 2020, IJERPH 17, supine to stand, adults",
        get_up,
    ),
];

/// From the hip to the floor, m. The studies divide lengths by it.
const LEG: f64 = 0.967;

/// Firm ground of one slope, dry or under water that runs.
#[derive(Clone, Copy, Default)]
struct Floor {
    grade: f64,
    friction: Option<f64>,
    depth: f64,
    flow: [f64; 2],
}
impl Ground for Floor {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let long = self.grade.hypot(1.);
        Surface {
            height: self.grade * z,
            normal: [0., 1. / long, -self.grade / long],
            water_depth: self.depth,
            water_velocity: self.flow,
            ..Surface::default()
        }
    }
    fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
        let shear_pa = self.friction? * pressure;
        Some(Strength {
            shear_pa,
            ..Strength::default()
        })
    }
    fn apply(&mut self, _: Contact) {}
    fn stir(&mut self, _: [f64; 3], impulse: [f64; 3]) -> [f64; 3] {
        [impulse[0], 0., impulse[2]]
    }
}

#[derive(Clone, Copy)]
struct Moment {
    hips: [f64; 3],
    velocity: [f64; 3],
    soles: [Sole; 2],
}
impl Moment {
    fn of(who: &Person) -> Self {
        Self {
            hips: who.hips().relative_to(Location::ZERO),
            velocity: who.velocity(),
            soles: who.soles(),
        }
    }
    fn speed(&self) -> f64 {
        self.velocity[0].hypot(self.velocity[2])
    }
}

/// Let somebody go on for a while, and film them.
fn film(who: &mut Person, seconds: f64, mut go: impl FnMut(&mut Person)) -> Vec<Moment> {
    (0..ticks(seconds))
        .map(|_| {
            go(who);
            Moment::of(who)
        })
        .collect()
}
fn on(mut floor: Floor) -> impl FnMut(&mut Person) {
    move |who| who.meet(&mut floor, Location::ZERO, tick())
}
fn in_box(mut world: Domain) -> impl FnMut(&mut Person) {
    move |who| {
        let at = who.at();
        world.step_among(tick(), Default::default(), Some(at), &mut [who]);
    }
}
/// Somebody on a treadmill, who has to keep its pace.
fn somebody(pace: f64, run: bool) -> Person {
    let mut who = Person::new(Location::ZERO, 0.);
    (who.build.walk, who.build.run) = (pace, pace);
    who.intent = Intent {
        go: [0., 1.],
        run,
        ..Intent::default()
    };
    who
}
fn mean(all: impl IntoIterator<Item = f64>) -> f64 {
    let (n, sum) = all.into_iter().fold((0., 0.), |(n, s), v| (n + 1., s + v));
    sum / f64::max(n, 1.)
}

/// What a film shows of whole strides.
#[derive(Debug)]
struct Strides {
    speed: f64,
    /// From a foot to the same foot, m and s.
    long: f64,
    time: f64,
    /// Share of it that a foot is on the ground.
    duty: f64,
    contact: f64,
    /// Between a foot that leaves and the next that lands, s for each step.
    flight: f64,
    /// Across the way between the feet.
    wide: f64,
    /// How far the hips go up and down.
    rise: f64,
    /// Highest force up under one foot, over the weight.
    peak: f64,
}
fn strides(film: &[Moment], weight: f64) -> Strides {
    let mut whole = Vec::new();
    for i in 0..2 {
        let lands: Vec<usize> = (1..film.len())
            .filter(|&k| film[k].soles[i].down && !film[k - 1].soles[i].down)
            .collect();
        whole.extend(lands.windows(2).map(|w| (i, w[0], w[1])));
    }
    assert!(whole.len() >= 2, "{} strides", whole.len());
    let each = |of: &dyn Fn(usize, &[Moment]) -> f64| {
        mean(whole.iter().map(|&(i, a, b)| of(i, &film[a..=b])))
    };
    let place = |s: &Sole| s.at.relative_to(Location::ZERO);
    let time = each(&|_, f| (f.len() - 1) as f64 * tick());
    let down = |i: usize, f: &[Moment]| {
        f.iter().skip(1).filter(|m| m.soles[i].down).count() as f64 * tick()
    };
    let contact = each(&|i, f| down(i, f));
    let height = |f: &[Moment], far: fn(f64, f64) -> f64, from: f64| {
        f.iter().map(|m| m.hips[1]).fold(from, far)
    };
    Strides {
        speed: mean(film.iter().map(Moment::speed)),
        long: each(&|i, f| {
            let (a, b) = (place(&f[0].soles[i]), place(&f[f.len() - 1].soles[i]));
            (b[0] - a[0]).hypot(b[2] - a[2])
        }),
        time,
        duty: contact / time,
        contact,
        flight: each(&|_, f| {
            f.iter()
                .skip(1)
                .filter(|m| !m.soles.iter().any(|s| s.down))
                .count() as f64
                * tick()
                / 2.
        }),
        wide: each(&|i, f| {
            let stands = |s: &Sole| s.down;
            let other = f
                .iter()
                .map(|m| m.soles[1 - i])
                .find(stands)
                .unwrap_or(f[0].soles[1 - i]);
            (place(&f[0].soles[i])[0] - place(&other)[0]).abs()
        }),
        rise: each(&|_, f| height(f, f64::max, f64::MIN) - height(f, f64::min, f64::MAX)),
        peak: each(&|_, f| {
            f.iter()
                .flat_map(|m| m.soles.map(|s| s.push[1]))
                .fold(0., f64::max)
                / weight
        }),
    }
}
/// Somebody who has been going for a while.
fn steady(who: &mut Person, floor: Floor) -> Strides {
    film(who, 2.5, on(floor));
    let weight = who.mass() * who.gravity;
    strides(&film(who, 5., on(floor)), weight)
}

fn steps(bench: &mut Bench) {
    let floor = Floor::default();
    let walk = |v: f64, g: f64| {
        let mut who = somebody(v, false);
        who.gravity = 9.81 * g;
        steady(&mut who, floor)
    };
    let s = walk(1.41, 1.);
    bench.near("stride at 1.41 m/s", "m", s.long, 1.46, 0.12);
    bench.near(
        "time on the ground at 1.41 m/s",
        "of it",
        s.duty,
        0.61,
        0.03,
    );
    bench.near("width of the steps", "m", s.wide, 0.11, 0.03);
    // At 1 and 3 m/s the peak is 1.0 and 1.5 times the weight.
    bench
        .within("highest force at 1.41 m/s", "weights", s.peak, 1.0..=1.3)
        .gap("the hips follow a plain cosine, which asks for 1.36 weights at their lowest");
    for (v, cm, sd) in [(0.7, 2.74, 0.52), (1.6, 4.83, 0.92)] {
        let s = walk(v, 1.);
        bench
            .near(
                &format!("rise and fall at {v} m/s"),
                "cm",
                100. * s.rise,
                cm,
                sd,
            )
            .fitted();
    }
    // Ten people. The law for step time was fitted to this table.
    for (g, v, duty, long) in [
        (1., 0.5, 0.71, 0.98),
        (1., 1., 0.66, 1.31),
        (0.5, 0.5, 0.67, 0.88),
        (0.5, 1., 0.64, 1.23),
        (0.25, 0.5, 0.64, 0.82),
        (0.25, 1., 0.59, 1.20),
    ] {
        let s = walk(v, g);
        bench
            .near(
                &format!("time on the ground, {v} m/s, {g} g"),
                "of it",
                s.duty,
                duty,
                0.03,
            )
            .fitted();
        bench
            .near(
                &format!("stride over leg, {v} m/s, {g} g"),
                "",
                s.long / LEG,
                long,
                0.10,
            )
            .fitted();
    }
}

fn run(bench: &mut Bench) {
    for (v, contact, sd, flight, spread) in [
        (2.5, 279., 24., 92., 24.),
        (3.06, 250., 19., 111., 20.),
        (3.61, 228., 17., 122., 18.),
    ] {
        let s = steady(&mut somebody(v, true), Floor::default());
        bench
            .near(&format!("speed asked for: {v}"), "m/s", s.speed, v, 0.1)
            .must();
        bench.near(
            &format!("on the ground at {v} m/s"),
            "ms",
            1e3 * s.contact,
            contact,
            sd,
        );
        bench.near(
            &format!("in the air at {v} m/s"),
            "ms",
            1e3 * s.flight,
            flight,
            spread,
        );
        // 2.0 to 2.9 times the weight from 1.5 to 6 m/s.
        let peak = 2. + 0.9 * (v - 1.5) / 4.5;
        bench.near(
            &format!("highest force at {v} m/s"),
            "weights",
            s.peak,
            peak,
            0.3,
        );
    }
}

fn change(bench: &mut Bench) {
    let at = |g: f64| {
        let mut who = somebody(1., true);
        who.gravity = g;
        let mut floor = on(Floor::default());
        film(&mut who, 2., &mut floor);
        while !who.runs() && who.build.walk < 6. {
            who.build.walk += 0.02;
            who.build.run = who.build.walk;
            film(&mut who, 0.1, &mut floor);
        }
        who.velocity()[2]
    };
    bench
        .near("walk to run on Earth", "m/s", at(9.81), 2.06, 0.2)
        .fitted();
    // A Froude number of 1.39 ± 0.45 in an aircraft that flies parabolas.
    let speed = |froude: f64| (froude * 1.62 * LEG).sqrt();
    bench.within(
        "walk to run on the Moon",
        "m/s",
        at(1.62),
        speed(0.94)..=speed(1.84),
    );
}

fn sprint(bench: &mut Bench) {
    // The group's own force at rest and speed without force.
    let mut who = somebody(8.26, true);
    who.build = Build {
        mass: 75.,
        drive: 6.55,
        fades: 8.26,
        ..who.build
    };
    let way = film(&mut who, 6., on(Floor::default()));
    // Between two frames, and the first of them is one step in.
    let time = way
        .windows(2)
        .position(|m| m[1].hips[2] > 20.)
        .map_or(f64::NAN, |k| {
            let [from, to] = [k, k + 1].map(|k| way[k].hips[2]);
            (k as f64 + 1. + (20. - from) / (to - from)) * tick()
        });
    bench.near("time for 20 m", "s", time, 3.67, 0.18);

    // The foot that is down when somebody wants to stop makes a difference of
    // 0.3 s. Take the mean over the two steps of a stride.
    const STARTS: usize = 12;
    let stops = |k: usize| {
        let mut who = somebody(5.3, true);
        let mut floor = on(Floor::default());
        film(&mut who, 3., &mut floor);
        film(&mut who, 0.72 * k as f64 / STARTS as f64, &mut floor);
        who.intent = Intent::default();
        let from = Moment::of(&who).hips[2];
        let way = film(&mut who, 3., &mut floor);
        let stop = way
            .iter()
            .position(|m| m.speed() < 0.15)
            .unwrap_or(way.len() - 1);
        [way[stop].hips[2] - from, (stop + 1) as f64 * tick()]
    };
    let all: Vec<_> = (0..STARTS).map(stops).collect();
    let [far, long] = [0, 1].map(|i| mean(all.iter().map(|s| s[i])));
    bench.near("way to stop from 5.3 m/s", "m", far, 3.03, 0.41);
    bench.near("time to stop from 5.3 m/s", "s", long, 1.01, 0.09);
}

fn slope(bench: &mut Bench) {
    let speed = |grade: f64| {
        let mut who = Person::new(Location::ZERO, 0.);
        who.intent.go = [0., 1.];
        steady(
            &mut who,
            Floor {
                grade,
                ..Floor::default()
            },
        )
        .speed
    };
    let tobler = |s: f64| (-3.5 * (s + 0.05).abs()).exp();
    let median = |s: f64| {
        let t = s.atan().to_degrees();
        let (a, b, c, d, e) = (-1.4579, 22.0787, 76.3271, 0.0525, -3.2002e-4);
        c / (std::f64::consts::PI * b * (1. + ((t - a) / b).powi(2))) + d + e * t
    };
    let level = speed(0.);
    // Usual pace outdoors, and the pace of people who are told to walk fast.
    bench.within("pace on the level", "m/s", level, 1.31..=1.72);
    for grade in [-0.4, -0.2, 0.1, 0.2, 0.3, 0.4] {
        let [a, b] = [tobler(grade) / tobler(0.), median(grade) / median(0.)];
        let what = format!("pace on {:+.0} %, over the level", 100. * grade);
        let r = bench.within(&what, "", speed(grade) / level, a.min(b)..=a.max(b));
        if grade.abs() == 0.2 {
            r.fitted();
        }
    }
}

/// Pace, mean depth of the footprints in m, and power in W per kg.
fn trudge(ground: Column, run: bool) -> (f64, f64, f64) {
    let world = Domain::new_box(move |_: [f64; 2]| ground, [[-0.8, -1.], [0.8, 14.]]);
    let mut who = Person::new(Location::ZERO, 0.);
    who.intent = Intent {
        go: [0., 1.],
        run,
        ..Intent::default()
    };
    let mut tick = in_box(world);
    film(&mut who, 3., &mut tick);
    let before = who.books();
    let way = film(&mut who, 5., &mut tick);
    let burned = (who.books().burned - before.burned) / 5. / who.build.mass;
    let prints = way.windows(2).flat_map(|w| {
        [0, 1].map(|i| (w[0].soles[i].down && !w[1].soles[i].down).then_some(w[0].soles[i].sunk))
    });
    (
        mean(way.iter().map(Moment::speed)),
        mean(prints.flatten()),
        burned,
    )
}
fn rock() -> Column {
    Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    }
}

fn snow(bench: &mut Bench) {
    let ramaswamy = |z: f64| 0.0002 * z * z - 0.0325 * z + 1.4699;
    let heinonen = |z: f64| 0.0004 * z * z - 0.0515 * z + 1.7101;
    for (deep, density) in [(0.2, 250.), (0.4, 200.), (0.6, 150.), (0.8, 120.)] {
        let (v, z, power) = trudge(
            Column {
                snow_depth: deep,
                snow_density: density,
                ..rock()
            },
            false,
        );
        let (z, what) = (
            100. * z,
            format!("{:.0} cm of {density} kg/m³", 100. * deep),
        );
        // A slope over a scatter of prints by a few people. 18 % is the spread of
        // Smolander's ten in one field of snow.
        let hole = 100. * deep * (1. - density / 1186.);
        bench
            .near(&format!("prints in {what}"), "cm", z, hole, 0.18 * hole)
            .gap("1D snow compaction lacks lateral shear and oxel-walker/footing.rs uses tyre width 0.34 m instead of boot width");
        // Two groups, and the spread of a pace that people choose, 0.12 m/s.
        let paces = if z < 37. {
            [ramaswamy(z), heinonen(z)]
        } else {
            [ramaswamy(z); 2]
        };
        let (low, high) = (paces[0].min(paces[1]) - 0.12, paces[0].max(paces[1]) + 0.12);
        bench.within(&format!("pace in {what}"), "m/s", v, low..=high);
        // Pandolf's line, and Rogers 1965 at 1.65 times as much. Ramaswamy went
        // deeper, to 62 cm, at the pace above, with 58.9 kg of body and 3 kg of clothes.
        let cost = 1.18 + 0.089 * z;
        let deep = ((0.3541 * z + 3.2232) * z + 290.64) / (61.9 * 3.6 * ramaswamy(z));
        let got = power / (3.6 * v);
        bench.within(
            &format!("effort in {what}"),
            "W/kg/kph",
            got,
            0.85 * cost.min(deep)..=deep.max(1.65 * cost),
        );
    }
}

fn sand(bench: &mut Bench) {
    // Dry building sand, 10 cm deep on a board.
    let bed = Column {
        soil: [0., 0.1, 0., 0.],
        moisture: 0.01,
        ..rock()
    };
    let (firm, _, _) = trudge(rock(), false);
    let (v, z, power) = trudge(bed, false);
    // Between the heel at 2.7 ± 1.0 cm and the big toe at 4.3 ± 1.4 cm.
    bench.within("prints in dry sand", "cm", 100. * z, 1.7..=5.7);
    bench.near(
        "pace on sand, over that on a floor",
        "",
        v / firm,
        1.26 / 1.41,
        0.11,
    );
    let on_floor = oxel_walker::effort::walking(
        v,
        oxel_walker::effort::Way {
            weight: 1.,
            ..Default::default()
        },
        &Default::default(),
    );
    let rest = oxel_walker::effort::Effort::default().standing;
    bench
        .within(
            "effort of a walk on sand, over that on a floor",
            "",
            (power - rest) / (on_floor - rest),
            2.1..=2.7,
        )
        .gap("muscles keep the efficiency of a firm floor, which falls on sand");
}

fn ice(bench: &mut Bench) {
    let walk = |friction: f64| {
        let mut who = Person::new(Location::ZERO, 0.);
        who.intent.go = [0., 1.];
        let floor = Floor {
            friction: Some(friction),
            ..Floor::default()
        };
        let s = steady(&mut who, floor);
        (s, who.books().falls)
    };
    let (s, falls) = walk(0.12);
    bench
        .within("pace on ice", "m/s", s.speed, 0.60..=0.70)
        .fitted();
    bench.near("step on ice", "m", 0.5 * s.long, 0.46, 0.06);
    bench.within("falls of somebody careful", "", falls as f64, 0.0..=0.);
    let (s, _) = walk(0.06);
    bench.near("pace on oil", "m/s", s.speed, 1.96 / 3.6, 0.83 / 3.6);
    bench.near("stride on oil", "m", s.long, 0.83, 0.11);
    // What an ordinary walk needs, from 10 to 20 % of the time on the ground.
    let mut who = somebody(1.41, false);
    let way = film(&mut who, 6., on(Floor::default()));
    let [early, late] = [4., 8.].map(|n| ticks(n / 60.) as usize);
    let mut most = Vec::new();
    for i in 0..2 {
        let lands: Vec<usize> = (ticks(2.) as usize..way.len() - ticks(0.75) as usize)
            .filter(|&k| way[k].soles[i].down && !way[k - 1].soles[i].down)
            .collect();
        most.extend(lands.iter().map(|&k| {
            way[k + early..=k + late]
                .iter()
                .map(|m| m.soles[i].push)
                .map(|p| p[0].hypot(p[2]) / p[1])
                .fold(0., f64::max)
        }));
    }
    bench.near("friction that a walk needs", "", mean(most), 0.193, 0.035);
}

/// Speed at which water of this depth takes somebody off their feet.
fn washed(depth: f64, mass: f64, go: [f64; 2]) -> f64 {
    let mut who = Person::new(Location::ZERO, 0.);
    who.build.mass = mass;
    who.intent.go = go;
    let mut speed = 0.3;
    while speed < 5. {
        let floor = Floor {
            depth,
            flow: [0., -speed],
            ..Floor::default()
        };
        film(&mut who, 0.5, on(floor));
        if who.books().falls > 0 || who.velocity()[2] < -0.5 {
            break;
        }
        speed += 0.05;
    }
    speed
}
fn current(bench: &mut Bench) {
    // A stuntman of 68 kg in a channel of wet concrete. Its friction was not
    // measured. The authors find 0.49 for the towed people.
    let cross = |v: f64, depth: f64, go: [f64; 2]| {
        let mut who = Person::new(Location::ZERO, 0.);
        who.build.mass = 68.25;
        who.intent.go = go;
        film(
            &mut who,
            6.,
            on(Floor {
                depth,
                flow: [0., -v],
                friction: Some(0.49),
                ..Floor::default()
            }),
        );
        who.books().falls as f64
    };
    bench.within(
        "falls across 0.26 m at 1.7 m/s",
        "",
        cross(1.7, 0.26, [1., 0.]),
        0.0..=0.,
    );
    bench.within(
        "falls across 0.26 m at 3.1 m/s",
        "",
        cross(3.1, 0.26, [1., 0.]),
        1.0..=9.,
    );
    bench.within(
        "falls upstream, 0.26 m at 3.0 m/s",
        "",
        cross(3., 0.26, [0., 1.]),
        1.0..=9.,
    );
    bench.within(
        "falls, standing in 0.35 m at 2.6 m/s",
        "",
        cross(2.6, 0.35, [0., 0.]),
        1.0..=9.,
    );
    // From the line of the towed people in Finland to that of Abt's, for 1.78 m.
    let hm = 1.78 * 80.;
    let abt = 0.0929 * ((0.001906_f64 * hm + 1.09).exp()).powi(2);
    let towed = 0.004 * hm + 0.2;
    for depth in [0.5, 0.8, 1.0] {
        let v = washed(depth, 80., [0., 0.]);
        bench.within(
            &format!("depth times speed that takes one, {depth} m"),
            "m²/s",
            depth * v,
            towed..=abt,
        );
    }
}

fn wind(bench: &mut Bench) {
    let mut who = Person::new(Location::ZERO, 0.);
    let mut floor = on(Floor::default());
    film(&mut who, 0.5, &mut floor);
    let mut speed = 10.;
    while who.books().falls == 0 && speed < 60. {
        speed += 0.25;
        who.wind = [speed, 0., 0.];
        film(&mut who, 0.5, &mut floor);
    }
    bench.within("wind that blows somebody over", "m/s", speed, 20.8..=24.4);
    // 0.8 and 3.1 litres of oxygen a minute, for 75 kg.
    let watts = |litres: f64| litres * 20_100. / 60. / 75.;
    let mut power = |speed: f64| {
        let mut who = somebody(1.25, true);
        who.build.mass = 75.;
        who.wind = [0., 0., -speed];
        who.intent.go = [0.; 2];
        film(&mut who, 1., &mut floor);
        who.intent.go = [0., 1.];
        // Left alone they would slow down in such a wind. The belt does not let them: they put
        // in what keeps them on it.
        who.request_run(Run::Sprint);
        for _ in 0..40 {
            let way = film(&mut who, 0.5, &mut floor);
            let pace = mean(way.iter().map(Moment::speed));
            who.build.run *= (1.25 / pace.max(0.1)).clamp(0.8, 1.25);
        }
        let before = who.books().burned;
        let way = film(&mut who, 4., &mut floor);
        let pace = mean(way.iter().map(Moment::speed));
        assert!(
            who.books().falls == 0 && who.velocity()[2] > 0.,
            "nobody keeps the pace who lies down or is blown back"
        );
        bench
            .near(
                &format!("pace against {speed} m/s"),
                "m/s",
                pace,
                1.25,
                0.06,
            )
            .must();
        (who.books().burned - before) / 4. / 75.
    };
    // One walker, so 15 %.
    let more = watts(3.1 - 0.8);
    let got = power(18.5) - power(0.);
    bench.near(
        "effort against 18.5 m/s, over that in still air",
        "W/kg",
        got,
        more,
        0.15 * more,
    );
}

/// Height that the time in the air stands for, as a contact mat gives it.
fn leap(gravity: f64) -> f64 {
    let mut who = Person::new(Location::ZERO, 0.);
    who.gravity = gravity;
    let mut floor = on(Floor::default());
    film(&mut who, 0.5, &mut floor);
    who.intent.jump = true;
    let way = film(&mut who, 8., &mut floor);
    let up = |m: &Moment| !m.soles.iter().any(|s| s.down);
    let air = way
        .iter()
        .skip_while(|m| !up(m))
        .take_while(|m| up(m))
        .count() as f64
        * tick();
    gravity * air * air / 8.
}
fn jump(bench: &mut Bench) {
    let earth = leap(9.81);
    bench.near("jump on Earth", "m", earth, 0.346, 0.103);
    // 3.7 to 4.3 m for people who do 0.49 to 0.55 m here.
    bench.within(
        "jump on the Moon, over that",
        "",
        leap(1.62) / earth,
        3.7 / 0.55..=4.3 / 0.49,
    );
}

fn moon(bench: &mut Bench) {
    let going = |run: bool, pace: Option<f64>| {
        let mut who = Person::new(Location::ZERO, 0.);
        who.gravity = 9.81 / 6.;
        who.build.run = pace.unwrap_or(who.build.run);
        who.intent = Intent {
            go: [0., 1.],
            run,
            ..Intent::default()
        };
        film(&mut who, 6., on(Floor::default()));
        strides(
            &film(&mut who, 9., on(Floor::default())),
            who.mass() * who.gravity,
        )
    };
    let top = going(true, None);
    bench.near("fastest run", "m/s", top.speed, 4., 0.6);
    // Read by eye from the figure, 15 %.
    bench.near("steps in a second at that", "", 2. / top.time, 2.3, 0.35);
}

/// Pace, tilt from the level in degrees and strokes in a minute of somebody who
/// has found their rhythm in 4 m of water.
fn laps(run: bool, clothes: f64) -> [f64; 3] {
    let mut lake = on(Floor {
        depth: 4.,
        ..Floor::default()
    });
    let mut who = Person::new(Location::ZERO, 0.);
    who.build.clothes = clothes;
    // From the bed to the surface, and off.
    film(&mut who, 9., &mut lake);
    who.intent = Intent {
        go: [0., 1.],
        run,
        ..Intent::default()
    };
    film(&mut who, 8., &mut lake);
    let (mut turns, mut tilt, n) = (0., 0., ticks(8.) as f64);
    let way = film(&mut who, 8., |who| {
        let stroke = who.swimming().map_or(0., |s| s.stroke);
        lake(who);
        let Some(s) = who.swimming() else { return };
        turns += (s.stroke - stroke).rem_euclid(1.);
        tilt += s.tilt.to_degrees() / n;
    });
    [
        mean(way.iter().map(Moment::speed)),
        90. - tilt,
        turns * 60. / 8.,
    ]
}

fn swim(bench: &mut Bench) {
    let mut who = Person::new(Location::ZERO, 0.);
    let mut lake = on(Floor {
        depth: 4.,
        ..Floor::default()
    });
    film(&mut who, 9., &mut lake);
    let still = film(&mut who, 4., &mut lake);
    let eyes = who.eye().relative_to(Location::ZERO)[1] - 4.;
    bench
        .within("eyes over the water, treading", "m", eyes, 0.02..=0.3)
        .must();
    let tilt = who.swimming().map_or(90., |s| s.tilt.to_degrees().abs());
    bench
        .within("off the upright, treading", "°", tilt, 0.0..=15.)
        .must();
    let drift = still.iter().map(Moment::speed).sum::<f64>() / still.len() as f64;
    bench.within("drift meanwhile", "m/s", drift, 0.0..=0.15);

    // The hands were fitted to the force on a hand, and no pace was fitted.
    const CLOTHES: f64 = 1.56;
    const SLOW: &str = "oxel-walker/swim.rs double-counts whole-body swimsuit drag GLIDE on top of limb cross-flow drag";
    let [easy, hard] = [false, true].map(|run| laps(run, 1.));
    bench
        .near("easy crawl in a swimsuit", "m/s", easy[0], 0.75, 0.08)
        .gap(SLOW);
    bench
        .near("strokes in a minute at that", "", easy[2], 30.6, 3.6)
        .fitted();
    bench
        .near("hardest crawl in a swimsuit", "m/s", hard[0], 1.21, 0.06)
        .gap(SLOW);
    bench
        .near("strokes in a minute, hardest", "", hard[2], 45.9, 6.1)
        .fitted();
    // Clothes cost a fifth of the pace.
    let [easy, hard] = [false, true].map(|run| laps(run, CLOTHES));
    bench.near("easy crawl in clothes", "m/s", easy[0], 0.8 * 0.75, 0.064);
    bench.near("hardest crawl in clothes", "m/s", hard[0], 0.8 * 1.21, 0.08);
    // Nobody has published angles of slow swimmers that we could read. Nearly flat.
    bench
        .within("off the level, easy crawl", "°", easy[1], 5.0..=25.)
        .must();
    // Bodies lie flatter the faster they go (Zamparo 2009, Eur J Appl Physiol 106).
    bench.within("the same, hardest", "°", hard[1], 5.0..=easy[1]);

    // Down, and then along below the surface with the legs alone.
    let mut who = Person::new(Location::ZERO, 0.);
    film(&mut who, 9., &mut lake);
    who.intent.go = [0., 1.];
    film(&mut who, 6., &mut lake);
    who.intent.crouch = true;
    let down = film(&mut who, 4., &mut lake);
    let deep = down
        .iter()
        .position(|m| m.hips[1] < 4. - 1.)
        .map_or(9., |k| k as f64 * tick());
    // No measurement. A player who asks for it wants to be down soon.
    bench.within("from the surface to 1 m down", "s", deep, 0.5..=4.);
    who.intent.crouch = false;
    film(&mut who, 5., &mut lake);
    let along = film(&mut who, 5., &mut lake);
    let kept = along
        .iter()
        .map(|m| m.hips[1])
        .fold([9_f64, -9.], |[a, b], y| [a.min(y), b.max(y)]);
    bench.within(
        "up and down while they swim level",
        "m",
        kept[1] - kept[0],
        0.0..=0.3,
    );
    let tilt = who.swimming().map_or(0., |s| 90. - s.tilt.to_degrees());
    bench
        .within(
            "off the level below the surface",
            "°",
            tilt.abs(),
            0.0..=25.,
        )
        .must();
    // No measurement of people like this one. Trained swimmers get 1.26 m from a kick
    // (Strzala 2012, J Hum Kinet 35, table 1), low expertise 1.49 m from a stroke
    // where they get 2.18, clothes leave 0.8 of a pace, and this is 37 in a minute.
    let pace = mean(along.iter().map(Moment::speed));
    bench.near("pace of the legs alone, in clothes", "m/s", pace, 0.42, 0.1);
}

fn get_up(bench: &mut Bench) {
    // On the back and at rest, as in the studies. A sideways push used to do for that, but whoever
    // is pushed over catches the fall on hands and knees now, and never lies down.
    let mut who = Person::new(Location::ZERO, 0.);
    let half = std::f64::consts::FRAC_PI_4;
    let on_the_back = [-half.sin(), 0., 0., half.cos()];
    let at = Location::new(0., 0.13, 0.);
    who.release(at, 0., [0.; 3], on_the_back, [0.; 3]);
    let way = film(&mut who, 8., &mut on(Floor::default()));
    // From then on they stay up.
    let up = way
        .iter()
        .rposition(|m| m.hips[1] < 0.85)
        .map_or(0, |last| last + 1);
    // Two reviews of young adults: 2.6 and 3.7 s.
    bench.within("from lying to standing", "s", up as f64 * tick(), 2.2..=3.7);
}
