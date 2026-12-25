//! Air in water: how fast a bubble rises, how flat it is, how it swings, and into
//! what sizes moving water breaks it.
//!
//! The water of a lake is never clean. What it carries coats a small bubble and
//! holds it back like a hard ball, so all of this is for contaminated water.
use crate::{SURFACE_TENSION, VISCOSITY, WATER_DENSITY};
use std::f64::consts::TAU;

use terrain_systems::GRAVITY as G;
/// Height over width of a spherical cap, whose edge lies 50 degrees from its top
/// (Davies and Taylor 1950). No bubble gets flatter.
const CAP: f64 = 0.24;
/// Reynolds number from which a ball swings from side to side (Wu and Gharib 1998).
const SWINGS: f64 = 157.;
/// The largest bubble that stays whole in still water, m.
pub const LARGEST: f64 = 0.073;
/// The radius at which the sizes in a breaking wave change their law, m, and the
/// least and the largest radius that were counted (Deane and Stokes 2002).
const HINZE: f64 = 1e-3;
const COUNTED: [f64; 2] = [1e-4, 1e-2];

/// Buoyancy over surface tension.
fn eotvos(diameter: f64) -> f64 {
    WATER_DENSITY * G * diameter * diameter / SURFACE_TENSION
}

/// Speed in m/s at which a single bubble rises through still water, by the
/// diameter in m of a ball with its volume (Tomiyama and others 1998, for
/// contaminated water). Small ones are hard balls, large ones caps.
pub fn rise(diameter: f64) -> f64 {
    if diameter.is_nan() || diameter <= 0. {
        return 0.;
    }
    let eo = eotvos(diameter);
    let weight = 4. / 3. * G * diameter;
    let flat = (weight / (8. / 3. * eo / (eo + 4.))).sqrt();
    // The drag of a hard ball at this speed over that of its buoyancy.
    let mut speed = flat.min(G * diameter * diameter / (18. * VISCOSITY));
    for _ in 0..12 {
        let re = speed * diameter / VISCOSITY;
        let drag = 24. / re * (1. + 0.15 * re.powf(0.687));
        speed = (speed * (weight / drag).sqrt()).sqrt();
    }
    speed.min(flat)
}

/// Height over width: 1 is a ball (Wellek, Agrawal and Skelland 1966).
pub fn flatness(diameter: f64) -> f64 {
    (1. / (1. + 0.163 * eotvos(diameter).powf(0.757))).max(CAP)
}

/// How a rising bubble swings about its way: turns per second, and how far to
/// each side in m. Zero for those that go straight, which are the smallest and
/// the caps. The frequency was measured up to 2 mm and is held at that number of
/// Strouhal above. The width is 1.6 diameters.
pub fn swing(diameter: f64) -> [f64; 2] {
    let speed = rise(diameter);
    let re = speed * diameter / VISCOSITY;
    if re < SWINGS {
        return [0.; 2];
    }
    let strouhal = (0.105 - 8.5 / re + 5.94e-5 * re).min(0.17);
    // Caps keep their course from a buoyancy of 40 on (Clift and others 1978).
    let calm = (1. - eotvos(diameter) / 40.).max(0.);
    let grown = ((re - SWINGS) / SWINGS).min(1.);
    [strouhal * speed / diameter, 1.6 * diameter * calm * grown]
}

/// Largest bubble in m that water with this much turbulence leaves whole, by the
/// power in W/kg that the turbulence takes (Hinze 1955).
pub fn whole(power: f64) -> f64 {
    let size = 0.725 * (SURFACE_TENSION / WATER_DENSITY).powf(0.6) * power.max(1e-9).powf(-0.4);
    size.min(LARGEST)
}

/// The diameter in m below which this share of the air of a plume lies. In a
/// breaking wave the count per size falls with the power -3/2 up to a radius of
/// 1 mm and with -10/3 above it (Deane and Stokes 2002), so most of the air is in
/// the few large bubbles.
pub fn broken(share: f64) -> f64 {
    let [least, most] = COUNTED;
    // Air below a radius in units of the density at 1 mm.
    let fine = |r: f64| (r / HINZE).powf(2.5) / 2.5;
    let coarse = |r: f64| 1.5 * ((r / HINZE).powf(2. / 3.) - 1.);
    let [bottom, knee] = [fine(least), fine(HINZE)];
    let at = bottom + share.clamp(0., 1.) * (knee - bottom + coarse(most));
    let radius = if at < knee {
        HINZE * (2.5 * at).powf(0.4)
    } else {
        HINZE * ((at - knee) / 1.5 + 1.).powf(1.5)
    };
    2. * radius
}
/// The share of the air of such a plume in bubbles below a diameter in m.
pub fn share_below(diameter: f64) -> f64 {
    let (mut low, mut high) = (0., 1.);
    for _ in 0..40 {
        let mid = 0.5 * (low + high);
        if broken(mid) < diameter {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// Volume in m³ and number per second of the bubbles that a pipe under water lets
/// go when gas leaves it at `flow` m³/s (Davidson and Schüler 1960).
pub fn from_pipe(flow: f64) -> [f64; 2] {
    if flow.is_nan() || flow <= 0. {
        return [0.; 2];
    }
    let volume = 1.138 * flow.powf(1.2) * G.powf(-0.6);
    [volume, flow / volume]
}

/// Phase in radians after `age` seconds of a swing that belongs to `id`.
pub fn phase(id: u32, frequency: f64, age: f64) -> f64 {
    TAU * (f64::from(id.wrapping_mul(0x9e37_79b9) >> 8) / 16_777_216. + frequency * age)
}
