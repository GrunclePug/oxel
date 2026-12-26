//! A field with six strips side by side, which run along +Z from a pad at the origin,
//! and hills around it. Metres. What the strips are made of is up to a map.
use super::{
    Pole,
    noise::{hills, smooth},
};
use oxel_ground::Location;

pub const WIDE: f64 = 12.;
/// From the middle of one strip to that of the next.
pub const APART: f64 = 15.;
pub const ENDS: [f64; 2] = [15., 175.];
/// The field around them, with room before a slope towards -X.
const FIELD: [[f64; 2]; 2] = [[-62., -30.], [48., 205.]];

/// Where the middle of a strip lies, from +X to -X, which is from left to right for who
/// looks along them.
pub fn middle(strip: usize) -> f64 {
    (2.5 - strip as f64) * APART
}
/// The strip at a place, and how far inside its nearer long edge that is.
pub fn strip([x, z]: [f64; 2]) -> Option<(usize, f64)> {
    let i = (2.5 - x / APART).round();
    let inside = 0.5 * WIDE - (x - middle(i.max(0.) as usize)).abs();
    let inside = inside.min(z - ENDS[0]).min(ENDS[1] - z);
    ((0. ..6.).contains(&i) && inside >= 0.).then_some((i as usize, inside))
}
/// Metres from the field, on the ground.
pub fn beyond([x, z]: [f64; 2]) -> f64 {
    let [low, high] = FIELD;
    let out = |v: f64, k: usize| (low[k] - v).max(v - high[k]).max(0.);
    out(x, 0).hypot(out(z, 1))
}
/// Height of the hills around it.
pub fn land(at: [f64; 2]) -> f64 {
    let out = beyond(at);
    0.8 * smooth(4., 40., out) * hills(at, 38., 3)
        + smooth(30., 420., out) * (26. + 60. * hills(at, 240., 7)).max(1.5)
}
/// Share of bare rock that stands out of the hills far away.
pub fn crags(at: [f64; 2]) -> f64 {
    smooth(120., 260., beyond(at)) * smooth(0.18, 0.4, hills(at, 90., 31))
}
/// Poles along the strips, as on a piste, on a surface. They only mark, and bend out of
/// the way.
pub fn poles(surface: fn([f64; 2]) -> f64) -> Vec<Pole> {
    const COLOURS: [[f32; 3]; 6] = [
        [0.02, 0.2, 0.75],
        [0.02, 0.45, 0.16],
        [0.75, 0.03, 0.02],
        [0.85, 0.42, 0.01],
        [0.02, 0.5, 0.55],
        [0.3, 0.05, 0.5],
    ];
    let mut all = Vec::new();
    for (i, colour) in COLOURS.into_iter().enumerate() {
        for side in [-1., 1.] {
            let x = middle(i) + side * (0.5 * WIDE + 0.4);
            for k in 0..=8 {
                let z = ENDS[0] + 20. * f64::from(k);
                all.push(Pole {
                    at: Location::new(x, surface([x, z]), z),
                    colour,
                });
            }
        }
    }
    all
}
