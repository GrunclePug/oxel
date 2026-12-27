//! Prints and what comes over them. A pad with a relief of its own is pressed
//! into a box of ground, and the relief is read where it shows.
use crate::{Bench, Rig, tick, ticks};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{Column, Domain, Location, Material, Tread};
use oxel_validation_scenes::prints::*;
use oxel_walker::{Intent, Person, Sole};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "prints/ridges-under-snowfall",
        "Filhol and Sturm 2019, J. Glaciol. 65(250), fig. 7d, https://doi.org/10.1017/jog.2018.104",
        ridges_under_snowfall,
    ),
    Rig::new(
        "prints/clods-under-rain",
        "Vidal Vázquez and others 2008, Nonlin. Processes Geophys. 15, table 3, soil MA6",
        clods_under_rain,
    ),
    Rig::new(
        "prints/footprints-in-mud",
        "Roach and others 2016, Sci. Rep. 6:26374, fig. 3, https://doi.org/10.1038/srep26374",
        footprints_in_mud,
    ),
    Rig::new(
        "prints/buried-and-dug-out",
        "What a layer does to the one below it. No measurement was found",
        buried_and_dug_out,
    ),
    Rig::new(
        "prints/taken-along",
        "A print is part of its layer: dug away, slid, pressed again. No measurement was found",
        taken_along,
    ),
    Rig::new(
        "prints/boots",
        "Depth in dry sand: Grant and others 2024, J Exp Biol 227. In snow: Richmond 2019, ERDC/CRREL MP-21-19",
        boots,
    ),
    Rig::new(
        "prints/crate",
        "The print of a crate is its lower side, where it stood. No measurement was found",
        crates,
    ),
    Rig::new(
        "prints/tread-in-snow",
        "Fresh snow keeps every lug. Hard snow gives as far as in Abele 1970, CRREL Research Report 273, fig. 27",
        tread_in_snow,
    ),
    Rig::new(
        "prints/dirt-and-gravel",
        "No single study: boot prints on firm dirt and gravel should stay shallow; ranges are assumed",
        dirt_and_gravel,
    ),
];
fn dirt(moisture: f64) -> impl Fn([f64; 2]) -> Column + Send + Sync + 'static {
    move |_| Column {
        height: 0.5,
        soil: [0., 0., 0.5, 0.],
        moisture,
        ..Column::default()
    }
}
/// Snow fell without wind on steel ridges 78 mm wide and 76 mm high, three in a
/// row, for a winter in Fairbanks. The snow was cut and its layers were read
/// from photographs. Here the ridges are as wide and as far apart, but 20 mm
/// high, because a print cannot be higher. Snow evens out each wavelength by a
/// share of its height, so the share is compared. It only holds once the
/// ridges are covered, so the points under less snow than they are high stay
/// out. The spread is 5 mm: neighbouring points jump by 2, and the feet of the
/// ridges are rounded here.
fn ridges_under_snowfall(bench: &mut Bench) {
    let series: [(f64, bool, &[[f64; 2]]); 2] = [
        (
            0.156,
            true,
            &[[110., 24.], [140., 16.], [172., 12.], [213., 6.]],
        ),
        (
            0.249,
            false,
            &[
                [117., 28.],
                [161., 24.],
                [189., 21.5],
                [215., 19.5],
                [255., 19.5],
            ],
        ),
    ];
    for (spacing, fitted, points) in series {
        let mut bed = Bed::new(dirt(0.1)).carve(ridges(spacing));
        bed.press(0.);
        let bare = bed.rise(spacing);
        let mut fallen = 0.;
        for &[depth, measured] in points {
            bed.pour(1e-3 * depth - fallen, Material::Snow);
            fallen = 1e-3 * depth;
            let what = format!(
                "height left of ridges {} mm apart under {depth} mm of snow",
                1000. * spacing
            );
            let reading = bench.near(
                &what,
                "1",
                bed.rise(spacing) / bare,
                measured / 77.,
                5. / 77.,
            );
            if fitted {
                reading.fitted();
            }
            if spacing > 0.2 && depth < 120. {
                reading.gap("a ridge under fresh snow is 3 % outside the measured range");
            }
        }
        bench.curve(&format!("{spacing}"), ["along m", "height m"], bed.line(0.));
    }
}
/// Clods up to 40 mm wide on a tray of dry soil with 20 % clay, rained on with
/// 30 mm/h and scanned with a laser every 2 mm. The two trays that were wet
/// before kept all their roughness and more. The spread is what roughness
/// jumped between two scans of all three trays while little rain fell. It falls
/// ten times as fast here, because the law only counts how much there was.
fn clods_under_rain(bench: &mut Bench) {
    const RAIN: f64 = 0.3 / 3600.;
    let mut bed = Bed::new(dirt(0.1));
    bed.press(0.);
    let before = bed.roughness();
    bed.world.set_weather(RAIN, 8., false);
    let mut fallen = 0.;
    for (rain, measured) in [(0.0275, 2.34), (0.05, 2.13)] {
        bed.wait((rain - fallen) / RAIN);
        fallen = rain;
        let what = format!("roughness left after {} mm of rain", 1000. * rain);
        bench.near(&what, "1", bed.roughness() / before, measured / 3., 0.12);
    }
}
/// People walked barefoot on the wet shore of Lake Turkana. In deep mud the
/// ridges between their toes, some millimetres high, were gone "in minutes to
/// hours". On firmer, moist ground 188 prints kept such detail for 1.3 days on
/// average, and dry ground is what keeps them for good.
fn footprints_in_mud(bench: &mut Bench) {
    let mud = |_| Column {
        height: 0.5,
        soil: [0., 0., 0., 0.5],
        moisture: 1.,
        ..Column::default()
    };
    let mut bed = Bed::new(mud);
    bed.press(0.);
    let before = bed.roughness();
    let mut minutes = 0.;
    while bed.roughness() > 0.5 * before && minutes < 600. {
        bed.wait(60.);
        minutes += 1.;
    }
    bench.within(
        "time in which wet mud closes half of a print",
        "min",
        minutes,
        2.0..=300.,
    );

    let mut bed = Bed::new(dirt(0.05));
    bed.press(0.);
    let (before, revision) = (bed.roughness(), bed.world.imprints().revision());
    bed.wait(3600.);
    bench.near(
        "share of a print that dry dirt keeps for an hour",
        "1",
        bed.roughness() / before,
        1.,
        0.01,
    );
    let changes = bed.world.imprints().revision() - revision;
    bench
        .within(
            "changes of that print meanwhile",
            "1",
            changes as f64,
            0.0..=0.,
        )
        .must();
}
/// Tyre treads remain on the material they were pressed into, even after being buried and dug out.
fn buried_and_dug_out(bench: &mut Bench) {
    for (material, back) in [(Material::Snow, 0.97), (Material::Sand, 0.8)] {
        let mut bed = Bed::new(dirt(0.1));
        bed.press(0.);
        let (before, surface, soil) = (bed.roughness(), bed.height(), bed.soil());
        let mut poured = 0.;
        for depth in [0.01, 0.03, 0.1] {
            bed.pour(depth - poured, material);
            poured = depth;
            // What the ridges say about waves as long as a lug and as a pair of
            // them. A pattern repeats after every pair.
            let [lug, pair] = [0.05, 0.2]
                .map(|wave| (-0.006 * (std::f64::consts::TAU / wave).powi(2) * depth).exp());
            let what = format!("relief left under {} cm of {material:?}", 100. * depth);
            bench
                .within(&what, "1", bed.roughness() / before, lug..=pair)
                .must();
            // Snow lies on the soil. Poured sand becomes a part of it.
            if material == Material::Snow {
                let what = format!("way that {} cm of Snow lift the soil", 100. * depth);
                bench
                    .near(&what, "mm", 1e3 * (bed.soil() - soil), 0., 0.1)
                    .must();
            }
        }
        bed.dig(surface);
        let what = format!("soil after the {material:?} is dug off, against before");
        bench
            .near(&what, "mm", 1e3 * (bed.soil() - soil), 0., 1.)
            .must();
        let what = format!("relief that comes back when the {material:?} is dug off");
        bench
            .within(&what, "1", bed.roughness() / before, back..=1.)
            .must();
    }
}
fn taken_along(bench: &mut Bench) {
    // Three centimetres cut off a level bed.
    let mut bed = Bed::new(dirt(0.1));
    bed.press(0.);
    let (before, surface) = (bed.roughness(), bed.height());
    bed.dig(surface - 0.03);
    bench
        .within(
            "relief left after 3 cm were cut off",
            "1",
            bed.roughness() / before,
            0.0..=0.1,
        )
        .must();
    // What is filled in again is another ground.
    bed.pour(0.03, Material::Dirt);
    bench
        .within(
            "relief left after 3 cm were filled in again",
            "1",
            bed.roughness() / before,
            0.0..=0.1,
        )
        .must();

    // A bank of dry sand, too steep to stand once something touches it.
    let bank = |[x, _]: [f64; 2]| {
        let sand = 0.3 + 0.9 * (x + HALF);
        Column {
            height: sand,
            soil: [0., sand, 0., 0.],
            moisture: 0.,
            ..Column::default()
        }
    };
    let level = |_| Column {
        height: 0.5,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    };
    let mut still = Bed::new(level);
    still.press(0.);
    let before = still.roughness();
    // Pressed on the first tick, before the bank gives way.
    let mut sliding = Bed {
        world: Domain::new_box(bank, [[-HALF; 2], [HALF; 2]]),
        pad: still.pad.clone(),
    };
    sliding.press(0.);
    sliding.wait(3.);
    bench
        .within(
            "relief left on sand that slid",
            "1",
            sliding.roughness() / before,
            0.0..=0.2,
        )
        .must();

    // Pressed once more across the first print.
    let mut once = Bed::new(dirt(0.1));
    once.press(0.);
    let first = once.line(0.);
    once.press(std::f64::consts::FRAC_PI_2);
    let mut fresh = Bed::new(dirt(0.1));
    fresh.press(std::f64::consts::FRAC_PI_2);
    let off = |a: &[[f64; 2]], b: &[[f64; 2]]| {
        let under = |p: &&[f64; 2]| p[0].abs() < 0.13;
        let sum: f64 = a
            .iter()
            .filter(under)
            .zip(b.iter().filter(under))
            .map(|(a, b)| (a[1] - b[1]).abs())
            .sum();
        sum / a.iter().filter(under).count() as f64
    };
    let (again, new) = (once.line(0.), fresh.line(0.));
    bench
        .within(
            "what a second pad leaves, off from a pad on fresh ground",
            "mm",
            1000. * off(&again, &new),
            0.0..=0.3,
        )
        .must();
    bench
        .within(
            "the same, off from the first pad",
            "mm",
            1000. * off(&again, &first),
            1.0..=f64::INFINITY,
        )
        .must();
}
/// Somebody who walked through a box of ground, and the footprints of the last
/// steps before the wall.
struct Walked {
    world: Domain,
    /// Height of the ground before.
    level: f64,
    soles: Vec<Sole>,
}
impl Walked {
    fn over(ground: Column) -> Self {
        let mut world = Domain::new_box(move |_: [f64; 2]| ground, [[-0.8, -1.], [0.8, 7.]]);
        let level = world.sample(Location::ZERO).height;
        let mut who = Person::new(Location::new(0., level, 0.), 0.);
        who.intent = Intent {
            go: [0., 1.],
            ..Intent::default()
        };
        let (mut soles, mut before) = (vec![], who.soles());
        let stops = ticks(10. / 3.);
        for k in 0..ticks(4.) {
            if k == stops {
                who.intent.go = [0.; 2];
            }
            world.step_among(tick(), Default::default(), Some(who.at()), &mut [&mut who]);
            let now = who.soles();
            soles.extend(
                (0..2)
                    .filter(|&i| before[i].down && !now[i].down)
                    .map(|i| before[i]),
            );
            before = now;
        }
        // The first steps are short.
        soles.drain(..2);
        Self {
            world,
            level,
            soles,
        }
    }
    /// How deep the ground is drawn below where it was, at a place seen from the
    /// middle of a sole.
    fn deep(&self, sole: &Sole, ahead: f64, aside: f64) -> f64 {
        let (x, z) = sole.yaw.sin_cos();
        let at = sole
            .at
            .translated([ahead * x + aside * z, 0., ahead * z - aside * x]);
        self.level - self.world.sample(at).height - self.world.imprints().relief(at)
    }
    /// Mean over the footprints of what `read` finds.
    fn mean(&self, read: impl Fn(&Sole) -> f64) -> f64 {
        self.soles.iter().map(read).sum::<f64>() / self.soles.len() as f64
    }
    /// Mean depth of the lugs under a part of the sole.
    fn under(&self, ahead: [f64; 2]) -> f64 {
        let spots = || {
            (0..=8).flat_map(|i| {
                [-0.025, 0., 0.025]
                    .map(|x| [ahead[0] + (ahead[1] - ahead[0]) * f64::from(i) / 8., x])
            })
        };
        self.mean(|s| spots().map(|[z, x]| self.deep(s, z, x)).sum::<f64>() / 27.)
    }
    /// From where to where a line through a footprint lies deeper than half of
    /// the deepest.
    fn wide(&self, line: impl Fn(f64) -> [f64; 2]) -> f64 {
        const STEP: f64 = 0.002;
        self.mean(|s| {
            let depths: Vec<f64> = (-100..=100)
                .map(|i| line(f64::from(i) * STEP))
                .map(|[a, b]| self.deep(s, a, b))
                .collect();
            let half = 0.5 * depths.iter().copied().fold(0., f64::max);
            let inside = |d: &f64| *d > half;
            let ends = [
                depths.iter().position(inside),
                depths.iter().rposition(inside),
            ]
            .map(Option::unwrap_or_default);
            (ends[1] - ends[0]) as f64 * STEP
        })
    }
}
/// A person of 80 kg in boots of size 43 on what they walk over. The boot is four
/// cells long and one and a half wide.
fn boots(bench: &mut Bench) {
    let rock = Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let grounds = [
        (
            "snow",
            Column {
                snow_depth: 0.2,
                snow_density: 250.,
                ..rock
            },
        ),
        (
            "dry sand",
            Column {
                soil: [0., 0.1, 0., 0.],
                moisture: 0.01,
                ..rock
            },
        ),
        (
            "damp sand",
            Column {
                soil: [0., 0.3, 0., 0.],
                moisture: 0.12,
                ..rock
            },
        ),
        (
            "mud",
            Column {
                soil: [0., 0., 0.05, 0.25],
                moisture: 0.6,
                ..rock
            },
        ),
    ];
    for (name, ground) in grounds {
        let walked = Walked::over(ground);
        let [heel, arch, ball] =
            [[-0.125, -0.08], [-0.06, -0.03], [0.03, 0.08]].map(|part| walked.under(part));
        let sunk = walked.mean(|s| s.sunk);
        match name {
            "dry sand" => {
                bench
                    .near("depth of the heel in dry sand", "cm", 100. * heel, 2.7, 1.0)
                    .gap("both halves of the sole press alike, real toes dig deeper than the heel");
                bench.near(
                    "depth of the toes in dry sand",
                    "cm",
                    100. * walked.under([0.09, 0.13]),
                    4.3,
                    1.4,
                );
            }
            "snow" => {
                let hole = 20. * (1. - 250. / 1186.);
                bench
                    .near(
                        "depth of the ball in 20 cm of snow",
                        "cm",
                        100. * ball,
                        hole,
                        0.18 * hole,
                    )
                    .gap("1D snow compaction lacks lateral shear and oxel-walker/footing.rs uses tyre width 0.34 m instead of boot width");
            }
            _ => {}
        }
        // A groove of 4 mm covers half of the sole.
        bench
            .near(
                &format!("ball in {name}, off from the boot"),
                "mm",
                1000. * (ball - sunk),
                0.,
                5.,
            )
            .must();
        if name != "dry sand" {
            // The boot has it 11 mm higher, and heel and toes sink one after the other.
            bench
                .near(
                    &format!("arch in {name}, over the ball"),
                    "mm",
                    1000. * (ball - arch),
                    11.,
                    5.,
                )
                .must();
            // The boot is 304 mm long, 104 mm wide at the ball and 78 at the heel.
            // Its tip is turned up by 20 mm, and walls lean out a little.
            bench
                .within(
                    &format!("length in {name}"),
                    "mm",
                    1000. * walked.wide(|v| [v, 0.]),
                    260.0..=315.,
                )
                .must();
            bench
                .within(
                    &format!("width at the ball in {name}"),
                    "mm",
                    1000. * walked.wide(|v| [0.07, v]),
                    95.0..=120.,
                )
                .must()
                .gap = (name == "snow").then_some(
                "oxel-ground/imprint/stamp.rs soft edges plus shallower boot-width snow compaction (oxel-walker/footing.rs) widen the half-depth print to 139 mm",
            );
            bench
                .within(
                    &format!("width at the heel in {name}"),
                    "mm",
                    1000. * walked.wide(|v| [-0.085, v]),
                    70.0..=98.,
                )
                .must();
        }
        // Ground that nothing touched, although its cell went down with the rest. What
        // was pressed aside may stand there, and nobody has measured how high.
        let beside = walked.mean(|s| {
            [0.10, -0.10]
                .map(|x| walked.deep(s, -0.03, x))
                .iter()
                .sum::<f64>()
                / 2.
        });
        bench
            .within(
                &format!("ground 6 cm beside the boot in {name}, over its depth"),
                "1",
                beside / ball,
                -0.5..=0.1,
            )
            .must();
        let line = (-100..=100).map(|i| f64::from(i) * 0.002);
        let last = walked.soles.last().expect("somebody walked");
        bench.curve(
            &format!("along a boot in {name}"),
            ["along m", "height m"],
            line.clone().map(|z| [z, -walked.deep(last, z, 0.)]),
        );
        bench.curve(
            &format!("across a boot in {name}"),
            ["across m", "height m"],
            line.map(|x| [x, -walked.deep(last, 0.07, x)]),
        );
    }
}
/// Half of the sides of a crate, m, and how it is turned.
const CRATE: [f64; 3] = [0.2, 0.15, 0.3];
const TURNED: f64 = 0.4;
/// A crate of 36 kg is let go over a box of ground, comes to rest and is lifted
/// off. Its sides cut the cells at any angle.
fn crates(bench: &mut Bench) {
    let rock = Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let grounds = [
        (
            "snow",
            Column {
                snow_depth: 0.2,
                snow_density: 120.,
                ..rock
            },
        ),
        (
            "dry sand",
            Column {
                soil: [0., 0.2, 0., 0.],
                moisture: 0.01,
                ..rock
            },
        ),
        (
            "mud",
            Column {
                soil: [0., 0., 0.05, 0.25],
                moisture: 0.6,
                ..rock
            },
        ),
    ];
    for (name, ground) in grounds {
        let mut world = Domain::new_box(move |_: [f64; 2]| ground, [[-HALF; 2], [HALF; 2]]);
        let level = world.sample(MIDDLE).height;
        let bodies = Bodies::join(&mut world);
        let start = Location::new(0., level + CRATE[1] + 0.25, 0.);
        let solid = Solid::new(Shape::Cuboid { half: CRATE }, 250.);
        let body = bodies.add(
            &mut world,
            solid,
            Pose::at(start).turned([0., 1., 0.], TURNED),
        );
        for _ in 0..ticks(2.5) {
            world.step_empty(tick(), MIDDLE);
        }
        let stood = bodies.pose(&world, body).expect("nothing took it away").at;
        bodies.remove(&mut world, body);
        let sunk = level + CRATE[1] - stood.local[1];
        let (x, z) = TURNED.sin_cos();
        let deep = |ahead: f64, aside: f64| {
            let at = Location {
                chart: 0,
                cell: stood.cell,
                local: [stood.local[0], 0., stood.local[2]],
            };
            let at = at.translated([ahead * x + aside * z, 0., ahead * z - aside * x]);
            level - world.sample(at).height - world.imprints().relief(at)
        };
        let spots = (-10..=10)
            .flat_map(|i| (-6..=6).map(move |k| [f64::from(i) * 0.027, f64::from(k) * 0.028]));
        let under: Vec<f64> = spots.map(|[a, b]| deep(a, b)).collect();
        let mean = under.iter().sum::<f64>() / under.len() as f64;
        let worst = under.iter().map(|d| (d - mean).abs()).fold(0., f64::max);
        let wide = |line: &dyn Fn(f64) -> [f64; 2]| {
            let inside = (-250..=250)
                .map(|i| line(f64::from(i) * 0.002))
                .filter(|[a, b]| deep(*a, *b) > 0.5 * mean);
            inside.count() as f64 * 0.002
        };
        bench
            .within(
                &format!("crate in {name}, how deep"),
                "mm",
                1000. * mean,
                3.0..=200.,
            )
            .must();
        bench
            .near(
                &format!("ground under the crate in {name}, off from it"),
                "mm",
                1000. * (mean - sunk),
                0.,
                5.,
            )
            .must();
        bench
            .within(
                &format!("steps in it in {name}"),
                "mm",
                1000. * worst,
                0.0..=4.,
            )
            .must();
        // Walls lean out a little.
        bench
            .near(
                &format!("length in {name}"),
                "mm",
                1000. * wide(&|v| [v, 0.]),
                2000. * CRATE[2],
                25.,
            )
            .must();
        bench
            .near(
                &format!("width in {name}"),
                "mm",
                1000. * wide(&|v| [0., v]),
                2000. * CRATE[0],
                25.,
            )
            .must();
        let beside = [
            [CRATE[2] + 0.07, 0.],
            [-CRATE[2] - 0.07, 0.],
            [0., CRATE[0] + 0.07],
            [0., -CRATE[0] - 0.07],
        ];
        let beside = beside.iter().map(|[a, b]| deep(*a, *b)).sum::<f64>() / 4.;
        bench
            .within(
                &format!("ground 7 cm beside it in {name}, over its depth"),
                "1",
                beside / mean,
                -0.35..=0.12,
            )
            .must();
        bench.curve(
            &format!("across a crate in {name}"),
            ["across m", "height m"],
            (-60..=60)
                .map(|i| f64::from(i) * 0.005)
                .map(|v| [v, -deep(0., v)]),
        );
    }
}
/// The pad presses its own tread into snow, once with clean lugs and once with
/// snow between them, as every tyre has after a few turns.
fn tread_in_snow(bench: &mut Bench) {
    let lugs = |density: f64, stuck: f64| {
        let snow = Column {
            hardness: 1.,
            joints: 0.,
            snow_depth: 0.2,
            snow_density: density,
            ..Column::default()
        };
        let mut bed = Bed::new(move |_: [f64; 2]| snow);
        for cell in &mut bed.pad.cells {
            cell.depth_m = (stuck * f64::from(cell.recess_m)) as f32;
            cell.snow_density = 300.;
            cell.snow_kg = f64::from(cell.depth_m) * 300. * Tread::BIN_AREA_M2;
        }
        bed.pad.revision += 1;
        bed.pad.sector_revision.fill(bed.pad.revision);
        bed.press(0.);
        let line: Vec<f64> = [-0.06, 0., 0.06]
            .iter()
            .flat_map(|x| line(&bed.world, *x))
            .map(|p| p[1])
            .collect();
        let (low, high) = line
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), &h| (a.min(h), b.max(h)));
        1000. * (high - low)
    };
    let high = 1000. * oxel_vehicle::TyreKind::default().tread().0;
    let fresh = lugs(120., 0.);
    bench
        .near("lugs in fresh snow", "mm", fresh, high, 2.)
        .must();
    bench
        .near(
            "the same with snow between the lugs",
            "mm",
            lugs(120., 1.),
            fresh,
            0.5,
        )
        .must();
    // A plate sank by 7 mm before snow of 450 kg/m³ broke, and by 17 mm on 300.
    // That line gives 4 mm for the 570 to which the pad packs it here.
    bench
        .within("lugs in snow of 450 kg/m³", "mm", lugs(450., 0.), 3.0..=7.)
        .must();
}
/// The person of [`boots`] on a garden path: damp dirt, and gravel before and after a
/// roller went over it.
fn dirt_and_gravel(bench: &mut Bench) {
    let bed = |soil: [f64; 4], compaction: f64, moisture: f64| Column {
        soil,
        compaction,
        moisture,
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    // Depth of the print in cm.
    for (name, ground, deep) in [
        ("damp dirt", bed([0., 0., 0.3, 0.], 0.5, 0.25), 0.2..=1.5),
        ("loose gravel", bed([0.3, 0., 0., 0.], 0., 0.02), 0.5..=1.5),
        (
            "compacted gravel",
            bed([0.3, 0., 0., 0.], 0.8, 0.02),
            0. ..=0.5,
        ),
    ] {
        let walked = Walked::over(ground);
        let ball = walked.under([0.03, 0.08]);
        bench
            .within(
                &format!("depth of the ball in {name}"),
                "cm",
                100. * ball,
                deep.clone(),
            )
            .assumed();
        if name == "damp dirt" {
            let heel = walked.under([-0.125, -0.08]);
            bench
                .within(
                    &format!("depth of the heel in {name}"),
                    "cm",
                    100. * heel,
                    deep,
                )
                .assumed()
                .gap("the short heel of the work boot leaves 1.3 mm in firm damp dirt, and nobody has measured a real one");
        }
        bench
            .near(
                &format!("ball in {name}, off from the boot"),
                "mm",
                1000. * (ball - walked.mean(|s| s.sunk)),
                0.,
                5.,
            )
            .must();
    }
}
