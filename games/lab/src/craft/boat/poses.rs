//! The same person as in the pickup. Targets are measured from the hips,
//! in the direction the person faces, before the hull places them in the world.
use glam::{DQuat, DVec3, dvec3};
use oxel_boat::{Boat, skiff::Skiff};
use oxel_ground::Location;
use oxel_vehicle_render::seat::{Seat, sit};
use oxel_walker::skeleton::Pose;
use std::f64::consts::PI;

const SIDES: [f64; 2] = [1., -1.];

pub(super) fn rowing(s: &Skiff) -> Seat {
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

pub(super) fn row(boat: &Boat) -> Pose {
    let s = boat.skiff().expect("rowing a skiff");
    let hull = boat.pose();
    sit(
        hull.place(s.hip()),
        hull.turn * DQuat::from_rotation_y(PI),
        &rowing(s),
    )
}

fn riding(s: &Skiff, hip: DVec3) -> Seat {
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

pub(super) fn passenger(boat: &Boat, hip: DVec3) -> Pose {
    let hull = boat.pose();
    let s = boat.skiff().expect("aboard a skiff");
    sit(hull.place(hip), hull.turn, &riding(s, hip))
}

/// Hang vertically even off a capsized hull. Pull up first, then pivot on
/// the gunwale, bringing one boot over at a time before settling on the thwart.
pub(super) fn hang(
    boat: &Boat,
    side: f64,
    hips: Location,
    climb: f64,
    passenger: Option<usize>,
) -> Pose {
    let s = boat.skiff().expect("boarding a skiff");
    let hull = boat.pose();
    let (hip, facing, mut seat) = if let Some(i) = passenger {
        let hip = s.passenger(i).expect("seat");
        (hip, hull.turn, riding(s, hip))
    } else {
        (s.hip(), hull.turn * DQuat::from_rotation_y(PI), rowing(s))
    };
    let rail = DVec3::from(hull.place(s.rail_at(side, hip.z)).relative_to(hips));
    let aboard = DVec3::from(hull.place(hip).relative_to(hips));
    let along = hull.turn * DVec3::Z;
    // When hanging directly below the rail, look across the beam.
    let mut toward = dvec3(rail.x, 0., rail.z);
    if toward.length_squared() < 0.05_f64.powi(2) {
        toward = (along.cross(DVec3::Y) * side).normalize_or(-DVec3::X * side);
    }
    let inward = DQuat::from_rotation_y(toward.x.atan2(toward.z));
    let stage = |start: f64, end: f64| {
        let t = ((climb - start) / (end - start)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let pull = stage(0., 0.5);
    let settle = stage(0.55, 1.);
    let turn = inward.slerp(facing, stage(0.38, 0.9));
    let perch = rail + DVec3::Y * 0.19;
    let at = (perch * pull).lerp(aboard, settle);
    let let_go = stage(0.35, 0.85);
    seat.leans[0] = (0.1 + 0.63 * pull) * (1. - let_go) + seat.leans[0] * let_go;
    let left = along * along.dot(inward * DVec3::X).signum();
    for (i, hand) in SIDES.into_iter().enumerate() {
        let grasp = turn.inverse() * (rail + left * (hand * 0.22) - at);
        seat.hands[i] = grasp.lerp(seat.hands[i], let_go);
        seat.palms[i] = DVec3::NEG_Y.lerp(seat.palms[i], let_go);
        let lead = 0.12 * hand * side;
        let lift = stage(0.2 + lead, 0.56 + lead);
        let land = stage(0.57 + lead, 0.88 + lead);
        let foot = dvec3(hand * 0.14, -0.98, -0.08);
        let over = rail + left * (hand * 0.14) + DVec3::Y * 0.09;
        let boot = (inward * foot)
            .lerp(over, lift)
            .lerp(aboard + facing * seat.feet[i], land);
        seat.feet[i] = turn.inverse() * (boot - at);
        seat.toes[i] = 0.7 * (1. - lift);
    }
    sit(hips.translated(at.to_array()), turn, &seat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_boat::{
        body::Sea,
        skiff::{Design, Orders},
    };
    use oxel_walker::skeleton::Joint;

    #[test]
    fn both_hands_hold_the_grips_all_the_way_through_a_stroke() {
        for row in [[true, true], [true, false]] {
            let mut boat = Design::example().launch(Location::ZERO, 0.4);
            boat.crew(Orders {
                row,
                ..Orders::default()
            });
            for _ in 0..135 {
                let seat = rowing(boat.skiff().expect("skiff"));
                assert!(seat.gaps().into_iter().all(|gap| gap < 0.002));
                boat.vessel.step(&Sea::default(), 1. / 60.);
            }
        }
    }

    #[test]
    fn from_either_rail_into_each_seat() {
        let boat = Design::example().launch(Location::ZERO, 1.2);
        let hull = boat.pose();
        let s = boat.skiff().expect("skiff");
        for side in SIDES {
            for place in [None, Some(0), Some(1)] {
                let hip = place.map_or_else(|| s.hip(), |i| s.passenger(i).expect("seat"));
                let rail = hull.place(s.rail_at(side, hip.z));
                let hips = rail.translated([0., -0.78, 0.]);
                let start = hang(&boat, side, hips, 0., place);
                let chest = DQuat::from_array(start.joints[Joint::Chest as usize].turn);
                assert!((chest * DVec3::Z).dot(hull.turn * DVec3::X) * side < -0.95);
                for (i, joint) in [Joint::HandL, Joint::HandR].into_iter().enumerate() {
                    let wrist = DVec3::from(start.joints[joint as usize].at);
                    let grip = DVec3::from(rail.relative_to(hips))
                        + hull.turn * DVec3::Z * (0.22 * side * SIDES[i]);
                    assert!(wrist.distance(grip) < 0.1);
                }
                for step in 1..20 {
                    let pose = hang(&boat, side, hips, f64::from(step) / 20., place);
                    assert!(
                        pose.joints
                            .iter()
                            .all(|j| DQuat::from_array(j.turn).is_normalized())
                    );
                }
                let seated = place.map_or_else(|| row(&boat), |_| passenger(&boat, hip));
                let end = hang(&boat, side, hips, 1., place);
                assert!(DVec3::from(end.place.relative_to(seated.place)).length() < 1e-6);
                for (a, b) in end.joints.iter().zip(seated.joints) {
                    assert!(DVec3::from(a.at).distance(DVec3::from(b.at)) < 1e-6);
                }
            }
        }
    }
}
