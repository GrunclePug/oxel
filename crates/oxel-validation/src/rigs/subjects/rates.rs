//! The same drive at 15 to 240 ticks a second, and with the number of ticks changing
//! on the way as the game does it on a slow moment. What the wheels dig, throw and stir
//! up may not depend on it. These rigs compare the engine with itself, so they choose
//! their own ticks and `--step` changes nothing here.
use crate::{Bench, Rig};
use oxel_ground::{Column, Controls, Domain, Geology, Location, Material};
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
    firmness: 0.,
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
    strand: 0.,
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
/// puffs together would darken side by side, width how far one of them scatters, and
/// density the mass-weighted mean concentration (g/m³) of the summed Gaussian cloud
/// that the haze renderer draws: together with the grams in the air, those are what
/// anybody sees. How many puffs the cloud is split into depends on how tick lengths
/// fall across `FORMS_S` bins when adjacent puffs merge, which is invisible once
/// summed into the volume grid, so density replaces raw puff count here.
const WHAT: [(&str, &str, f64); 11] = [
    ("way", "m", 0.05),
    ("dug", "l", 0.05),
    ("soil flung", "kg", 0.05),
    ("snow flung", "kg", 0.05),
    ("dust", "g", 0.05),
    ("powder", "g", 0.05),
    ("pieces", "", 0.05),
    ("density", "g/m3", 0.05),
    ("in the air", "g", 0.05),
    ("shade", "m2", 0.05),
    ("width", "m", 0.05),
];

struct CloudPuff {
    at: [f64; 3],
    sigma: f64,
    grams: f64,
}

/// Exact overlap-invariant integral of squared dust concentration (g²/m³) for a sum of
/// 3D isotropic Gaussian puffs, matching the additive density grid in `haze_fill_cs`.
fn concentration_sq_integral(puffs: &mut [CloudPuff]) -> f64 {
    if puffs.is_empty() {
        return 0.;
    }
    puffs.sort_unstable_by(|a, b| a.at[0].total_cmp(&b.at[0]));
    let max_sigma = puffs.iter().map(|p| p.sigma).fold(0., f64::max);
    let mut sum = 0.;
    for (i, a) in puffs.iter().enumerate() {
        let s2 = 2. * a.sigma * a.sigma;
        sum += a.grams * a.grams / (std::f64::consts::TAU * s2).powf(1.5);
        let reach = 4. * (a.sigma + max_sigma);
        for b in &puffs[i + 1..] {
            let dx = b.at[0] - a.at[0];
            if dx > reach {
                break;
            }
            let s2 = a.sigma * a.sigma + b.sigma * b.sigma;
            let d2 = dx * dx + (b.at[1] - a.at[1]).powi(2) + (b.at[2] - a.at[2]).powi(2);
            if d2 < 18. * s2 {
                sum += 2. * a.grams * b.grams * (-0.5 * d2 / s2).exp()
                    / (std::f64::consts::TAU * s2).powf(1.5);
            }
        }
    }
    sum
}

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
fn run(ground: Column, full: f64, rate: impl Fn(f64) -> f64) -> [f64; WHAT.len()] {
    let mut world = Domain::new_with_pickup(Level(
        ground,
        if ground.snow_depth > 0. { -8. } else { 12. },
    ));
    let (mut time, mut way) = (0., 0.);
    let [mut hangs, mut shade, mut wide, mut dense] = [0.; 4];
    let total: f64 = PARTS.iter().sum();
    let mut puffs = Vec::new();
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
                full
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
        puffs.clear();
        let share = dt / total;
        for p in world.particles().iter().filter(|p| p.haze) {
            let vol = (4. / 3. * std::f64::consts::PI) * f64::from(p.radius).powi(3);
            let m3 = vol * share;
            let m2 = 1.5 * m3 / f64::from(p.drop_diameter);
            let rho = if p.material == Material::Snow {
                917.
            } else {
                2650.
            };
            let grams = 1e3 * vol * rho;
            hangs += grams * share;
            shade += m2;
            wide += m2 * f64::from(p.scatter);
            let sigma = f64::from(p.scatter);
            if sigma > 0. && grams > 0. {
                puffs.push(CloudPuff {
                    at: p.position.relative_to(Location::ZERO),
                    sigma,
                    grams,
                });
            }
        }
        dense += concentration_sq_integral(&mut puffs) * share;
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
        dense / hangs.max(1e-9),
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

/// Two drives that differ by a hair in the throttle leave clouds 3 % apart, at any tick
/// length. So each tick length drives this often, and the means are compared.
const STARTS: usize = 4;

fn drive(bench: &mut Bench, ground: Column) {
    // One start after the other: six of these worlds at once fill enough memory.
    let all = std::array::from_fn::<_, STARTS, _>(|n| {
        let full = 1. - 0.004 * n as f64;
        (0..=RATES.len())
            .into_par_iter()
            .map(|i| match RATES.get(i) {
                Some(&rate) => run(ground, full, |_| rate),
                None => run(ground, full, falters),
            })
            .collect::<Vec<_>>()
    });
    let head: String = RATES.iter().map(|r| format!("{r:>10}")).collect();
    println!("{:<14}{head}{:>10}", "ticks a second", "60-15-60");
    for (k, (what, unit, by)) in WHAT.iter().enumerate() {
        // The mean of each tick length, and the square of its standard error over the mean.
        let means: Vec<_> = (0..=RATES.len())
            .map(|i| {
                let n = STARTS as f64;
                let got = all.each_ref().map(|drives| drives[i][k]);
                let mean = got.iter().sum::<f64>() / n;
                let off: f64 = got.iter().map(|v| (v - mean).powi(2)).sum();
                (mean, off / (n - 1.) / n / mean.powi(2).max(1e-18))
            })
            .collect();
        let row: String = means
            .iter()
            .map(|(mean, _)| format!("{:>10}", crate::rigs::short(*mean)))
            .collect();
        println!("{:<14}{row} {unit}", what);
        let (usual, doubt) = means[RATES.len() - 1];
        if usual == 0. {
            continue;
        }
        for (i, (got, unsure)) in means
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != RATES.len() - 1)
        {
            let name = RATES
                .get(i)
                .map_or("60, then 15".into(), |r| format!("{r}"));
            // What these few drives cannot tell from chance is no fault.
            let by = by + 2. * (doubt + unsure).sqrt();
            bench
                .within(
                    &format!("{what} at {name}/s over that at 240/s"),
                    "",
                    got / usual,
                    1. - by..=1. + by,
                )
                .must();
        }
    }
}
