//! Plates, rollers and tyres on snow.
use super::{FRESH, Plate, Snow, known, taken};
use crate::{Bench, tick, ticks};
use oxel_ground::Location;
use oxel_soil::snow::{broken, grown};
use oxel_systems::ground::{Ground, Surface};
use oxel_vehicle::{Controls, Road, Vehicle};

/// Why rows of a table miss.
const DEPTH: Option<&str> =
    Some("a deeper bed packed denser under the same tyre, here depth does not count");
const ASIDE: Option<&str> =
    Some("the first axle already squeezes aside what took a real truck two");
const DENSE: Option<&str> =
    Some("monotonic KNEADS in oxel-soil/snow/press.rs extrapolates Abele and Gow too densely");
const CELLS: Option<&str> = Some("ruts come out deeper with cells of 70 mm than of 140");
const TOP: Option<&str> = Some("all snow that breaks packs as hard as that right under the plate");
const WARM: Option<&str> =
    Some("packing knows no temperature, so warm snow packs no better than cold");
const WORK: Option<&str> =
    Some("a wheel pays for pressing snow as in a cylinder, real ones paid less");
const SOFT: Option<&str> =
    Some("a soft tyre gets neither wider nor longer, so it meets no more snow");
const GRIP: Option<&str> = Some(
    "oxel-vehicle/rigid/contact.rs adds fixed 0.04 snow rolling drag on top of compaction work",
);

/// Fresh snow from the sky, shaved level in a cylinder and pressed by a testing
/// machine at 0.027 to 27 cm/s, 0 to -40 °C. How dense a pressure makes it
/// depends on how dense it was. Neither the speed nor, below 0.5 g/cm³, the
/// temperature mattered. A tyre presses with 100 to 250 kPa, a boot with 20 to 40.
///
/// Values at 100 kPa and 1 MPa are in the text, at 10 kPa read off the lines of
/// both speeds. The spread covers the points around the lines. The row of 300
/// kg/m³ is their line drawn on beyond the last sample of 270. The law is fitted
/// to their snow of 90 to 130 kg/m³, and the rows of 200 and 300 were kept aside.
pub fn pressure_density(bench: &mut Bench) {
    for (density, kilopascals, measured, spread) in [
        (100., 10., 150., 25.),
        (100., 100., 300., 40.),
        (100., 1000., 500., 60.),
        (200., 10., 255., 45.),
        (200., 100., 400., 50.),
        (200., 1000., 600., 60.),
        (300., 100., 500., 60.),
    ] {
        let snow = Snow {
            depth: 0.1,
            density,
            celsius: -10.,
            ..FRESH
        };
        let mut sample = snow.sample();
        sample.press(1e3 * kilopascals, 1.);
        let got = sample.density();
        let what = format!("{density} kg/m3 pressed with {kilopascals} kPa");
        let reading = bench.near(&what, "kg/m3", got, measured, spread);
        if density == 100. {
            reading.fitted();
        }
    }
}

/// Military trucks rolled over a level field of undisturbed snow, and somebody
/// measured the rut and cut snow out of its bottom behind each axle. The
/// pressure is that of the tyre in contact. Rows are the HMMWV with its front
/// and then its rear axle, and the first axles of the HEMTT.
///
/// Nothing is fitted to these rows. Alike ones scatter by 1.5 cm and 0.04.
///
/// Depth times density says how much snow is left in a rut. In 13 to 15 cm that
/// is nine tenths of what lay there, in 24 cm only half. The rest went aside. The
/// heavier truck left as little on 20 cm as the law says only with its second axle.
pub fn ruts_of_trucks(bench: &mut Bench) {
    /// kPa, rut in m and density in it, each with its gap.
    type Axle = (f64, [f64; 2], [Option<&'static str>; 2]);
    type Row = (&'static str, f64, f64, &'static [Axle]);
    const NOT_CUT: f64 = f64::NAN;
    const ROWS: &[Row] = &[
        (
            "HMMWV",
            0.15,
            200.,
            &[
                (101.8, [0.08, 380.], [None; 2]),
                (123.3, [0.08, 480.], [None; 2]),
            ],
        ),
        (
            "HMMWV",
            0.195,
            200.,
            &[
                (101.8, [0.119, 470.], [None; 2]),
                (123.3, [0.138, 500.], [None; 2]),
            ],
        ),
        (
            "HMMWV",
            0.235,
            200.,
            &[
                (101.8, [0.191, 535.], [DEPTH; 2]),
                (123.3, [0.21, NOT_CUT], [DEPTH; 2]),
            ],
        ),
        (
            "HMMWV",
            0.13,
            120.,
            &[
                (101.8, [0.09, 320.], [None; 2]),
                (123.3, [0.085, 410.], [None; 2]),
            ],
        ),
        (
            "HEMTT",
            0.2,
            250.,
            &[
                (233., [0.124, 490.], [ASIDE, None]),
                (230., [0.169, 440.], [None, DENSE]),
            ],
        ),
        ("HEMTT", 0.12, 120., &[(177., [0.105, 300.], [None, DENSE])]),
    ];
    for &(truck, depth, density, axles) in ROWS {
        let mut world = Snow {
            depth,
            density,
            celsius: -5.,
            ..FRESH
        }
        .field(1.);
        for (axle, &(kilopascals, [rut, packed], gaps)) in axles.iter().enumerate() {
            let tyre = Plate {
                length: 0.3,
                width: 0.35,
                pascals: 1e3 * kilopascals,
            };
            tyre.roll(&mut world, 1.4);
            let middle = world.sample(Location::ZERO);
            let which = format!(
                "{truck} {} on {:.1} cm of {density}",
                axle + 1,
                100. * depth
            );
            let sunk = bench.near(&format!("{which}, rut"), "m", -middle.height, rut, 0.02);
            known(sunk, gaps[0]);
            if packed > 0. {
                let left = bench.near(
                    &format!("{which}, density"),
                    "kg/m3",
                    middle.snow_density,
                    packed,
                    60.,
                );
                known(left, gaps[1]);
            }
        }
    }
}

/// A Jeep Cherokee of 2.5 t, the closest here to the pickup, on new and settled
/// snow with three widths of tyre: all-season tyres of 26 cm, low ones of 27 cm
/// and spare wheels of 16 cm. The rig lets both axles pass, which the report does
/// not say. Trucks on alike snow of the same days differ by up to 3 cm.
///
/// The car sinks through four fifths of the depth, in settled snow too. The
/// pressure is the load of a wheel over its area on hard ground, so the real one
/// is lower. The narrow wheel is as wide as two cells. The strength with which packed
/// snow resists being squeezed aside is fitted to these nine. The trucks above were
/// kept aside.
pub fn ruts_of_a_light_car(bench: &mut Bench) {
    const WHEEL: f64 = 6174.;
    // Name, length and width of the contact in m, and its area in m².
    const WIDE: (&str, [f64; 3]) = ("26 cm tyre", [0.251, 0.26, 0.0412]);
    const LOW: (&str, [f64; 3]) = ("27 cm tyre", [0.164, 0.274, 0.0319]);
    const NARROW: (&str, [f64; 3]) = ("16 cm tyre", [0.187, 0.156, 0.0204]);
    for ((tyre, [length, width, area]), centimetres, density, rut, gap) in [
        (WIDE, 7.5, 90., 0.06, None),
        (WIDE, 12., 110., 0.1, None),
        (WIDE, 20., 120., 0.17, None),
        (WIDE, 20., 150., 0.165, None),
        (WIDE, 18., 200., 0.165, None),
        (LOW, 19., 120., 0.145, CELLS),
        (LOW, 16.5, 240., 0.13, None),
        (NARROW, 12., 110., 0.11, None),
        (NARROW, 17., 120., 0.16, None),
    ] {
        let mut world = Snow {
            depth: 0.01 * centimetres,
            density,
            celsius: -5.,
            ..FRESH
        }
        .field(1.);
        let tyre_on_snow = Plate {
            length,
            width,
            pascals: WHEEL / area,
        };
        (0..2).for_each(|_| tyre_on_snow.roll(&mut world, 1.4));
        let got = -world.sample(Location::ZERO).height;
        let what = format!("{tyre} on {centimetres} cm of {density}");
        known(bench.near(&what, "m", got, rut, 0.02).fitted(), gap);
    }
}

/// Snow of -12 °C that had been milled and left to bond for three weeks or more
/// carries a plate until it collapses. The plates were 10 to 25 cm wide, the
/// blocks deep. Read off the figure, where the points scatter by a third.
///
/// The densities are those of a snow drift and of a rolled track. New snow of
/// the same density gives way at once, so a law without age sinks a truck into
/// a track of last week.
pub fn old_snow(bench: &mut Bench) {
    for (density, kilopascals, sinks, spread) in [
        (300., 40., 0.009, 0.005),
        (380., 103., 0.006, 0.003),
        (440., 200., 0.004, 0.003),
    ] {
        let mut world = Snow {
            depth: 0.6,
            density,
            celsius: -12.,
            bond: 1.,
            ..FRESH
        }
        .field(0.9);
        let plate = Plate {
            length: 0.25,
            width: 0.25,
            pascals: 1e3 * kilopascals,
        };
        plate.stand(&mut world, 1.);
        let what = format!("{density} kg/m3 under {kilopascals} kPa sinks");
        let got = taken(&world, 0.9) / (plate.length * plate.width);
        bench.near(&what, "m", got, sinks, spread);
    }
}

/// A round plate of 18 cm pressed with 358 kPa for 15 minutes on snow of 310 to
/// 370 kg/m³ that had bonded for 8 days at -5 °C. Its surface sank 4.5 cm. Rods
/// in the snow showed that it moved by less than 2.5 mm from 32 cm down. So what
/// lies deeper is not packed, and does not add to a rut.
///
/// The second reading follows from that: the same plate on 0.6 m and on 1.5 m
/// must sink alike. The first is too deep because the law packs all that breaks
/// down as much as the top, where the load has not spread yet.
pub fn packed_zone(bench: &mut Bench) {
    let sinks = |depth: f64| {
        let mut world = Snow {
            depth,
            density: 340.,
            celsius: -5.,
            bond: grown(broken(), 8. * 86_400., -5.),
            ..FRESH
        }
        .field(0.9);
        let plate = Plate {
            length: 0.158,
            width: 0.158,
            pascals: 358e3,
        };
        plate.stand(&mut world, 1.);
        // A plate as small as a cell spreads over several of them.
        taken(&world, 0.9) / (plate.length * plate.width)
    };
    let [shallow, deep] = [sinks(0.6), sinks(1.5)];
    known(
        bench.near("18 cm plate on 1.5 m of snow", "m", deep, 0.045, 0.015),
        TOP,
    );
    bench.near("sinks in 1.5 m over 0.6 m", "", deep / shallow, 1., 0.12);
}

/// A roller went ten times over snow of 210 kg/m³ at -14 °C. The first pass
/// packs most, and each of the next ones less. The paper gives no pressure, so
/// the rig uses the one that gives the first pass, and what each further pass
/// adds is fitted to the others. Read off the curve.
pub fn passes_of_a_roller(bench: &mut Bench) {
    let mut track = Snow {
        depth: 0.3,
        density: 210.,
        celsius: -14.,
        ..FRESH
    }
    .sample();
    let mut curve = vec![];
    for pass in 1..=10 {
        track.roll(31.4e3);
        curve.push([f64::from(pass), track.density()]);
        let measured = match pass {
            1 => 375.,
            2 => 400.,
            5 => 420.,
            10 => 445.,
            _ => continue,
        };
        let what = format!("after pass {pass}");
        bench
            .near(&what, "kg/m3", track.density(), measured, 20.)
            .fitted();
    }
    bench.curve("density by pass", ["pass", "kg/m3"], curve);
}

/// The same heavy float went over snow of 200 kg/m³ at -3.5 and at -15 °C. Warm
/// snow packed to 430 kg/m³ at once and cold snow to 350, which took ten passes
/// to reach 430. The pressure is unknown again and fitted to the first pass in
/// the cold. Values from the text and the figure.
pub fn warmth_and_packing(bench: &mut Bench) {
    for (celsius, first, tenth, gap) in [(-15., 350., 435., None), (-3.5, 430., 585., WARM)] {
        let mut track = Snow {
            depth: 0.3,
            density: 200.,
            celsius,
            ..FRESH
        }
        .sample();
        let mut passes = |n: usize| {
            (0..n).for_each(|_| track.roll(24.4e3));
            track.density()
        };
        let [once, often] = [passes(1), passes(9)];
        let what = format!("{celsius} C, one pass");
        let reading = bench.near(&what, "kg/m3", once, first, 25.);
        if gap.is_none() {
            reading.fitted();
        }
        known(reading, gap);
        let what = format!("{celsius} C, ten passes");
        known(bench.near(&what, "kg/m3", often, tenth, 25.), gap);
    }
}

/// What the snow in front of a free wheel costs, as a share of its load of 6174
/// N. The tyre was 27 cm wide with 103 or 170 kPa in it. Every row is one day
/// at one place. Shallow rows scatter by a hundredth, deep ones by a fifth.
///
/// A softer tyre met a quarter more in the deep snow, though it sinks less,
/// because it also got wider and longer. The engine takes the work of pressing
/// the snow down under a tyre of one width, so there it is the other way round. That
/// work is twice what light, shallow snow took here. In a cylinder, where the law
/// comes from, 170 kPa on 75 kg/m³ do take that much.
pub fn rolling_resistance(bench: &mut Bench) {
    const LOAD: f64 = 6174.;
    const WIDTH: f64 = 0.27;
    let mut softer = 0.;
    for (density, depth, celsius, measured, gaps) in [
        (60., 0.035, -5., [0.014, 0.023], [WORK, None]),
        (160., 0.07, -5., [0.005, 0.019], [WORK; 2]),
        (75., 0.12, -5., [0.019, 0.028], [WORK; 2]),
        (250., 0.22, -7., [0.116, 0.129], [WORK, None]),
        (230., 0.22, -16., [0.115, 0.161], [WORK, SOFT]),
        (220., 0.31, -8., [0.164, 0.192], [WORK, None]),
    ] {
        let snow = Snow {
            depth,
            density,
            celsius,
            ..FRESH
        }
        .sample();
        for ((kilopascals, measured), gap) in [170., 103.].into_iter().zip(measured).zip(gaps) {
            let [_, work] = snow.snow().gives(1e3 * kilopascals, WIDTH);
            let got = work * WIDTH / LOAD;
            let what = format!(
                "{:.0} cm of {density} kg/m3 at {kilopascals} kPa",
                100. * depth
            );
            let spread = 0.01 + 0.2 * measured;
            known(bench.near(&what, "", got, measured, spread), gap);
        }
        if depth > 0.2 {
            let at = |kilopascals: f64| snow.snow().gives(1e3 * kilopascals, WIDTH)[1];
            softer += at(103.) / at(170.) / 3.;
        }
    }
    let what = "103 over 170 kPa in deep snow";
    known(bench.near(what, "", softer, 1.23, 0.15), SOFT);
}

/// A level field that gives way under a tyre like the snow of the engine.
struct Level(oxel_soil::snow::Snow);

impl Ground for Level {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            snow_depth: self.0.depth,
            snow_density: self.0.density(),
            material: 5,
            ..Surface::default()
        }
    }
    fn loaded(&self, _: f64, _: f64, pressure: f64, width: f64) -> f64 {
        -self.0.gives(pressure, width)[0]
    }
}
impl Road for Level {
    fn loading(&self, _: f64, _: f64, pressure: f64, width: f64) -> f64 {
        self.0.gives(pressure, width)[1]
    }
}

/// Most net pull a driven tyre finds, as a share of its load: what it pushes off
/// less what the snow in front of it costs. The measuring car had all-season
/// tyres of 27 cm with 103 or 170 kPa and spun one wheel up. A value is the mean
/// of the highest 15 % and of both pressures, which were up to 0.05 apart. Here
/// all four wheels of the pickup spin up from a stand.
#[expect(
    clippy::approx_constant,
    reason = "measured traction ratio 0.318, not 1/pi"
)]
pub fn pull_of_a_tyre(bench: &mut Bench) {
    for (density, depth, celsius, measured, gap) in [
        (550., 0.05, -2., 0.419, GRIP),
        (160., 0.07, -5., 0.363, None),
        (75., 0.12, -5., 0.318, None),
        (220., 0.31, -8., 0.212, None),
    ] {
        let snow = Snow {
            depth,
            density,
            celsius,
            ..FRESH
        };
        let mut field = Level(snow.sample().snow());
        let mut truck = Vehicle::spawn(0., 0., 0., &field);
        let spin = Controls {
            throttle: 1.,
            low_gear: true,
            diff_lock: true,
            four_wheel_drive: true,
            ..Default::default()
        };
        (0..ticks(1.)).for_each(|_| truck.step(tick(), Controls::default(), &mut field));
        let mut pulls: Vec<f64> = (0..ticks(3.))
            .map(|_| {
                truck.step(tick(), spin, &mut field);
                let [pull, load] = truck.wheels.iter().fold([0.; 2], |[a, b], w| {
                    [a + w.tractive_force, b + w.normal_load]
                });
                pull / load.max(1.)
            })
            .collect();
        pulls.sort_by(f64::total_cmp);
        let highest = &pulls[pulls.len() * 85 / 100..];
        let got = highest.iter().sum::<f64>() / highest.len() as f64;
        let what = format!("{:.0} cm of {density} kg/m3", 100. * depth);
        known(bench.near(&what, "", got, measured, 0.06), gap);
    }
}
