//! What a bed gives to the water that runs over it below something that turns.
use crate::{DIAMETER, GRAIN_KG_M3, column::settling};

use oxel_systems::GRAVITY as G;
/// The speed of the water at a bed under a turning wheel is that of its rim over 1
/// plus the gap over this share of its radius. Fitted to the holes that a wheel of
/// 10 cm dug into fine sand at 0.47 to 0.78 m/s with 1 cm of water below it, down to
/// where the sand no longer moves (Ndoye and others, Wheel Erosion Test, HR
/// Wallingford).
const REACH: f64 = 0.374;
/// Shear on the bed over the density and the square of that speed, as elsewhere in
/// this crate. Sand then moves from 0.18 m/s on.
const SHEAR: f64 = crate::BED_DRAG_CF;
/// The stress in Pa from which sand of [`DIAMETER`] moves, as in the current.
const SAND: f64 = 0.168;
/// Dirt and mud come loose from this stress in Pa on, and by this many kg/m²/s for
/// each time it is exceeded: the bed of Capitol Lake, 51 samples with less than 40 %
/// of sand (USGS OFR 2008-1340, table 2). Single samples lie four times apart.
const MUD: (f64, f64) = (0.48, 0.0039);

/// Speed in m/s of the water at the bed, `gap` metres below a wheel of this radius
/// whose tread runs at `rim` m/s against the bed.
pub fn speed_on_bed(rim: f64, gap: f64, radius: f64) -> f64 {
    rim.abs() / (1. + gap.max(0.) / (REACH * radius))
}

/// Stress in Pa that soft mud bears, at a liquidity index of 2 (Wroth and Wood 1978).
/// Under more it no longer comes off as silt but in lumps (Winterwerp and van Kesteren
/// 2004), which fall back at once. Sand ends there too, by assumption: nobody
/// measured it below a wheel at more than 0.8 m/s.
const LUMPS: f64 = 17.;

/// Mass in kg that leaves a square metre of the bed in a second under water that runs
/// over it at this speed, for sand and for dirt or mud.
pub fn picked_up(speed: f64) -> [f64; 2] {
    let stress = (SHEAR * 1000. * speed * speed).min(LUMPS);
    let (from, rate) = MUD;
    [grains(stress, SAND), rate * (stress / from - 1.).max(0.)]
}
/// Mass in kg of sand that leaves a square metre in a second under a stress in Pa, where it
/// starts to move at `from`.
fn grains(stress: f64, from: f64) -> f64 {
    let d = DIAMETER[0];
    let relative = GRAIN_KG_M3 / 1000. - 1.;
    let over = (stress / from - 1.).max(0.);
    let size = d * (relative * G / 1e-12).cbrt();
    let shields = stress / (relative * 1000. * G * d);
    // van Rijn 1984, held back where the bed itself begins to move, van Rijn 2019.
    0.00033 * GRAIN_KG_M3 * (relative * G * d).sqrt() * size.powf(0.3) * over.powf(1.5)
        / shields.max(1.)
}

/// The stress in Pa from which gravel, sand, dirt and mud move, the last two as beds that
/// have lain for a while. Dirt has sand in it that holds together less.
pub(crate) const MOVES: [f64; 4] = [7.16, SAND, 0.25, MUD.0];
/// Mass in kg that water tears off a square metre of gravel, sand, dirt or mud in a second,
/// at most, by the stress on the bed in Pa. However little water runs there, it takes no more.
pub fn torn_off(stress: f64) -> [f64; 4] {
    let fines = |from: f64| MUD.1 * (stress / from - 1.).max(0.);
    let [gravel, sand, dirt, mud] = MOVES;
    [
        grains(stress, gravel),
        grains(stress, sand),
        fines(dirt),
        fines(mud),
    ]
}

/// Speed in m/s at which these amounts of [`DIAMETER`] sink together, a mean.
pub fn sinks(grains: [f64; 3]) -> f64 {
    let all: f64 = grains.iter().sum();
    let weighted = grains.iter().zip(settling()).map(|(v, speed)| v * speed);
    weighted.sum::<f64>() / all.max(f64::MIN_POSITIVE)
}
