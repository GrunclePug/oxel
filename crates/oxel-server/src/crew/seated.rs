//! The same grip on the low rail for the last seated pose and the
//! first instant of a capsize. Both the host and the lab fit it.
use glam::{DQuat, DVec3, dvec3};
use oxel_boat::{Boat, skiff::Skiff};
use oxel_walker::seat::{Seat, sit};
use oxel_walker::skeleton::Pose;
use std::f64::consts::PI;

const SIDES: [f64; 2] = [1., -1.];

pub fn rowing(s: &Skiff) -> Seat {
    // Facing the transom, the left hand works the starboard oar.
    let hip = s.hip();
    let aft = DQuat::from_rotation_y(PI);
    let grip = SIDES.map(|left| aft * (s.grip(-left) - hip));
    let rise = s.rise();
    let release = (rise * 2.5 + hip.x.abs() * 3.).min(1.);
    // Even when pulling on one side, rock far enough to hold the other grip.
    let reach = grip[0].z.max(grip[1].z);
    let rock = (1.4 * (reach - 0.32)).clamp(-0.5, 0.55);
    // With one oar drawn in, let the elbow pass alongside the ribs.
    let lean = (0.7 * (grip[1].z - grip[0].z)).clamp(-0.3, 0.3);
    let step = 0.72 - 0.42 * rise;
    let half = (s.lines().section(hip.z - step).side[1][0] - 0.09).max(0.);
    Seat {
        hips: DVec3::ZERO,
        leans: [
            rock * (1. - release) + 0.12 * release,
            lean * (1. - release) - 0.36 * hip.x,
        ],
        hands: std::array::from_fn(|i| {
            let balance = dvec3(SIDES[i] * (0.32 + rise * 0.27), 0.09, 0.25);
            grip[i].lerp(balance, release)
        }),
        palms: SIDES.map(|left| {
            let shaft = aft * s.oar(-left).1 * DVec3::X;
            (shaft * shaft.y).lerp(DVec3::ZERO, release) - DVec3::Y
        }),
        feet: SIDES.map(|left| {
            let x = (0.75 * hip.x - left * 0.2).clamp(-half, half);
            dvec3(hip.x - x, s.floor() - hip.y, step)
        }),
        toes: [0.; 2],
        gaze: dvec3(-hip.x, -0.08, 1.),
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Once heel pushes the boat past comfortable footing, bend the torso, let the
/// feet slip free of the tilted floor and reach both hands for the low gunwale.
fn steady_or_grab(boat: &Boat, hip: DVec3, facing: DQuat, mut seat: Seat) -> Pose {
    let hull = boat.pose();
    let heel = boat.vessel.heel().abs();
    let base_turn = hull.turn * facing;
    let hips_at = hull.place(hip);
    if heel <= 18. {
        return sit(hips_at, base_turn, &seat);
    }
    let s = boat.skiff().expect("aboard a skiff");
    let low_side = if (hull.turn * DVec3::X).y < 0. {
        1.
    } else {
        -1.
    };
    let reach = smooth((heel - 18.) / 22.);
    let slip = smooth((heel - 28.) / 28.);

    let rail = DVec3::from(hull.place(s.rail_at(low_side, hip.z)).relative_to(hips_at));
    let along = hull.turn * DVec3::Z;
    // The rail passes under the hips during the roll. Keep facing downhill.
    let toward = DVec3::Y.cross(along).normalize_or(DVec3::X) * low_side;
    let yaw_rail = DQuat::from_rotation_y(libm::atan2(toward.x, toward.z));
    // Face toward the dipping rail and pitch forward over it instead of tipping
    // sideways like a rigid board bolted to the hull.
    let over = smooth((heel - 46.) / 24.);
    let grab_turn = yaw_rail * DQuat::from_rotation_x(0.9 * slip + 0.87 * over);
    let turn = base_turn.slerp(grab_turn, 0.85 * reach + 0.15 * over);
    // A rower already leaning out is down by the rail.
    let lean = (hip.x.abs() / s.rail_at(1., hip.z).x).min(1.);
    let crouch = toward * (0.12 * slip) - DVec3::Y * (0.32 * reach * (1. - lean));
    let clear = super::overboard(&hull, s, hip) - hull.turn * (hip - hull.centre);
    let at = crouch.lerp(clear, over);

    let left = along * along.dot(yaw_rail * DVec3::X).signum();
    let hand_base = seat.hands;
    let palm_base = seat.palms;
    let foot_base = seat.feet;
    let up_hull = hull.turn * DVec3::Y;

    seat.hips = DVec3::ZERO;
    seat.leans[0] = seat.leans[0] * (1. - reach) + (0.45 * reach + 0.40 * slip);
    seat.leans[1] *= 1. - reach;
    seat.gaze = (turn.inverse() * (rail - at - DVec3::Y * 0.25))
        .normalize_or(DVec3::Z)
        .lerp(seat.gaze, 1. - reach);

    for (i, side_sign) in SIDES.into_iter().enumerate() {
        let base_hand = base_turn * hand_base[i];
        let grasp = rail + left * (side_sign * 0.22);
        let hand_world = base_hand.lerp(grasp, reach);
        seat.hands[i] = turn.inverse() * (hand_world - at);
        let base_palm = base_turn * palm_base[i];
        seat.palms[i] = turn.inverse() * base_palm.lerp(DVec3::NEG_Y, reach);

        // Release the uphill foot first, then both feet off the floor so the
        // knees bend and trail behind as the person pitches toward the rail.
        let base_foot = base_turn * foot_base[i];
        let is_high = f64::from(base_foot.dot(toward) < 0.);
        let lift = smooth((heel - (20. - 4. * is_high)) / 24.);
        let trail = at
            + yaw_rail
                * dvec3(
                    side_sign * 0.16,
                    -0.58 + 0.12 * is_high,
                    -0.34 - 0.10 * is_high,
                )
            + up_hull * (0.18 * lift);
        let boot_world = base_foot.lerp(trail, lift);
        seat.feet[i] = turn.inverse() * (boot_world - at);
        seat.toes[i] = seat.toes[i] * (1. - lift) + 0.72 * lift;
    }
    sit(hips_at.translated(at.to_array()), turn, &seat)
}

pub fn row(boat: &Boat) -> Pose {
    let s = boat.skiff().expect("rowing a skiff");
    steady_or_grab(boat, s.hip(), DQuat::from_rotation_y(PI), rowing(s))
}

pub fn riding(s: &Skiff, hip: DVec3) -> Seat {
    // Towards the bow the floor rises with the chine.
    let rise = ((hip.y - 0.48) / (s.floor() + 0.9 - 0.48)).clamp(0., 1.);
    let step = (0.54 - 0.39 * rise).min(s.lines().length - hip.z - 0.12);
    let floor = s
        .floor()
        .max(s.lines().section(hip.z + step).side[1][1] + 0.015);
    Seat {
        hips: DVec3::ZERO,
        leans: [0.1, 0.],
        hands: SIDES.map(|left| dvec3(left * (0.22 + 0.36 * rise), 0.21 - 0.12 * rise, 0.31)),
        palms: [DVec3::NEG_Y; 2],
        feet: SIDES.map(|left| {
            let half = (s.lines().section(hip.z + step).side[1][0] - 0.07).max(0.);
            let x = (hip.x + left * 0.14).clamp(-half, half);
            dvec3(x - hip.x, floor - hip.y, step)
        }),
        toes: [0.; 2],
        gaze: DVec3::Z,
    }
}

pub fn passenger(boat: &Boat, hip: DVec3) -> Pose {
    let s = boat.skiff().expect("aboard a skiff");
    steady_or_grab(boat, hip, DQuat::IDENTITY, riding(s, hip))
}
