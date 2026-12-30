//! A body in water: lift, drag and swimming.
use oxel_systems::{math::*, params};

params! {
    /// Hydrodynamic body properties for wading, buoyancy and swimming.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct WaterBody {
        /// Density of a person with half-full lungs and wet clothes.
        pub density: f64 = 985., "body density" [900.0..=1100., "kg/m³", 5.];
        /// Drag coefficient of upright legs and trunk in a current.
        pub drag: f64 = 1.1, "wading drag" [0.4..=2.5, "", 0.05];
        /// Flat swimming drag coefficient in a swimsuit (Toussaint et al. 1988).
        pub glide: f64 = 28.9, "swim glide drag" [10.0..=60.0, "N s²/m²", 0.5];
        /// Multiplier for outdoor clothes over a swimsuit (Barwood et al. 2016).
        pub clothes: f64 = 1.56, "clothes water drag" [1.0..=3.0, "", 0.02];
        /// Forward lean lever arm when wading into a current.
        pub lean: f64 = 0.2, "wading lean lever" [0.05..=0.5, "m", 0.02];
        /// Reference stature height for buoyancy and wading area.
        pub stature: f64 = 1.78, "reference stature" [1.4..=2.1, "m", 0.02];
    }
}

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
pub fn drag(area: f64, flow: Vec3) -> Vec3 {
    drag_with(area, flow, &WaterBody::default())
}
pub fn drag_with(area: f64, flow: Vec3, w: &WaterBody) -> Vec3 {
    scale(flow, 0.5 * WATER * w.drag * area * norm(flow))
}
pub fn lift(mass: f64, share: f64, gravity: f64) -> f64 {
    lift_with(mass, share, gravity, &WaterBody::default())
}
pub fn lift_with(mass: f64, share: f64, gravity: f64, w: &WaterBody) -> f64 {
    mass / w.density * WATER * share * gravity
}
/// The fastest that a body, which weighs `all` with its load, wades through water of this
/// depth: it leans against the drag, 0.2 m before its feet, and the water carries a part
/// of it. That gives 1.8, 1.1 and 0.6 m/s in 0.6, 0.9 and 1.2 m. The fastest of 188 adults
/// made 1.49 and 1.08 m/s in the first two (Li et al. 2026, Acta Polytech CTU Proc 57,
/// table 1).
pub fn wade(body: f64, all: f64, depth: f64, gravity: f64) -> f64 {
    wade_with(body, all, depth, gravity, &WaterBody::default())
}
pub fn wade_with(body: f64, all: f64, depth: f64, gravity: f64, w: &WaterBody) -> f64 {
    if depth <= 0. {
        return f64::INFINITY;
    }
    let level = depth.min(w.stature);
    let stands = (all * gravity - lift_with(body, sunk(level), gravity, w)).max(0.);
    (w.lean * stands / (0.25 * WATER * w.drag * level * front(level))).sqrt()
}
