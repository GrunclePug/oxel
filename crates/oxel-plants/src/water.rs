//! Trunks in water: what a round section displaces, and how wood soaks.
use crate::math::*;

/// Submerged area and water line of a round section with its lowest point `deep` below.
pub fn section(d: f64, deep: f64) -> [f64; 2] {
    let r = 0.5 * d;
    let up = (deep - r).clamp(-r, r);
    let half = (r * r - up * up).max(0.).sqrt();
    [r * r * (PI - (up / r).acos()) + up * half, 2. * half]
}
/// Depth at which a section floats, over its diameter.
pub fn draught(density: f64) -> f64 {
    let sinks = |deep| section(1., deep)[0] < density / WATER * PI / 4.;
    let [low, high] = halve(0., 1., 50, sinks);
    0.5 * (low + high)
}

/// Time in which a trunk of 0.25 m takes up 63 % of its water, s (Häggblom 1982).
const SOAK: f64 = 544. * 86400.;
/// Seconds until a trunk is as heavy as water, longer with the square of its thickness. Not for
/// twigs below 0.1 m.
pub fn sinks_after(green: f64, basic: f64, d: f64) -> f64 {
    // Wood substance weighs 1530 kg/m³. The rest fills with water.
    let most = basic + WATER * (1. - basic / 1530.);
    SOAK * (d / 0.25).powi(2) * ((most - green) / (most - WATER)).max(1.).ln()
}
