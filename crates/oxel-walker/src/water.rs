//! A body in water: lift, drag and swimming.
use oxel_systems::math::*;

/// Density of a person with half-full lungs and wet clothes, kg/m³.
pub const DENSITY: f64 = 985.;
pub(crate) const WATER: f64 = 1000.;

/// Volume of an upright person below a height over the soles, as a share of all.
/// Heights are for 1.78 m: legs 34 %, trunk and arms 58 %, neck and head 8 %.
pub fn sunk(level: f64) -> f64 {
    const AT: [[f64; 2]; 7] = [
        [0., 0.],
        [0.1, 0.02],
        [0.5, 0.12],
        [0.9, 0.34],
        [1.45, 0.90],
        [1.55, 0.925],
        [1.78, 1.],
    ];
    let i = AT
        .iter()
        .rposition(|p| level >= p[0])
        .unwrap_or(0)
        .min(AT.len() - 2);
    let ([a, u], [b, v]) = (AT[i], AT[i + 1]);
    (u + (v - u) * (level - a) / (b - a)).clamp(0., 1.)
}
/// Area that an upright person turns to a current, up to a height over the soles.
pub fn front(level: f64) -> f64 {
    // Two legs in trousers, 0.4 m together (Jonkman and Penning-Rowsell 2008
    // give 0.4 to 0.5 m), then the trunk with the arms.
    let l = level.clamp(0., 1.75);
    0.40 * l.min(0.85) + 0.45 * (l - 0.85).max(0.)
}
/// Drag coefficient of that area. Cylinders of this size at these speeds.
pub const DRAG: f64 = 1.1;
/// Drag of somebody who swims flat in a swimsuit is this times speed squared,
/// N s²/m²: 28.9 +- 5.1 N at 1 m/s for men (Toussaint et al. 1988).
pub const GLIDE: f64 = 28.9;
/// How much more it is in outdoor clothes. Men who chose a pace for an hour went
/// at 0.4 instead of 0.5 m/s with the same oxygen (Barwood et al. 2016), which is
/// the square of that ratio for the same push.
pub const CLOTHES: f64 = 1.56;

pub fn drag(area: f64, flow: Vec3) -> Vec3 {
    scale(flow, 0.5 * WATER * DRAG * area * norm(flow))
}
pub fn lift(mass: f64, share: f64, gravity: f64) -> f64 {
    mass / DENSITY * WATER * share * gravity
}
/// The fastest that a body, which weighs `all` with its load, wades through water of this
/// depth: it leans against the drag, 0.2 m before its feet, and the water carries a part
/// of it. That gives 1.8, 1.1 and 0.6 m/s in 0.6, 0.9 and 1.2 m. The fastest of 188 adults
/// made 1.49 and 1.08 m/s in the first two (Li et al. 2026, Acta Polytech CTU Proc 57,
/// table 1).
pub fn wade(body: f64, all: f64, depth: f64, gravity: f64) -> f64 {
    const LEANS: f64 = 0.2;
    if depth <= 0. {
        return f64::INFINITY;
    }
    let level = depth.min(1.78);
    let stands = (all * gravity - lift(body, sunk(level), gravity)).max(0.);
    (LEANS * stands / (0.25 * WATER * DRAG * level * front(level))).sqrt()
}
