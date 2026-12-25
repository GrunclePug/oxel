//! The air holds the pickup back and pushes it aside.
use super::dynamics::{body_row, Motion};
use super::Vehicle;
use terrain_systems::math::*;

/// Force over the dynamic pressure of air that comes from the side, from above
/// and from ahead, m². Ahead: with `TYRE_LOSS` fitted from 22 to 100 mph to how
/// five pickups with four driven wheels roll out (Chevrolet Colorado and Toyota
/// Tacoma, EPA, test cars of 2012 and 2016). What their tyres lose more at speed
/// is in it. The other two are the outlines of the hull, 4.6 and 9.4 m², times
/// the 1.05 of a cube, for we found nobody who measured a pickup that way.
const AREAS: Vec3 = [4.9, 9.8, 1.3];
/// Where it pushes: the middle of the outlines. Air that comes a little from one
/// side also turns a real car away from the wind, which is missing here.
const AT: Vec3 = [0., 0.43, 0.];

/// The impulse of `dt` seconds of air. It lasts as long as the motion through
/// the air does, so no step is too long for it.
pub(super) fn exchange(v: &Vehicle, m: &mut Motion, dt: f64) {
    let past = inverse(v.orientation, sub(v.velocity, v.air.wind));
    let dynamic = 0.5 * v.air.density() * norm(past) * dt;
    if dynamic <= 0. {
        return;
    }
    let mass = v.mass();
    let push = std::array::from_fn(|k| {
        let holds = dynamic * AREAS[k];
        -past[k] * holds / (1. + holds / mass)
    });
    m.impulse(&body_row(push, cross(AT, push)));
}
