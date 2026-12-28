//! The air holds a vehicle back and pushes it aside.
use super::Vehicle;
use super::dynamics::{Motion, body_row};
use oxel_systems::math::*;

/// The impulse of `dt` seconds of air. It lasts as long as the motion through
/// the air does, so no step is too long for it.
pub(super) fn exchange<const W: usize>(v: &Vehicle, m: &mut Motion<W>, dt: f64) {
    let body = &v.build.body;
    let past = inverse(v.orientation, sub(v.velocity, v.air.wind));
    let dynamic = 0.5 * v.air.density() * norm(past) * dt;
    if dynamic <= 0. {
        return;
    }
    let mass = v.mass();
    let push = std::array::from_fn(|k| {
        let holds = dynamic * body.areas[k];
        -past[k] * holds / (1. + holds / mass)
    });
    m.impulse(&body_row(push, cross(body.middle, push)));
}
