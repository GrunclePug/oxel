//! A five-litre pail. Its handle and the two hands have the same targets.
use super::{Boat, DQuat, DVec3, look, poses};
use glam::dvec3;
use oxel_scene_render::vehicle::seat::sit;
use oxel_walker::skeleton::Pose;
use std::f64::consts::{PI, TAU};

pub(super) fn shapes(boat: &Boat) -> Vec<look::Shape> {
    let mut shapes = look::skiff::shapes(boat);
    let mut pail = look::Shape::default();
    let orange = look::Paint([0.92, 0.19, 0.02], 0.46, 0.);
    let wire = look::Paint([0.52, 0.54, 0.56], 0.32, 0.85);
    pail.turned(
        DVec3::ZERO,
        DVec3::Y,
        &[
            [-0.29, 0.],
            [-0.29, 0.083],
            [-0.105, 0.113],
            [-0.10, 0.118],
            [-0.093, 0.118],
            [-0.093, 0.108],
            [-0.28, 0.075],
            [-0.28, 0.],
        ],
        orange,
    );
    let bow: [DVec3; 17] = std::array::from_fn(|i| {
        let (y, z) = (PI * i as f64 / 16.).sin_cos();
        dvec3(0., 0.115 * (y - 1.), 0.115 * z)
    });
    pail.tube(&bow, 0.004, wire);
    pail.tube(&[DVec3::Z * -0.045, DVec3::Z * 0.045], 0.012, orange);
    shapes.push(pail);
    shapes
}

fn stroke(phase: f64) -> (DVec3, f64, f64) {
    // Lift clear of the gunwale before tipping over it.
    let out = 0.5 - 0.5 * (phase * TAU).cos();
    let lift = (out * 2.).min(1.);
    let tip = ((out - 0.68) / 0.32).clamp(0., 1.);
    (
        dvec3(0.34 + 0.49 * out, 0.04 + 0.42 * lift, -0.36 + 0.23 * out),
        out,
        tip,
    )
}

pub(super) fn scoop(boat: &Boat, phase: f64) -> Pose {
    let s = boat.skiff().expect("skiff");
    let hull = boat.pose();
    let (handle, out, _) = stroke(phase);
    let mut seat = poses::rowing(s);
    seat.hands[1] = handle * dvec3(-1., 1., -1.);
    seat.palms[1] = DVec3::NEG_Y;
    seat.leans = [0.54 - 0.43 * out, -0.26 - 0.42 * out];
    seat.gaze = seat.hands[1] - DVec3::Y * 0.7;
    sit(
        hull.place(s.hip()),
        hull.turn * DQuat::from_rotation_y(PI),
        &seat,
    )
}

pub(super) fn pail(boat: &Boat, shape: usize, phase: Option<f64>) -> look::Part {
    let hull = boat.pose();
    let s = boat.skiff().expect("skiff");
    let (at, turn) = if let Some(p) = phase {
        let (handle, _, tip) = stroke(p);
        (s.hip() + handle, DQuat::from_rotation_z(-2.2 * tip))
    } else {
        (dvec3(0.33, s.floor() + 0.29, 1.08), DQuat::IDENTITY)
    };
    look::Part {
        shape,
        at: hull.place(at),
        turn: hull.turn * turn,
    }
}
