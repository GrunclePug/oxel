//! The same drive at 15 to 240 ticks a second, and with the number of ticks changing
//! on the way as the game does it on a slow moment. What the wheels dig, throw and stir
//! up may not depend on it. These rigs compare the engine with itself, so they choose
//! their own ticks and `--step` changes nothing here.
use crate::{Bench, Rig};
use oxel_ground::{Column, Controls, Domain, Geology, Material};
use rayon::prelude::*;

const SOURCE: &str = "Step-size invariance: results may not depend on the tick length.";
pub const RIGS: &[Rig] = &[
    Rig::new("rates/drive-on-sand", SOURCE, |b| drive(b, SAND)),
    Rig::new("rates/drive-on-snow", SOURCE, |b| drive(b, SNOW)),
    Rig::new("rates/drive-on-dirt", SOURCE, |b| drive(b, DIRT)),
];

const BARE: Column = Column {
    height: 0.,
    soil: [0.; 4],
    compaction: 0.,
    moisture: 0.,
    water_level: None,
    snow_depth: 0.,
    snow_density: 150.,
    snow_bond: 0.,
    snow_grain_mm: 0.3,
    snow_water: 0.,
    asphalt: 0.,
    turf: [0.; 4],
    crowns: 0.,
    hardness: 0.7,
    joints: 0.2,
    steepest: 0.,
};
const SAND: Column = Column {
    soil: [0., 0.5, 0., 0.],
    moisture: 0.02,
    ..BARE
};
/// New snow on frozen dirt.
pub(super) const SNOW: Column = Column {
    snow_depth: 0.25,
    snow_density: 120.,
    soil: [0., 0., 0.4, 0.],
    compaction: 0.8,
    moisture: 0.1,
    ..BARE
};
/// A track of dirt with some stones.
pub(super) const DIRT: Column = Column {
    soil: [0.08, 0., 0.32, 0.],
    compaction: 0.5,
    moisture: 0.02,
    ..BARE
};

/// Ticks a second. The last one is what the others are held to.
const RATES: [f64; 5] = [15., 30., 60., 144., 240.];
/// Seconds of the start, the curve and the brakes.
const PARTS: [f64; 3] = [3., 2., 1.6];

/// What a drive did, and how far it may be from the last of `RATES`. Shade is what all
/// puffs together would darken side by side, and width how far one of them scatters:
/// both and the grams are what anybody sees of a cloud. Of how many puffs it is made
/// depends on which of them just touch, so that is only looked at roughly.
const WHAT: [(&str, &str, f64); 11] = [
    ("way", "m", 0.05),
    ("dug", "l", 0.05),
    ("soil flung", "kg", 0.05),
    ("snow flung", "kg", 0.05),
    ("dust", "g", 0.05),
    ("powder", "g", 0.05),
    ("pieces", "", 0.05),
    ("puffs", "", 0.25),
    ("in the air", "g", 0.05),
    ("shade", "m2", 0.05),
    ("width", "m", 0.05),
];

/// Endless level ground, with the air in °C.
struct Level(Column, f64);
impl Geology for Level {
    fn column(&self, _: [i128; 2]) -> Column {
        self.0
    }
    fn temperature(&self) -> f64 {
        self.1
    }
}

/// `rate` says how many ticks a second there are at a time.
fn run(ground: Column, rate: impl Fn(f64) -> f64) -> [f64; WHAT.len()] {
    let mut world = Domain::new_with_pickup(Level(
        ground,
        if ground.snow_depth > 0. { -8. } else { 12. },
    ));
    let (mut time, mut way) = (0., 0.);
    let [mut hangs, mut shade, mut wide] = [0.; 3];
    let [start, curve, brake] = PARTS;
    while time < start + curve + brake - 1e-6 {
        let dt = 1. / rate(time);
        let past = |t: f64| time > t - 1e-6;
        let controls = Controls {
            throttle: if past(start + curve) {
                0.
            } else if past(start) {
                0.6
            } else {
                1.
            },
            steer: if past(start) && !past(start + curve) {
                0.6
            } else {
                0.
            },
            brake: past(start + curve),
            four_wheel_drive: true,
            ..Controls::default()
        };
        let from = world.pose().position;
        world.step(dt, controls);
        let [x, _, z] = world.pose().position.relative_to(from);
        (time, way) = (time + dt, way + x.hypot(z));
        // Means of what hangs in the air while the truck drives.
        for p in world.particles().iter().filter(|p| p.haze) {
            let m3 = 4.19 * f64::from(p.radius).powi(3) * dt / PARTS.iter().sum::<f64>();
            let m2 = 1.5 * m3 / f64::from(p.drop_diameter);
            hangs += 1e3
                * m3
                * if p.material == Material::Snow {
                    917.
                } else {
                    2650.
                };
            shade += m2;
            wide += m2 * f64::from(p.scatter);
        }
    }
    let d = world.diagnostics();
    let a = d.aloft;
    [
        way,
        1e3 * d.dug_m3,
        a.flung_kg[0],
        a.flung_kg[1],
        1e3 * a.hazed_kg[0],
        1e3 * a.hazed_kg[1],
        a.pieces as f64,
        a.puffs as f64,
        hangs,
        shade,
        wide / shade.max(1e-9),
    ]
}

/// Slow from the middle of the start to the middle of the curve.
fn falters(time: f64) -> f64 {
    match time {
        t if t < 1.6 - 1e-6 => 60.,
        t if t < 2.4 - 1e-6 => 30.,
        t if t < 4. - 1e-6 => 15.,
        _ => 60.,
    }
}

fn drive(bench: &mut Bench, ground: Column) {
    let all: Vec<_> = (0..=RATES.len())
        .into_par_iter()
        .map(|i| match RATES.get(i) {
            Some(&rate) => run(ground, |_| rate),
            None => run(ground, falters),
        })
        .collect();
    let head: String = RATES.iter().map(|r| format!("{r:>10}")).collect();
    println!("{:<14}{head}{:>10}", "ticks a second", "60-15-60");
    for (k, (what, unit, by)) in WHAT.iter().enumerate() {
        let row: String = all
            .iter()
            .map(|r| format!("{:>10}", crate::short(r[k])))
            .collect();
        println!("{:<14}{row} {unit}", what);
        let usual = all[RATES.len() - 1][k];
        if usual == 0. {
            continue;
        }
        for (i, got) in all
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != RATES.len() - 1)
        {
            let name = RATES
                .get(i)
                .map_or("60, then 15".into(), |r| format!("{r}"));
            let reading = bench
                .within(
                    &format!("{what} at {name}/s over that at 240/s"),
                    "",
                    got[k] / usual,
                    1. - by..=1. + by,
                )
                .must();
            let gap = match (
                ground.soil[1] > 0.,
                ground.snow_depth > 0.,
                *what,
                name.as_str(),
            ) {
                (true, false, "in the air", "15") => Some(
                    "at 15 steps a second 6 % more dust hangs in the air than at 240, instead of 5",
                ),
                (false, true, "way", "15") => {
                    Some("at 15 steps a second the pickup gets 10 % less far in snow than at 240")
                }
                (false, true, "snow flung", "15") => {
                    Some("at 15 steps a second wheels fling 17 % more snow than at 240")
                }
                (false, true, "pieces", "144") => {
                    Some("at 144 steps a second wheels throw 6 % more snow pieces than at 240")
                }
                _ => None,
            };
            reading.gap = gap;
        }
    }
}
